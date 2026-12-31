// SPDX-License-Identifier: Apache-2.0

//! The pages of Claude Code that a person opens to read: its settings with their tabs Status,
//! Config, Usage and Stats, and its help. They wait for nothing. As Claude Code 2.1.358 draws them.

use crate::screen;
use kr_plugin::page;

pub struct Page {
    pub name: &'static str,
    /// Its rows on the screen, but for one that turns.
    pub rows: Vec<u16>,
    /// What a phone shows.
    pub lines: Vec<String>,
    /// The keys that show more of it.
    pub more: Vec<&'static str>,
}

/// The page that is open. `last`: the name of the one that was open before.
pub fn open(rows: &[String], cols: usize, last: Option<&'static str>) -> Option<Page> {
    let end = screen::panel(rows).map_or(rows.len(), |panel| panel.end);
    let rows = &rows[..end];
    // Below a rule, in which it may say how to scroll.
    let ruled = |row: &String| row.starts_with("▔▔▔▔") || row.starts_with("────");
    let (top, tabs) = (1..rows.len()).rev().find_map(|at| {
        let tabs = ruled(&rows[at - 1]).then(|| tabs(&rows[at..]))??;
        Some((at, tabs))
    })?;
    let height = rows[top..].iter().take_while(|row| !row.trim().is_empty()).count();
    let (body, closes) = above_its_keys(&rows[top + height..]);
    // What it says at the right edge while it is longer than the screen.
    let edge = |mark: char| body.iter().any(|row| scrolls(row, cols) == Some(mark));
    let (up, down) = (edge('↑'), edge('↓'));
    // It ends with its keys, if there is room for them. Where the arrows are for a list in it, that
    // takes a choice and is no page.
    let switches = closes.contains("←/→toswitch");
    if !closes.is_empty() && !switches {
        return None;
    }
    let body: Vec<&str> = body
        .iter()
        .map(|row| match scrolls(row, cols) {
            Some(mark) => row.trim_end().trim_end_matches(mark).trim_end(),
            None => row.trim_end(),
        })
        .collect();
    let name = match tabs[0] {
        "Help" => "Help",
        // What tells it may be further up.
        _ => settings(&body).or(last.filter(|_| up)).unwrap_or_else(|| {
            // Usage begins in many ways.
            let known = ["Settings", "Status", "Config", "Usage", "Stats"];
            if tabs == known { "Usage" } else { "Settings" }
        }),
    };
    // On less than 48 columns Config doesn't say whether its field has the keys, as it has when it was
    // opened by itself to change something. Who comes from another page reads it.
    // For a moment after it opened nothing tells which one it is.
    let empty = body.iter().all(|row| row.is_empty());
    if last.is_none() && (empty || name == "Config" && !switches) {
        return None;
    }
    let mut more = vec!["left", "right"];
    more.extend(up.then_some("pageup"));
    more.extend(down.then_some("pagedown"));
    let lines = match name {
        "Config" => config(&body),
        "Stats" => stats(&body),
        _ => page::lines(&body.iter().filter_map(|row| tidy(row)).collect::<Vec<_>>(), cols),
    };
    let still = (top..end).filter(|at| !screen::turns(&rows[*at]));
    let rows = still.filter_map(|at| u16::try_from(at).ok()).collect();
    Some(Page { name, rows, lines, more })
}

/// What `/context` printed, for a phone: how much of it is full, and the rest without the picture at
/// its left, which is as wide as half a phone, and the signs that explain that.
pub fn context(printed: &str) -> Option<(String, String)> {
    let mut rows = printed.lines();
    let title = rows.next().filter(|row| row.trim() == "Context usage")?;
    let drawn = |c: char| c == ' ' || ('\u{26c0}'..='\u{26c3}').contains(&c) || "⛶⛝".contains(c);
    // A row that only has a piece of the picture is none.
    let rows = rows.filter(|row| row.trim().is_empty() || !row.chars().all(drawn));
    let rows: Vec<&str> = rows.map(|row| row.trim_start_matches(drawn).trim_end()).collect();
    let full = rows.iter().find(|row| row.contains(" tokens (") && row.contains('/'));
    let full = full.map_or(String::new(), |row| (*row).to_owned());
    let rows = [&[title.trim()][..], &rows].concat();
    let text = page::lines(&rows, usize::MAX).join("\n");
    // The one heading that has no room beside the picture on a narrow terminal.
    Some((full, text.replace("tokens by\ncategory", "tokens by category")))
}

/// The heading and the tabs of a page that begins here. A narrow terminal has them in two rows.
fn tabs(rows: &[String]) -> Option<Vec<&str>> {
    let rows = rows.iter().take(3).take_while(|row| !row.trim().is_empty());
    let words: Vec<&str> = rows.flat_map(|row| row.split_whitespace()).collect();
    let known = [["Settings", "Status", "Config"], ["Help", "General", "Commands"]];
    known.iter().any(|known| words.starts_with(known)).then_some(words)
}

/// The page without what it says of its keys at its end, and that. A narrow terminal breaks it.
fn above_its_keys(rows: &[String]) -> (&[String], String) {
    /// The most rows that it takes.
    const KEYS: usize = 3;
    let empty = |row: &String| row.trim().is_empty();
    let end = rows.iter().rposition(|row| !empty(row)).map_or(0, |last| last + 1);
    let begins = rows[..end].iter().rposition(empty).map_or(0, |empty| empty + 1);
    let keys = screen::packed(&rows[begins..end]);
    let says = |words: &[&str]| words.iter().any(|words| keys.contains(words));
    let list = says(&["totoggle", "tosearch", "toselect", "tonavigate", "toopen", "toswitch"]);
    match end - begins <= KEYS && (keys.contains("escto") || keys.contains('·') && list) {
        true => (&rows[..begins], keys),
        false => (rows, String::new()),
    }
}

/// The arrow at the right edge of a row, behind which the page goes on.
fn scrolls(row: &str, cols: usize) -> Option<char> {
    let mark = row.chars().last().filter(|mark| ['↑', '↓'].contains(mark))?;
    (row.chars().count() + 2 >= cols && row.trim_end_matches(mark).ends_with(' ')).then_some(mark)
}

/// Which tab it is shows only in colour, but no two of them hold the same.
fn settings(body: &[&str]) -> Option<&'static str> {
    let begins = |words: &[&str]| {
        body.iter().any(|row| words.iter().any(|words| row.trim_start().starts_with(words)))
    };
    let status =
        ["Version:", "Session ID:", "cwd:", "Login method:", "MCP servers:", "Setting sources:"];
    if begins(&["⌕"]) {
        Some("Config")
    } else if begins(&["Overview   Models", "No stats yet"])
        || body.iter().any(|row| row.contains("Claude Code stats"))
    {
        Some("Stats")
    } else {
        begins(&status).then_some("Status")
    }
}

/// A row as a phone reads it: without the sign that turns, and a bar only as long as a phone is
/// wide. None for what is only drawn.
fn tidy(row: &str) -> Option<String> {
    /// How many signs our bar has.
    const BAR: usize = 20;
    if let Some(at) = row.find("% used") {
        let digits = row[..at].bytes().rev().take_while(u8::is_ascii_digit).count();
        let used = &row[at - digits..];
        if let Ok(percent) = row[at - digits..at].parse::<usize>() {
            let full = (percent.min(100) * BAR + 50) / 100;
            return Some(format!("  {}{} {used}", "█".repeat(full), "░".repeat(BAR - full)));
        }
    }
    if screen::turns(row) {
        let words = row.trim_start().split_once(' ').map_or("", |(_, words)| words);
        return Some(format!("  {}", words.trim_start()));
    }
    let empty = row.trim().is_empty();
    (empty || row.contains(char::is_alphanumeric)).then(|| row.to_owned())
}

/// The settings and what they are now. Which one is marked means nothing on a page.
fn config(body: &[&str]) -> Vec<String> {
    /// The column where their names begin.
    const NAMES: usize = 4;
    let mut lines = vec!["Change these in Terminal.".to_owned(), String::new()];
    for row in body {
        let words = row.trim_start_matches([' ', '❯']);
        let indent = row.chars().count() - words.chars().count();
        let words = words.trim_end_matches([' ', '›']);
        let last = lines.last_mut().filter(|last| !last.is_empty());
        match (words.split_once("  "), last) {
            _ if words.starts_with(['⌕', '↑', '↓']) => {}
            (Some((name, value)), _) => lines.push(format!("{name}: {}", value.trim_start())),
            // A narrow terminal has the value below its name, and a long name in two rows.
            (None, Some(last)) if indent > NAMES => {
                last.push_str(": ");
                last.push_str(words);
            }
            (None, Some(last)) if words.starts_with(char::is_lowercase) => {
                last.push(' ');
                last.push_str(words);
            }
            (None, None) if words.is_empty() => {}
            _ => lines.push(words.to_owned()),
        }
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// What it counts, one below the other. Its calendar is as wide as a year, and what else can be
/// chosen there has no key on a page.
fn stats(body: &[&str]) -> Vec<String> {
    let calendar =
        body.iter().position(|row| row.contains("Less") && row.trim_end().ends_with("More"));
    let below = &body[calendar.map_or(0, |at| at + 1)..];
    let kept = below
        .iter()
        .filter(|row| !row.contains("Overview   Models") && !row.contains("All time · "));
    let mut rows = Vec::new();
    for row in kept {
        match row.trim_start().split_once("   ") {
            Some((left, right)) if left.contains(": ") && right.contains(": ") => {
                rows.extend([format!("  {left}"), format!("  {}", right.trim_start())]);
            }
            _ => rows.extend(tidy(row)),
        }
    }
    page::lines(&rows, usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    fn page(text: &str, cols: usize) -> Page {
        open(&rows(text), cols, None).expect("a page")
    }

    const RULE: &str = "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔";

    #[test]
    fn usage_reads_well_on_a_phone() {
        let usage = page(
            &format!(
                " ▝▝   ▝▝   ~/notes\n\n{RULE}\n  Settings  Status   Config   Usage   Stats\n\n
  ⠉⠒⠢⡤⠤⢄⣀⣀⣀⣀⠤⠤⠤⠒⠊⠉⠒⠢⡤⠤⢄⣀⣀⣀⣀⠤⠔⠒⠉⠑⠒⢤⠤⠤⣀⣀⣀⣀
   ⡰⢏●⡦⠣ ⣂⠶●⡴⣠    ⢈⣨●⠧⠃ ⣂⣋●⣢⠥  ⣐⠮●⢣⠲

  Current week (all models)
  ███████████████                  ┃                 40% used
  Resets Jan 2, 2027 at 3pm (Africa/Cairo) · day 5 of 7

  What's contributing to your usage?

  ✢ Scanning local sessions…{}↓",
                " ".repeat(71)
            ),
            100,
        );
        assert_eq!((usage.name, &usage.more[..]), ("Usage", &["left", "right", "pagedown"][..]));
        assert_eq!(
            usage.lines,
            [
                "Current week (all models)",
                "████████░░░░░░░░░░░░ 40% used",
                "Resets Jan 2, 2027 at 3pm (Africa/Cairo) · day 5 of 7",
                "",
                "What's contributing to your usage?",
                "",
                "Scanning local sessions…"
            ]
        );
        // A key goes in only while the rows stand still, so the one that turns isn't among them.
        assert_eq!((usage.rows.first(), usage.rows.last()), (Some(&3), Some(&14)));
        // A narrow terminal has the tabs in two rows and the bar in one of its own.
        let narrow = page(
            "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Settings  Status   Config   Usage
            Stats

  Current week (all models) · Resets Jan
  2, 2027 at 3pm (Africa/Cairo)
  ██████████████████████████┃█████████████
  100% used · day 5 of 7

  ←/→ to switch · esc to close",
            44,
        );
        assert_eq!((narrow.name, &narrow.more[..]), ("Usage", &["left", "right"][..]));
        assert_eq!(
            narrow.lines,
            [
                "Current week (all models) · Resets Jan 2, 2027 at 3pm (Africa/Cairo)",
                "████████████████████ 100% used · day 5 of 7"
            ]
        );
    }

    #[test]
    fn each_tab_has_its_name() {
        let tab = |body: &str, keys: &str| {
            let head = "  Settings  Status   Config   Usage   Stats";
            open(&rows(&format!("{RULE}\n{head}\n\n{body}\n\n  {keys}")), 100, None)
        };
        let status = "  Version:                2.1.358\n  cwd:                    /home/me";
        let status = tab(status, "←/→ to switch · esc to close").unwrap();
        assert_eq!(status.name, "Status");
        assert_eq!(status.lines, ["Version: 2.1.358", "cwd: /home/me"]);
        let stats = "   Overview   Models

      Jan Feb Mar  Apr May  Jun Jul Aug  Sep Oct Nov  Dec
      ···················································▒
  Mon ·················································▒·▓
      Less ░ ▒ ▓ █ More

  All time · Last 7 days · Last 30 days

  Favorite model: Sonnet 5.6      Total tokens: 1.2m

  Sessions: 12                    Longest session: 2h 5m 10s";
        let stats = tab(stats, "↓ to navigate · ←/→ to switch · esc to close").unwrap();
        assert_eq!(stats.name, "Stats");
        let counts = ["Favorite model: Sonnet 5.6", "Total tokens: 1.2m", ""];
        assert_eq!(stats.lines[..3], counts);
        assert_eq!(stats.lines[3..], ["Sessions: 12", "Longest session: 2h 5m 10s"]);
        let config = "  ⌕ Search settings…

  ❯ Auto-compact                                on
    Auto-compact window                         auto (200k tokens) ›
    ↓ 28 more";
        let read = tab(config, "↓ to navigate · ←/→ to switch · esc to close").unwrap();
        assert_eq!(read.name, "Config");
        let set = ["Auto-compact: on", "Auto-compact window: auto (200k tokens)"];
        assert_eq!(read.lines, [&["Change these in Terminal.", ""][..], &set].concat());
        // Opened to change something, its list takes the keys and waits for a choice.
        assert!(tab(config, "↑/↓ to navigate · space to toggle · esc to close").is_none());
        assert!(tab(config, "↓ to navigate · ↑ to switch tabs · esc to go back").is_none());
        // A narrow terminal has no room for its keys, and a value below its name.
        let narrow = "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
  Settings  Status   Config   Usage
            Stats

  ⌕ Search settings…

  ❯ Auto-compact
      on
    Continue automatically at usage
    limit
      on
    Switch models when a message is
    flagged
      Switch automatically ›
    ↓ 33 more";
        let set = [
            "Auto-compact: on",
            "Continue automatically at usage limit: on",
            "Switch models when a message is flagged: Switch automatically",
        ];
        let from = |last| open(&rows(narrow), 44, last);
        let read = from(Some("Usage")).unwrap().lines;
        assert_eq!(read, [&["Change these in Terminal.", ""][..], &set].concat());
        assert!(from(None).is_none(), "somebody wants to change something");
        // In its list, an arrow changes the setting. It says so wherever it can be read.
        for keys in ["space to toggle · / to search · esc", "/ to search · enter to open · esc to"]
        {
            let list = format!("{narrow}\n\n  {keys}");
            assert!(open(&rows(&list), 40, Some("Config")).is_none(), "{keys}");
        }
        // The keys are broken on a narrow terminal, wherever they have to be.
        for keys in ["←/→ to switch ·\n  esc to close", "←/→ to switch · esc to\n  close"]
        {
            assert_eq!(tab("  Version: 2.1.358", keys).unwrap().lines, ["Version: 2.1.358"]);
        }
        assert!(tab("  Theme\n  ❯ Dark", "Enter to select · Esc to cancel").is_none());
        // A tab of a later version has no name yet.
        let later = format!(
            "{RULE}\n  Settings  Status   Config   Usage   Stats   Team\n\n  Riley\n\n  ←/→ to switch · esc to close"
        );
        assert_eq!(page(&later, 100).name, "Settings");
    }

    #[test]
    fn a_page_keeps_its_name_while_it_is_scrolled() {
        let head = "  Settings  Status   Config   Usage   Stats";
        let far = " ".repeat(76);
        let rows = rows(&format!("{RULE}\n{head}\n\n  System diagnostics{far}  ↑\n  All is well"));
        let name = |last| open(&rows, 100, last).unwrap().name;
        assert_eq!((name(Some("Status")), name(None)), ("Status", "Usage"));
    }

    #[test]
    fn what_context_prints_is_read_without_its_picture() {
        let printed = "Context usage
⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛁ ⛀ ⛁ ⛁   Opus 5.6
⛁ ⛁ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶   21k/200k tokens (10%)
⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶ ⛶
⛶ ⛶ ⛝ ⛝ ⛝ ⛝ ⛝ ⛝ ⛝ ⛝   ⛁ Skills: 2k (1%)
                      ⛶ Free space: 146k (73%)

Auto-compact window:  auto (200k tokens)";
        let tidy = "Context usage\nOpus 5.6\n21k/200k tokens (10%)\nSkills: 2k (1%)\nFree \
                    space: 146k (73%)\n\nAuto-compact window: auto (200k tokens)";
        assert_eq!(context(printed), Some(("21k/200k tokens (10%)".to_owned(), tidy.to_owned())));
        assert_eq!(context("Usage: /btw <your question>"), None);
    }

    #[test]
    fn what_waits_for_a_choice_is_no_page() {
        let memory = format!(
            "{RULE}\n  Memory\n\n  ❯ User instructions\n\n  ↑/↓ to navigate · enter to select · esc \
             to close"
        );
        assert!(open(&rows(&memory), 100, None).is_none());
        // Said in the conversation.
        let said = "⏺ The tabs are:\n  Settings  Status   Config   Usage   Stats\n\n  esc to close";
        assert!(open(&rows(said), 100, None).is_none());
    }
}

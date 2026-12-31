// SPDX-License-Identifier: Apache-2.0

//! The pages of Codex that a person opens to read: its status with three tabs, and the diff at the
//! right of the conversation. They wait for nothing. As Codex 0.180 draws them. Its usage is none: that
//! is a menu, which can use up a reset of the person's account.

use crate::menus;
use kr_plugin::View;
use kr_plugin::api::Card;
use kr_plugin::page;

/// The card of the page that is open.
pub fn card(view: &View) -> Option<Card> {
    if view.cursor_shown() {
        return None;
    }
    let rows = view.text_rows();
    let last = rows.iter().rposition(|row| !row.trim().is_empty())?;
    let page = status(&rows[..=last], view.cols()).or_else(|| diff(view, &rows[..=last]))?;
    let shown = (page.first..=last).filter_map(|at| u16::try_from(at).ok()).collect();
    Some(page::card(view.picture(), page.name, shown, page.lines, &page.more))
}

struct Page {
    name: &'static str,
    /// Its first row on the screen.
    first: usize,
    lines: Vec<String>,
    /// The keys that show more of it.
    more: Vec<&'static str>,
}

fn status(rows: &[String], cols: usize) -> Option<Page> {
    let first = rows.iter().rposition(|row| row.starts_with("  >_ Session status "))?;
    let (keys, rows) = rows[first..].split_last()?;
    // Its own, not those of a menu below such words in the conversation.
    let own = ["←/→ tabs", "←→ "].iter().any(|own| keys.trim_start().starts_with(own));
    if !(own && keys.contains("esc")) {
        return None;
    }
    let tabs = |row: &String| row.split_whitespace().eq(["Overview", "Configuration", "Session"]);
    let body = &rows[rows.iter().position(tabs)? + 1..];
    // One line may be marked, for copying it.
    let read = |row: &String| {
        let row = unbarred(&row.replacen('›', " ", 1));
        let (indent, words) = row.split_at(row.len() - row.trim_start().len());
        format!("{indent}{}", words.replace("  (", " ("))
    };
    let lines = page::lines(&body.iter().map(read).collect::<Vec<_>>(), cols);
    Some(Page { name: "Status", first, lines, more: vec!["left", "right"] })
}

/// Without a bar, beside which the number stands: "[████████░░░░] 63% left".
fn unbarred(row: &str) -> String {
    let bar = row.split_once('[').and_then(|(before, rest)| {
        let (bar, after) = rest.split_once("] ")?;
        let drawn = |c: char| ('\u{2580}'..='\u{259f}').contains(&c) || c == ' ';
        (!bar.is_empty() && bar.chars().all(drawn)).then(|| format!("{before}{after}"))
    });
    bar.unwrap_or_else(|| row.to_owned())
}

/// The diff has a pane of its own at the right, or all of a narrow terminal.
fn diff(view: &View, rows: &[String]) -> Option<Page> {
    let cols = u16::try_from(view.cols()).ok()?;
    let before = |row: usize, to: u16| view.chars(row as u16, 0, to);
    // By columns: a sign on the other side may be as wide as two.
    let edge = rows.first()?.chars().position(|c| c == '│');
    let edge = edge.and_then(|at| (1..=cols).find(|to| before(0, *to) > at)).unwrap_or(0);
    let pane = |row: usize| rows[row].chars().skip(before(row, edge)).collect::<String>();
    let (head, last) = (pane(0), rows.len() - 1);
    let title = head.trim_start().starts_with("Diff ") && head.contains('×');
    if !title || !pane(last).trim_start().starts_with("esc close · ↑/↓ read") {
        return None;
    }
    // Something on the other side may wait for the person.
    let beside = |row: usize| rows[row].chars().take(before(row, edge)).collect::<String>();
    if menus::asks(&(0..=last).map(beside).collect::<Vec<_>>(), false).is_some() {
        return None;
    }
    // Its words begin one column from the left, and end before the arrow's, which is the last but one.
    let widest = usize::from(cols - edge).saturating_sub(3);
    let mut more = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut above = String::new();
    for at in 1..last {
        let row = pane(at);
        // An arrow in that column says that it goes on there, right behind words that fill the row.
        let edge = view.row_end(at as u16) + 1 == cols;
        let (row, key) = match row.trim_end() {
            row if edge && row.ends_with('↑') => (row.trim_end_matches('↑'), Some("pageup")),
            row if edge && row.ends_with('↓') => (row.trim_end_matches('↓'), Some("pagedown")),
            row => (row, None),
        };
        more.extend(key);
        let row = row.strip_prefix(' ').unwrap_or(row).trim_end();
        match lines.last_mut().filter(|_| is_the_rest(row)) {
            Some(line) => page::join(line, &above, row, widest, 0),
            None => lines.push(row.to_owned()),
        }
        row.clone_into(&mut above);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Some(Page { name: "Diff", first: 0, lines, more })
}

/// Whether this row of a diff had no room in the one above. All lines of a diff begin with a sign,
/// and those about a file with one of these words.
fn is_the_rest(row: &str) -> bool {
    const FILE: [&str; 10] = [
        "diff ",
        "index ",
        "new ",
        "old ",
        "deleted ",
        "similarity ",
        "dissimilarity ",
        "rename ",
        "copy ",
        "Binary ",
    ];
    row.starts_with(char::is_alphanumeric) && !FILE.iter().any(|word| row.starts_with(word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::api::{Row, Screen};

    fn rows(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_status_reads_well_on_a_phone() {
        let screen = "• Hello there.

  >_ Session status                                                                       v0.180.0

   Overview   Configuration   Session

  Model:               GPT-6 Luna (reasoning medium, summaries auto)
› Token usage:         2 total  (1 input + 1 output)
  Context window:      [██████████████████░░] 92% left (20.6K used / 258K)
  Limits:              not available for this account

  ←/→ tabs · ↑/↓/j/k select · enter copy · c copy all · esc close";
        let page = status(&rows(screen), 100).unwrap();
        assert_eq!((page.first, &page.more[..]), (2, &["left", "right"][..]));
        assert_eq!(
            page.lines,
            [
                "Model: GPT-6 Luna (reasoning medium, summaries auto)",
                "Token usage: 2 total (1 input + 1 output)",
                "Context window: 92% left (20.6K used / 258K)",
                "Limits: not available for this account"
            ]
        );
        let narrow = "  >_ Session status               v0.180.0

   Overview   Configuration   Session

  Server:         unix:///home/me/codex/
                  251.screen
                  (v0.180.0)
  Model:          GPT-6 Luna (reasoning
                  medium, summaries auto)

  ←→  ↑/↓/j/k  c all  esc";
        let page = status(&rows(narrow), 44).unwrap();
        let server = "Server: unix:///home/me/codex/251.screen (v0.180.0)";
        let model = "Model: GPT-6 Luna (reasoning medium, summaries auto)";
        assert_eq!(page.lines, [server, model]);
    }

    fn view(text: &str, cols: u16) -> View {
        let row = |text: &str| Row { text: text.to_owned(), ..Row::default() };
        let rows = (0..).zip(text.lines()).map(|(at, text)| (at, row(text))).collect();
        View::of(Screen { cols, lines: 40, rows, ..Screen::default() })
    }

    fn read(text: &str, cols: u16) -> Option<Page> {
        diff(&view(text, cols), &rows(text))
    }

    #[test]
    fn a_diff_stands_beside_the_conversation_or_alone() {
        let beside = "                               │ Diff       ×                 +  ›
  >_ OpenAI Codex (v0.180.0)   │ +words                          ↑
     ~/work                    │ @@ -0,0 +1,60 @@
                               │ +Trend ↑
                               │ +line 7 of a long file with some↓
  GPT-6 Luna default · ~/work  │
                               │ esc close · ↑/↓ read · f3 find …";
        let page = read(beside, 67).unwrap();
        assert_eq!(page.more, ["pageup", "pagedown"]);
        let lines = ["+words", "@@ -0,0 +1,60 @@", "+Trend ↑", "+line 7 of a long file with some"];
        assert_eq!(page.lines, lines);
        // Something may wait for the person at its left.
        let asks = beside.replace("     ~/work    ", "› 1. Yes, go   ");
        assert!(read(&asks, 67).is_none());
        let alone = " Diff       ×                         +  ›
 diff --git a/notes/of/today/a.txt b/
 notes/of/today/a.txt
 index 5626abf..f60c4bd 100644
 @@ -1 +1,45 @@
  one
 +This line is a good deal longer than the
 pane is wide, so that it is broken
 +https://example.com/a/very/long/address/
 that-has-no-room/in-one-row/of/the/pane?
 with=a-query&and=more
 +Trend ↑
 +春节
 01234567890123456789012345678901234567890
 12345678901234567890123456789            ↓

 esc close · ↑/↓ read · f3 find …";
        let page = read(alone, 44).unwrap();
        assert_eq!(page.more, ["pagedown"]);
        assert_eq!(
            page.lines,
            [
                "diff --git a/notes/of/today/a.txt b/notes/of/today/a.txt",
                "index 5626abf..f60c4bd 100644",
                "@@ -1 +1,45 @@",
                " one",
                "+This line is a good deal longer than the pane is wide, so that it is broken",
                "+https://example.com/a/very/long/address/that-has-no-room/in-one-row/of/the/pane?\
                 with=a-query&and=more",
                "+Trend ↑",
                "+春节 0123456789012345678901234567890123456789012345678901234567890123456789",
            ]
        );
    }

    #[test]
    fn a_diff_keeps_its_signs_beside_wide_letters() {
        let wide = "             │ Diff       ×       +  ›
  春 节       │ +words
             │ esc close · ↑/↓ read";
        // Each of them is two columns wide, so the row has two letters less before the pane.
        let wide = wide.replace("  春 节       │", "  春 节     │");
        let mut screen = Screen { cols: 40, lines: 4, ..Screen::default() };
        for (at, text) in (0..).zip(wide.lines()) {
            let wide = if at == 1 { vec![3, 6] } else { Vec::new() };
            screen.rows.insert(at, Row { text: text.to_owned(), wide, ..Row::default() });
        }
        assert_eq!(diff(&View::of(screen), &rows(&wide)).unwrap().lines, ["+words"]);
    }

    #[test]
    fn a_menu_is_no_page() {
        for title in ["Usage", "Usage limit resets", "Use this reset?", "Hooks"] {
            let menu = format!("\n\n  {title}\n\n› 1. Use reset\n  2. Cancel\n\n  esc close");
            assert!(status(&rows(&menu), 100).is_none() && read(&menu, 100).is_none(), "{title}");
        }
        // Said in the conversation.
        let said = "  >_ Session status \n\n  Overview   Configuration   Session\n\n";
        for below in ["› Ask", "  Which one?\n  enter to submit | ←/→ to navigate | esc to cancel"]
        {
            assert!(status(&rows(&format!("{said}{below}")), 100).is_none(), "{below}");
        }
    }
}

// SPDX-License-Identifier: Apache-2.0

//! A page that a person opened in a program to read, such as its usage or its status, for a phone. A
//! phone is narrower than most terminals and breaks the lines itself, so it gets each one whole.

use crate::api::Card;
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr;

/// The card of a page. `rows` are those of it on the screen, without any in which something turns.
/// `lines` is what the person reads, see [`lines`]. `more`: the keys that show more of it, of "left",
/// "right", "pageup" and "pagedown". Esc has to close it.
pub fn card(picture: u64, name: &str, rows: Vec<u16>, lines: Vec<String>, more: &[&str]) -> Card {
    let keys = more.iter().chain(&["esc"]).map(|key| (*key).to_owned()).collect();
    Card {
        picture,
        rows,
        says: lines,
        // For an app from before there were pages, which says that something waits.
        text: format!("{name} is open. Esc closes it."),
        keys,
        types: BTreeMap::new(),
        only_back: false,
        page: Some(name.to_owned()),
    }
}

/// The lines of a page whose rows a program broke for a terminal of so many columns. What it broke is
/// one line again, a name and its value stand side by side, and one empty line is left between the
/// parts. Tables stay as they are drawn.
pub fn lines<T: AsRef<str>>(rows: &[T], cols: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut above = "";
    let long = |row: &T| row.as_ref().trim_end().width();
    let widest = rows.iter().map(long).max().unwrap_or_default();
    // Where the first row of the last line begins, and where its value does.
    let (mut begins, mut value) = (0, None);
    for row in rows {
        let row = row.as_ref().trim_end();
        let words = row.trim_start();
        let indent = row.chars().count() - words.chars().count();
        if words.is_empty() {
            if !above.is_empty() {
                lines.push(String::new());
            }
        } else if let Some(line) = lines.last_mut()
            && goes_on(above, words, indent, begins, value, cols)
        {
            join(line, above, words, widest, indent);
            if value.is_none() && indent > begins {
                value = Some(indent);
            }
        } else {
            (begins, value) = (indent, gap(row).map(|(_, value)| value));
            lines.push(named(row));
        }
        above = row;
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let indent = |line: &String| line.len() - line.trim_start_matches(' ').len();
    let least = lines.iter().filter(|line| !line.is_empty()).map(indent).min().unwrap_or_default();
    lines.iter().map(|line| line.get(least..).unwrap_or_default().to_owned()).collect()
}

/// Puts to a line what had no room in its last row, `above`. `widest`: how wide the rows are, all of
/// which begin at the column `indent`.
pub fn join(line: &mut String, above: &str, words: &str, widest: usize, indent: usize) {
    let (last, first) = (above.rsplit(' ').next(), words.split(' ').next());
    let (last, first) = (last.unwrap_or_default(), first.unwrap_or_default());
    // A word is broken behind such a sign, and anywhere if a row has no room for the whole of it.
    let sign = last.ends_with('/')
        || last.ends_with('-') && last != "-" && !last.ends_with("--")
        || last.ends_with('?') && last.contains('/');
    let word = last.width() + first.width();
    let inside = sign || above.width() >= widest && word > widest.saturating_sub(indent);
    line.push_str(if inside { "" } else { " " });
    line.push_str(words);
}

/// Whether these words stand in a row of their own only because they had no room in the one above.
fn goes_on(
    above: &str,
    words: &str,
    indent: usize,
    begins: usize,
    value: Option<usize>,
    cols: usize,
) -> bool {
    /// A value that stands this far in belongs to the name above it. Less is a list below that.
    const VALUE: usize = 8;
    /// Programs keep some columns free at the right, and no prose of theirs is wider than this.
    const FREE: usize = 4;
    const PROSE: usize = 84;
    let first = words.split(' ').next().unwrap_or_default();
    // The name of something is never the rest of a line.
    if above.is_empty() || gap(words).is_some() || first.ends_with(':') {
        return false;
    }
    if above.ends_with(':') && gap(above).is_none() {
        // A name whose value has a row of its own.
        let plain = words.starts_with(|c: char| c.is_alphanumeric() || "/~(<".contains(c));
        let there = indent == begins || indent >= begins + VALUE;
        return plain && there && !words.contains(": ");
    }
    let full = above.chars().count() + 1 + first.chars().count() + FREE > cols.min(PROSE);
    // A sentence, and most other lines, begin with a large letter.
    let middle = above.ends_with(['·', ','])
        || words.starts_with(|c: char| c.is_lowercase() || c.is_ascii_digit() || c == '(');
    let table = gap(above).is_some_and(|(name, _)| !name.ends_with(':'));
    match value == Some(indent) {
        true => full || words.starts_with('('),
        false => full && middle && indent <= begins && !table,
    }
}

/// What stands before the last gap of a row, where there is one, and the column after it.
fn gap(row: &str) -> Option<(&str, usize)> {
    let from = row.len() - row.trim_start().len();
    let at = from + row[from..].rfind("  ")?;
    let name = row[..at].trim_end();
    Some((name, row[..at + 2].chars().count()))
}

/// "Version:      2.1" without the gap, which only lines the values up.
fn named(row: &str) -> String {
    match gap(row) {
        Some((name, _)) if name.ends_with(':') && gap(name).is_none() => {
            format!("{name} {}", row[name.len()..].trim_start())
        }
        _ => row.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(page: &str, cols: usize) -> Vec<String> {
        lines(&page.lines().collect::<Vec<_>>(), cols)
    }

    // As Codex 0.180 draws its status on 44 columns.
    #[test]
    fn what_a_program_broke_is_one_line_again() {
        let page = "

  Model:          GPT-6 Luna (reasoning
                  medium, summaries auto)
  Collaboration mode:  Default

  Session:
                  01a2ca81-531d-7b42-b16e-
                  62188caaec89

";
        let whole = [
            "Model: GPT-6 Luna (reasoning medium, summaries auto)",
            "Collaboration mode: Default",
            "",
            "Session: 01a2ca81-531d-7b42-b16e-62188caaec89",
        ];
        assert_eq!(read(page, 44), whole);
    }

    // As Claude Code 2.1.358 draws its usage and its status on 44 columns.
    #[test]
    fn what_is_a_line_of_its_own_stays_one() {
        let page = "
  What's contributing to your usage?
  Approximate · sessions on this computer
  only

  71%  Start fresh when you switch tasks ·
       run /clear
  64%  Review sessions active over many
       hours · whole sessions with requests
       in 8 or more separate hours
  38%  Save max effort for hard tasks
  17%  Check which model subagents use

  Skills                  % of usage
  /release-notes                  5%
  /code-review                    2%";
        let whole = [
            "What's contributing to your usage?",
            "Approximate · sessions on this computer only",
            "",
            "71%  Start fresh when you switch tasks · run /clear",
            "64%  Review sessions active over many hours · whole sessions with requests in 8 or more \
             separate hours",
            "38%  Save max effort for hard tasks",
            "17%  Check which model subagents use",
            "",
            "Skills                  % of usage",
            "/release-notes                  5%",
            "/code-review                    2%",
        ];
        assert_eq!(read(page, 44), whole);
        let page = "
  Session ID:
  e60a6bec-c7a5-4a73-8611-f41ad1112f14
  cwd:
  /private/tmp/notes
  Usage by model:
       claude-opus-5-6:  1.3k input, 554
  output, 51.0k cache read, 7.1k cache
  write ($0.0619)
  Prompt cache (main):   3 requests · 88%
  of input tokens from cache";
        let whole = [
            "Session ID: e60a6bec-c7a5-4a73-8611-f41ad1112f14",
            "cwd: /private/tmp/notes",
            "Usage by model:",
            "     claude-opus-5-6: 1.3k input, 554 output, 51.0k cache read, 7.1k cache write \
             ($0.0619)",
            "Prompt cache (main): 3 requests · 88% of input tokens from cache",
        ];
        assert_eq!(read(page, 44), whole);
    }

    // As Codex 0.180 and Claude Code 2.1.358 do it on 40 columns.
    #[test]
    fn a_long_word_that_was_broken_is_whole_again() {
        let page = "
  Session:        01a2cac2-5b7d-7960-8c
                  3e-0aadd619f4fe
  Forked from:    <none>";
        let whole = ["Session: 01a2cac2-5b7d-7960-8c3e-0aadd619f4fe", "Forked from: <none>"];
        assert_eq!(read(page, 40), whole);
        let page = "
  Session ID:
  e60a6bec-c7a5-4a73-8611-f41ad1112f14
  cwd: /private/tmp/notes
  For more help: https://code.claude.c
  om/docs/en/overview";
        let whole = [
            "Session ID: e60a6bec-c7a5-4a73-8611-f41ad1112f14",
            "cwd: /private/tmp/notes",
            "For more help: https://code.claude.com/docs/en/overview",
        ];
        assert_eq!(read(page, 40), whole);
    }

    // On a terminal that is wide enough nothing was broken, however alike it looks.
    #[test]
    fn a_wide_terminal_breaks_only_prose() {
        let page = "
  Current week
  resets on Friday
  64%  Review sessions active over many hours · whole sessions with requests in 8
       or more separate hours";
        let whole = [
            "Current week",
            "resets on Friday",
            "64%  Review sessions active over many hours · whole sessions with requests in 8 or more \
             separate hours",
        ];
        assert_eq!(read(page, 160), whole);
    }
}

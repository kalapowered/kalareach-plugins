// SPDX-License-Identifier: Apache-2.0

//! What stands on the terminal. It is drawn below what the shell printed and grows downwards, so
//! the terminal keeps the rows that have left it at the top.

use super::app::{Mode, State};
use std::fmt::Write as _;
use std::io::Write as _;

/// Words behind a mark. The rows after the first stand below the words.
#[derive(Clone)]
pub struct Line {
    mark: String,
    pub text: String,
    /// It fills the row and is never broken.
    whole: bool,
}

impl Line {
    pub fn new(mark: &str, text: &str) -> Line {
        Line { mark: mark.into(), text: text.into(), whole: false }
    }

    pub fn whole(text: &str) -> Line {
        Line { whole: true, ..Line::new("", text) }
    }

    pub fn empty() -> Line {
        Line::new("", "")
    }

    fn rows(&self, width: usize) -> Vec<String> {
        if self.whole {
            return vec![self.text.chars().take(width).collect()];
        }
        let margin = self.mark.chars().count();
        let mut rows = Vec::new();
        for text in self.text.split('\n') {
            let letters: Vec<char> = text.chars().collect();
            for (from, to) in wrap(&letters, width.saturating_sub(margin + 1).max(8)) {
                let mark = if rows.is_empty() { self.mark.clone() } else { " ".repeat(margin) };
                let words: String = letters[from..to].iter().collect();
                rows.push(format!("{mark}{words}").trim_end().to_owned());
            }
        }
        rows
    }
}

/// The pieces of a line that fit into this width, broken behind a space where there is one.
fn wrap(letters: &[char], width: usize) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let mut from = 0;
    while letters.len() - from > width {
        let space = (from..=from + width).rev().find(|at| letters[*at] == ' ' && *at > from);
        let to = space.map_or(from + width, |at| at + 1);
        rows.push((from, to));
        from = to;
    }
    rows.push((from, letters.len()));
    rows
}

/// The words in the prompt, and where the next one goes.
#[derive(Default, Clone)]
pub struct Draft {
    pub letters: Vec<char>,
    pub at: usize,
}

impl Draft {
    pub fn of(text: &str) -> Draft {
        let letters: Vec<char> = text.chars().collect();
        Draft { at: letters.len(), letters }
    }

    pub fn text(&self) -> String {
        self.letters.iter().collect()
    }

    pub fn insert(&mut self, text: &str) {
        for letter in text.chars() {
            self.letters.insert(self.at, letter);
            self.at += 1;
        }
    }

    fn rows(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let (mut rows, mut cursor, mut before) = (Vec::new(), (0, 0), 0);
        for line in self.letters.split(|letter| *letter == '\n') {
            for (from, to) in wrap(line, width.saturating_sub(4).max(8)) {
                if self.at >= before + from && self.at <= before + to {
                    cursor = (rows.len(), 2 + self.at - before - from);
                }
                let mark = if rows.is_empty() { "❯\u{a0}" } else { "  " };
                rows.push(format!("{mark}{}", line[from..to].iter().collect::<String>()));
            }
            before += line.len() + 1;
        }
        (rows, cursor)
    }
}

const SPINNER: [char; 6] = ['·', '✢', '*', '✶', '✻', '✽'];

/// All rows, and the place of the cursor among them.
fn rows(state: &State, width: usize) -> (Vec<String>, (usize, usize)) {
    let mut rows = Vec::new();
    let line = "─".repeat(width);
    let with = |rows: &mut Vec<String>, lines: &[Line]| {
        rows.extend(lines.iter().flat_map(|line| line.rows(width)));
    };
    if state.trusted {
        rows.extend(state.banner());
        rows.extend([String::new(), String::new()]);
        for block in &state.blocks {
            with(&mut rows, block);
            rows.push(String::new());
        }
    } else {
        rows.push(String::new());
    }
    if let Some(dialog) = state.dialogs.front() {
        rows.push(line);
        with(&mut rows, &dialog.lines());
        let at = rows.iter().rposition(|row| row.contains('❯')).unwrap_or(rows.len() - 1);
        return (rows, (at, 1));
    }
    if !state.trusted {
        return (rows, (0, 0));
    }
    let waiting = state.queue.len();
    for (at, words) in state.queue.iter().enumerate() {
        with(&mut rows, &[Line::new("❯ ", words)]);
        if at + 1 == waiting {
            rows.push("  ⎿  Queued · ctrl+enter to send now".into());
        }
        rows.push(String::new());
    }
    if let Some(turn) = &state.turn {
        let seconds = turn.began.elapsed().as_secs();
        let mark = SPINNER[turn.began.elapsed().as_millis() as usize / 200 % SPINNER.len()];
        let mut about = turn.hook.iter().cloned().collect::<Vec<_>>();
        if seconds > 1 || turn.hook.is_some() {
            about.push(format!("{seconds}s"));
        }
        if seconds > 1 {
            about.push(format!("↓ {} tokens", seconds * 25));
        }
        let about =
            if about.is_empty() { String::new() } else { format!(" ({})", about.join(" · ")) };
        rows.extend([format!("{mark} {}…{about}", turn.verb), String::new()]);
    }
    rows.push(line.clone());
    let first = rows.len();
    let (mut prompt, (row, column)) = state.draft.rows(width);
    if state.draft.letters.is_empty() && waiting > 0 {
        prompt = vec!["❯\u{a0}\x1b[2mPress up to edit queued messages\x1b[22m".into()];
    }
    rows.append(&mut prompt);
    rows.push(line);
    rows.push(footer(state, width));
    if state.continues {
        rows.push("  Continuing automatically at Jan 2, 2027 at 3pm · esc to cancel".into());
    }
    (rows, (first + row, column))
}

fn footer(state: &State, width: usize) -> String {
    let empty = state.draft.letters.is_empty();
    let mut left = if state.leaving.is_some() {
        "  ctrl+c again to exit".to_owned()
    } else {
        let mut parts = vec![match state.mode {
            Mode::Default => "  ⏸ manual mode on".to_owned(),
            Mode::AcceptEdits => "  ⏵⏵ accept edits on (shift+tab to cycle)".to_owned(),
            Mode::Plan => "  ⏸ plan mode on (shift+tab to cycle)".to_owned(),
            Mode::Auto => "  ⏵⏵ auto mode on (shift+tab to cycle)".to_owned(),
        }];
        if empty {
            match (&state.turn, state.mode) {
                (Some(_), _) => parts.push("esc to interrupt".into()),
                (None, Mode::Default) => parts.push("? for shortcuts".into()),
                (None, _) => {}
            }
            parts.push("← for agents".into());
        }
        parts.join(" · ")
    };
    let mut right = format!("◐ {} · /effort", state.effort);
    if state.stashed.is_some() {
        right += " · draft stashed";
    }
    let room = width.saturating_sub(2 + left.chars().count() + right.chars().count());
    if room > 1 {
        let _ = write!(left, "{}{right}", " ".repeat(room));
    }
    left
}

/// What was drawn last.
#[derive(Default)]
pub struct Page {
    rows: Vec<String>,
    /// The row and the column that the terminal's cursor is in.
    at: usize,
    column: usize,
    /// The rows above this one have left the terminal for good, also when fewer are left.
    top: usize,
    size: (usize, usize),
}

impl Page {
    /// Draws what is different from the last time.
    pub fn draw(&mut self, state: &State) {
        let size = crossterm::terminal::size().unwrap_or((100, 40));
        let size = (usize::from(size.0).max(20), usize::from(size.1).max(5));
        let (rows, (row, column)) = rows(state, size.0);
        if (&rows, row, column, size) == (&self.rows, self.at, self.column, self.size) {
            // The real one prints nothing at rest either.
            return;
        }
        let same = rows.iter().zip(&self.rows).take_while(|(new, old)| new == old).count();
        let mut out = String::from("\x1b[?2026h");
        let mut from = same;
        if size != self.size && !self.rows.is_empty() || rows.len() <= self.top {
            out += "\x1b[2J\x1b[H";
            from = rows.len().saturating_sub(size.1);
            self.top = from;
        } else {
            // Below the last row there is none to go down to, so that one is drawn again.
            let last = self.rows.len().min(rows.len()).saturating_sub(1);
            from = from.max(self.top).min(last);
            up(&mut out, self.at.saturating_sub(from));
            if from > self.at {
                let _ = write!(out, "\x1b[{}B", from - self.at);
            }
            out.push('\r');
        }
        if same < rows.len() || rows.len() < self.rows.len() || size != self.size {
            out += "\x1b[J";
            out += &rows[from..].join("\r\n");
            up(&mut out, rows.len() - 1 - row);
        } else if row > from {
            let _ = write!(out, "\x1b[{}B", row - from);
        } else {
            up(&mut out, from - row);
        }
        let _ = write!(out, "\r\x1b[{column}C\x1b[?2026l");
        if column == 0 {
            out = out.replace("\r\x1b[0C", "\r");
        }
        self.top = self.top.max(rows.len().saturating_sub(size.1));
        self.rows = rows;
        (self.at, self.column) = (row, column);
        self.size = size;
        let mut to = std::io::stdout().lock();
        // Whoever closes the terminal ends this process too.
        let _ = to.write_all(out.as_bytes()).and_then(|()| to.flush());
    }

    /// Goes below everything, for whatever is printed next.
    pub fn leave(&mut self) {
        let down = self.rows.len().saturating_sub(1 + self.at);
        let down = if down > 0 { format!("\x1b[{down}B") } else { String::new() };
        print!("{down}\r\n");
        let _ = std::io::stdout().flush();
        *self = Page::default();
    }

    /// Begins on an empty terminal, for another conversation or after a pause.
    pub fn clear(&mut self) {
        print!("\x1b[2J\x1b[3J\x1b[H");
        *self = Page::default();
    }
}

fn up(out: &mut String, rows: usize) {
    if rows > 0 {
        let _ = write!(out, "\x1b[{rows}A");
    }
}

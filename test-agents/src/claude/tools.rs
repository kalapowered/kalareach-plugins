// SPDX-License-Identifier: Apache-2.0

//! What each tool shows, asks and leaves behind.

use super::dialog::{About, Choice, Dialog, Look, choices};
use super::page::Line;
use super::turn::Nudge;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

/// One use of a tool.
pub struct Call {
    pub tool: String,
    pub input: Value,
    /// "Bash(ls)".
    pub title: String,
    /// What is asked first, if it is.
    pub asks: Option<Dialog>,
    /// What a hook may choose besides yes and no.
    pub offers: Value,
    /// So many of the choices, from the first one, mean yes.
    pub yes: usize,
}

fn dialog(head: Vec<Line>, choices: Vec<Choice>, foot: &str, to: &Sender<Nudge>) -> Dialog {
    Dialog {
        head,
        choices,
        foot: vec![Line::empty(), Line::new(" ", foot)],
        at: 0,
        look: Look::Close,
        ticks: None,
        typed: None,
        waits_for: "permission prompt",
        about: About::Turn(to.clone()),
    }
}

/// A row of this sign from one side to the other.
fn across(sign: &str) -> Line {
    let width = crossterm::terminal::size().map_or(100, |size| size.0);
    Line::whole(&sign.repeat(width.into()))
}

fn dashes() -> Line {
    across("╌")
}

pub fn command(command: &str, folder: &Path, asks: bool, to: &Sender<Nudge>) -> Call {
    let place = folder.to_string_lossy();
    let about = "Run a command for the test";
    let head = vec![
        Line::new(" ", "Bash command"),
        Line::new(" ", about),
        Line::empty(),
        dashes(),
        Line::new(" ", command),
        dashes(),
        Line::empty(),
        Line::new(" ", "Do you want to proceed?"),
    ];
    let answers = choices(&[
        "Yes",
        &format!("Yes, and always allow access to {place} from this project"),
        "Yes, and switch to auto mode · auto mode handles these prompts for you",
        "No",
    ]);
    Call {
        tool: "Bash".into(),
        input: json!({ "command": command, "description": about }),
        title: format!("Bash({command})"),
        asks: asks.then(|| dialog(head, answers, "tab to amend · esc to cancel", to)),
        offers: json!([
            { "type": "addDirectories", "directories": [place], "destination": "session" },
            { "type": "setMode", "mode": "acceptEdits", "destination": "session" },
        ]),
        yes: 3,
    }
}

/// A new text for a file: all of it, or `old` in it.
pub struct Change {
    pub path: PathBuf,
    pub old: Option<String>,
    pub new: String,
}

impl Change {
    pub fn call(&self, asks: bool, to: &Sender<Nudge>) -> Call {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (title, question) = match &self.old {
            Some(_) => ("Edit file", format!("Do you want to make this edit to {name}?")),
            None => ("Create file", format!("Do you want to create {name}?")),
        };
        let mut head = vec![Line::new(" ", title), Line::new(" ", &name), Line::empty(), dashes()];
        head.extend(self.shown(" "));
        head.extend([dashes(), Line::empty(), Line::new(" ", &question)]);
        let answers = choices(&[
            "Yes",
            "Yes, and switch to accept edits (auto-approve file edits and common file commands) \
             for this session (shift+tab)",
            "No",
        ]);
        let path = self.path.to_string_lossy();
        let (tool, input, title) = match &self.old {
            Some(old) => (
                "Edit",
                json!({
                    "file_path": path, "old_string": old, "new_string": self.new,
                    "replace_all": false,
                }),
                format!("Update({name})"),
            ),
            None => (
                "Write",
                json!({ "file_path": path, "content": self.new }),
                format!("Write({name})"),
            ),
        };
        Call {
            tool: tool.into(),
            input,
            title,
            asks: asks.then(|| dialog(head, answers, "tab to amend · esc to cancel", to)),
            offers: json!([{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]),
            yes: 2,
        }
    }

    /// The rows with their numbers, and a sign where something changes.
    pub fn shown(&self, margin: &str) -> Vec<Line> {
        let Some(old) = &self.old else {
            let rows = self.new.lines().enumerate();
            return rows.map(|(at, row)| numbered(margin, at + 1, "  ", row)).collect();
        };
        let before = std::fs::read_to_string(&self.path).unwrap_or_default();
        let Some(patch) = patch(&before, old, &self.new) else { return Vec::new() };
        let (mut from, mut to) = (patch.from, patch.from);
        let mut lines = Vec::new();
        for line in &patch.lines {
            let (sign, row) = line.split_at(1);
            let at = if sign == "+" { to } else { from };
            from += usize::from(sign != "+");
            to += usize::from(sign != "-");
            lines.push(numbered(margin, at, &format!(" {sign}"), row));
        }
        lines
    }

    /// Does it, and says what a tool says about it.
    pub fn make(&self) -> Result<Value, String> {
        let path = self.path.to_string_lossy();
        let before = std::fs::read_to_string(&self.path).ok();
        let (after, patch) = match (&self.old, &before) {
            (None, _) => (self.new.clone(), None),
            (Some(old), Some(before)) if before.contains(old.as_str()) => {
                (before.replacen(old, &self.new, 1), patch(before, old, &self.new))
            }
            _ => return Err("String to replace not found in file.".into()),
        };
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        std::fs::write(&self.path, after).map_err(|why| why.to_string())?;
        let patch: Vec<Value> = patch.iter().map(Patch::json).collect();
        Ok(match &self.old {
            None => json!({
                "type": if before.is_some() { "update" } else { "create" },
                "filePath": path, "content": self.new, "structuredPatch": patch,
                "originalFile": before, "userModified": false,
            }),
            Some(old) => json!({
                "filePath": path, "oldString": old, "newString": self.new,
                "originalFile": before, "structuredPatch": patch, "userModified": false,
                "replaceAll": false,
            }),
        })
    }
}

fn numbered(margin: &str, at: usize, sign: &str, row: &str) -> Line {
    Line::new(&format!("{margin}{at}{sign}"), row)
}

struct Patch {
    from: usize,
    old: usize,
    new: usize,
    /// With " ", "-" or "+" in front.
    lines: Vec<String>,
}

impl Patch {
    fn json(&self) -> Value {
        json!({
            "oldStart": self.from, "oldLines": self.old,
            "newStart": self.from, "newLines": self.new, "lines": self.lines,
        })
    }
}

/// The lines that change, with up to three on both sides.
fn patch(before: &str, old: &str, new: &str) -> Option<Patch> {
    let at = before.find(old)?;
    let after = before.replacen(old, new, 1);
    let (rows, after): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let first = before[..at].matches('\n').count();
    let many = old.lines().count().max(1);
    let grown = (many + after.len()).saturating_sub(rows.len());
    let from = first.saturating_sub(3);
    let end = (first + many + 3).min(rows.len());
    let mut lines = Vec::new();
    lines.extend(rows[from..first].iter().map(|row| format!(" {row}")));
    lines.extend(rows[first..first + many].iter().map(|row| format!("-{row}")));
    lines.extend(after[first..first + grown].iter().map(|row| format!("+{row}")));
    lines.extend(rows[first + many..end].iter().map(|row| format!(" {row}")));
    let old = end - from;
    Some(Patch { from: from + 1, old, new: (old + grown).saturating_sub(many), lines })
}

pub fn question(text: &str, answers: &[String], to: &Sender<Nudge>) -> Call {
    // "Which pet?" is about a pet.
    let last = text.trim_end_matches('?').split_whitespace().last().unwrap_or("Question");
    let mut letters = last.chars();
    let name: String =
        letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).take(12).collect();
    let options: Vec<Value> =
        answers.iter().map(|one| json!({ "label": one, "description": one })).collect();
    let mut choices: Vec<Choice> =
        answers.iter().map(|one| Choice { label: one.clone(), below: Some(one.clone()) }).collect();
    choices.push(Choice { label: "Type something else".into(), below: None });
    Call {
        tool: "AskUserQuestion".into(),
        input: json!({ "questions": [{
            "question": text, "header": name, "options": options, "multiSelect": false,
        }] }),
        title: String::new(),
        asks: Some(Dialog {
            head: vec![
                Line::new("  ", &format!("Ask · {name}")),
                Line::empty(),
                Line::new("  ", text),
            ],
            choices,
            foot: vec![
                Line::empty(),
                Line::new("  ", "↑/↓ to navigate · enter to select · esc to cancel"),
            ],
            at: 0,
            look: Look::Wide,
            ticks: None,
            typed: Some(String::new()),
            waits_for: "input needed",
            about: About::Turn(to.clone()),
        }),
        offers: Value::Null,
        yes: answers.len() + 1,
    }
}

pub fn plan(plan: &str, file: &Path, to: &Sender<Nudge>) -> Call {
    let mut head = vec![
        Line::new(" ", "Ready to code?"),
        Line::new(" ", "Here is Claude's plan:"),
        Line::empty(),
        dashes(),
    ];
    head.extend(plan.lines().map(|line| Line::new(" ", line)));
    head.extend([
        dashes(),
        Line::empty(),
        across("─"),
        Line::new(" ", "Would you like to proceed?"),
        Line::empty(),
    ]);
    let mut answers = choices(&[
        "Yes, and use auto mode",
        "Yes, manually approve edits",
        "Tell Claude what to change",
    ]);
    answers[2].below = Some("shift+tab to approve with this feedback".into());
    Call {
        tool: "ExitPlanMode".into(),
        input: json!({ "plan": plan, "planFilePath": file.to_string_lossy() }),
        title: String::new(),
        asks: Some(Dialog {
            typed: Some(String::new()),
            ..dialog(head, answers, "esc to cancel", to)
        }),
        offers: Value::Null,
        yes: 2,
    }
}

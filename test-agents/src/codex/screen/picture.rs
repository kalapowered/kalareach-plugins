// SPDX-License-Identifier: Apache-2.0

//! What stands on the terminal, in the words of the real screen as far as something looks for them.

use crossterm::cursor::MoveTo;
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use crossterm::style::Print;
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode, size,
};
use crossterm::{execute, queue};
use serde_json::Value;
use std::io::{Write, stdout};

#[derive(Default)]
pub struct Picture {
    /// The conversation so far.
    lines: Vec<String>,
    /// What the agent is writing.
    writes: String,
    /// What the agent asks.
    pub ask: Vec<String>,
    /// What the person has typed.
    pub typed: String,
    open: bool,
    drawn: String,
}

impl Picture {
    pub fn open(&mut self) {
        // Without a terminal, as when the output is a file, it only writes less.
        let _ = enable_raw_mode();
        let _ = execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste);
        self.open = true;
    }

    pub fn close(&mut self) {
        if std::mem::take(&mut self.open) {
            let _ = execute!(stdout(), DisableBracketedPaste, LeaveAlternateScreen);
            let _ = disable_raw_mode();
        }
    }

    pub fn clear(&mut self, folder: &str) {
        self.lines = vec![">_ OpenAI Codex (v0.180.0)".into(), format!("   {folder}")];
        self.writes.clear();
        self.ask.clear();
    }

    pub fn writes(&mut self, piece: &str) {
        self.writes.push_str(piece);
    }

    pub fn note(&mut self, text: &str) {
        self.lines.extend([String::new(), format!("■ {text}")]);
    }

    /// Something that is over.
    pub fn item(&mut self, item: &Value) {
        let text = match item["type"].as_str() {
            Some("userMessage") => {
                format!("› {}", item["content"][0]["text"].as_str().unwrap_or_default())
            }
            Some("agentMessage") => {
                self.writes.clear();
                format!("• {}", item["text"].as_str().unwrap_or_default())
            }
            Some("commandExecution") => {
                let command = item["commandActions"][0]["command"].as_str().unwrap_or_default();
                let ran = if item["status"] == "declined" { "Didn't run" } else { "Ran" };
                format!("• {ran} {command}")
            }
            Some("fileChange") => {
                format!("• Edited {}", item["changes"][0]["path"].as_str().unwrap_or_default())
            }
            _ => return,
        };
        self.lines.push(String::new());
        self.lines.extend(text.lines().map(str::to_owned));
    }

    /// Draws all of it again if anything is different.
    pub fn draw(&mut self, working: bool) {
        let (width, height) = size().unwrap_or((80, 24));
        let (width, height) = (usize::from(width.max(20)), usize::from(height.max(6)));
        let mut foot = Vec::new();
        if self.ask.is_empty() {
            foot.push(if working {
                "• Working (esc to interrupt)".into()
            } else {
                String::new()
            });
            foot.push("─".repeat(width));
            let typed = &self.typed;
            foot.push(if typed.is_empty() {
                "› Ask Codex to do anything".to_owned()
            } else {
                format!("› {typed}")
            });
        } else {
            foot.push(String::new());
            foot.extend(self.ask.iter().map(|line| format!("  {line}")));
        }
        let writes = (!self.writes.is_empty()).then(|| format!("• {}", self.writes));
        let blank = writes.as_ref().map(|_| String::new());
        let body: Vec<String> = self.lines.iter().cloned().chain(blank).chain(writes).collect();
        // Only what fits is looked at: an answer can be long.
        let fold = |line: &String| -> Vec<String> {
            let letters: Vec<char> = line.chars().take(width * height).collect();
            if letters.is_empty() {
                return vec![String::new()];
            }
            letters.chunks(width).map(|part| part.iter().collect()).collect()
        };
        let foot: Vec<String> = foot.iter().flat_map(fold).collect();
        let last = body.len().saturating_sub(height);
        let body: Vec<String> = body[last..].iter().flat_map(fold).collect();
        let room = height.saturating_sub(foot.len());
        let shown = &body[body.len().saturating_sub(room)..];
        let picture = [shown, &foot].concat().join("\r\n");
        if !self.open || picture == self.drawn {
            return;
        }
        let mut out = stdout().lock();
        let _ = queue!(out, Clear(ClearType::All), MoveTo(0, 0), Print(&picture));
        let _ = out.flush();
        self.drawn = picture;
    }
}

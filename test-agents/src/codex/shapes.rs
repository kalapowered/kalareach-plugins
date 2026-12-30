// SPDX-License-Identifier: Apache-2.0

use crate::recorded::Recorded;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Where the recordings were made.
const HOME: &str = "/home/riley";

/// The messages of the real Codex, with the folders of this computer in them.
pub struct Shapes {
    recorded: Recorded,
    home: String,
    pub codex_home: PathBuf,
}

impl Shapes {
    pub fn new() -> Shapes {
        let home = std::env::home_dir().unwrap_or_default();
        let codex_home =
            std::env::var_os("CODEX_HOME").map_or_else(|| home.join(".codex"), PathBuf::from);
        let recorded = Recorded::read(&[
            include_str!("../../recordings/codex/open.jsonl"),
            include_str!("../../recordings/codex/talk.jsonl"),
            include_str!("../../recordings/codex/run.jsonl"),
            include_str!("../../recordings/codex/command-allowed.jsonl"),
            include_str!("../../recordings/codex/edit.jsonl"),
            include_str!("../../recordings/codex/question.jsonl"),
            include_str!("../../recordings/codex/plan.jsonl"),
            include_str!("../../recordings/codex/queue.jsonl"),
            include_str!("../../recordings/codex/main.jsonl"),
            include_str!("../../recordings/codex/compact.jsonl"),
            include_str!("../../recordings/codex/again.jsonl"),
            include_str!("../../recordings/codex/review.jsonl"),
            include_str!("../../recordings/codex/failed.jsonl"),
            include_str!("../../recordings/codex/screen-open.jsonl"),
            include_str!("../../recordings/codex/screen-talk.jsonl"),
            include_str!("../../recordings/codex/screen-resumed.jsonl"),
            include_str!("../../recordings/codex/screen-quit.jsonl"),
        ]);
        Shapes { recorded, home: home.to_string_lossy().into_owned(), codex_home }
    }

    /// What a message of the server's carries.
    pub fn says(&self, name: &str) -> Value {
        self.recorded.says(name)
    }

    pub fn item(&self, name: &str, kind: &str) -> Value {
        self.recorded.item(name, kind)
    }

    /// What it answered, as if it had been asked in this folder.
    pub fn answer(&self, name: &str, folder: &Path) -> Option<Result<Value, Value>> {
        // In the text as a whole, because folders are names of fields too.
        let here = |value: Value| {
            let quoted = |text: &str| {
                let text = Value::from(text).to_string();
                text[1..text.len() - 1].to_owned()
            };
            let text = value
                .to_string()
                .replace(&format!("{HOME}/work"), &quoted(&folder.to_string_lossy()))
                .replace(&format!("{HOME}/.codex"), &quoted(&self.codex_home.to_string_lossy()))
                .replace(HOME, &quoted(&self.home));
            serde_json::from_str(&text).expect("a folder is only text in it")
        };
        Some(match self.recorded.answer(name)? {
            Ok(value) => Ok(here(value)),
            Err(value) => Err(here(value)),
        })
    }

    /// The result of a request that the real one never refused.
    pub fn result(&self, name: &str) -> Value {
        match self.recorded.answer(name) {
            Some(Ok(value)) => value,
            _ => panic!("never recorded: the answer to {name}"),
        }
    }
}

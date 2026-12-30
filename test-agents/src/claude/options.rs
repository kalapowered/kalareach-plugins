// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Options {
    pub version: bool,
    pub print: bool,
    pub json: bool,
    pub resume: Option<String>,
    /// The last conversation of this folder.
    pub last: bool,
    pub model: Option<String>,
    pub mode: Option<String>,
    /// Nothing of anybody's own: no settings, no hooks, no plugins.
    pub safe: bool,
    /// Which files with settings count.
    sources: Option<String>,
    settings: Option<String>,
    pub words: Vec<String>,
}

impl Options {
    pub fn read(args: &[String]) -> Options {
        let mut options = Options::default();
        let mut args = args.iter().peekable();
        while let Some(arg) = args.next() {
            let (name, mut value) = match arg.split_once('=') {
                Some((name, value)) if arg.starts_with("--") => (name, Some(value.to_owned())),
                _ => (arg.as_str(), None),
            };
            let mut next = || value.take().or_else(|| args.next().cloned());
            match name {
                "--version" | "-v" => options.version = true,
                "--print" | "-p" => options.print = true,
                "--continue" | "-c" => options.last = true,
                "--resume" | "-r" => options.resume = next(),
                "--model" => options.model = next(),
                "--permission-mode" => options.mode = next(),
                "--input-format" => options.json = next().is_some_and(|format| format != "text"),
                "--setting-sources" => options.sources = next(),
                "--settings" => options.settings = next(),
                "--safe-mode" => options.safe = true,
                "--output-format" | "--mcp-config" => drop(next()),
                _ if name.starts_with('-') => {}
                _ => options.words.push(arg.clone()),
            }
        }
        options
    }

    /// The settings that count, each with its source.
    pub fn settings(&self, config: &Path, folder: &Path) -> Vec<Value> {
        if self.safe {
            return Vec::new();
        }
        let files: [(&str, PathBuf); 3] = [
            ("user", config.join("settings.json")),
            ("project", folder.join(".claude/settings.json")),
            ("local", folder.join(".claude/settings.local.json")),
        ];
        let sources = self.sources.as_deref().unwrap_or("user,project,local");
        let mut settings: Vec<Value> = files
            .iter()
            .filter(|(name, _)| sources.split(',').any(|source| source == *name))
            .filter_map(|(_, file)| serde_json::from_slice(&std::fs::read(file).ok()?).ok())
            .collect();
        if let Some(given) = &self.settings {
            let text = std::fs::read_to_string(given).unwrap_or_else(|_| given.clone());
            settings.extend(serde_json::from_str::<Value>(&text));
        }
        settings
    }
}

// SPDX-License-Identifier: Apache-2.0

//! `claude -p`: an answer on the standard output, without a page.

use super::options::Options;
use super::shapes::Shapes;
use crate::script::{self, Step};
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

pub fn run(options: &Options) -> ExitCode {
    if options.json {
        answer();
        return ExitCode::SUCCESS;
    }
    let words = options.words.join(" ");
    // An answer takes a moment, and whoever looks sees a command that runs.
    std::thread::sleep(Duration::from_secs(1));
    for step in script::steps(&words, "") {
        match step {
            Step::Say(text) => println!("{text}"),
            Step::Wait(time) => std::thread::sleep(time),
            _ => {}
        }
    }
    ExitCode::SUCCESS
}

/// Says which models and commands there are to whoever asks, a line of JSON each way.
fn answer() {
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let asked: Value = serde_json::from_str(&line).unwrap_or_default();
        if asked["request"]["subtype"] != "initialize" {
            continue;
        }
        let mut answer = Shapes::new().lists();
        answer["response"]["request_id"] = asked["request_id"].clone();
        let commands = &mut answer["response"]["response"]["commands"];
        let own = own(Path::new(".claude"));
        commands.as_array_mut().expect("a list of commands").splice(0..0, own);
        println!("{answer}");
    }
}

/// The commands and skills of this folder.
fn own(folder: &Path) -> Vec<Value> {
    let files = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let commands = files(&folder.join("commands")).map(|file| file.path());
    let skills = files(&folder.join("skills")).map(|file| file.path().join("SKILL.md"));
    let mut own = Vec::new();
    for file in commands.chain(skills) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let skill = file.ends_with("SKILL.md");
        let named = if skill { file.parent().unwrap_or(folder) } else { &file };
        let about = |field: &str| {
            let line = text.lines().find_map(|line| line.strip_prefix(field));
            line.unwrap_or_default().trim().to_owned()
        };
        own.push(json!({
            "name": named.file_stem().unwrap_or_default().to_string_lossy(),
            "description": format!("{} (project)", about("description:")),
            "argumentHint": about("argument-hint:"),
            "source": "project",
            "descriptionEnding": " (project)",
        }));
    }
    own
}

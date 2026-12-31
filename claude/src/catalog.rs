// SPDX-License-Identifier: Apache-2.0

//! Which models and commands this Claude Code has: what it answers a program that drives it, with
//! no call to a model. The person's own commands and skills are in it.

use kr_plugin::api::Run;
use kr_plugin::io::{AsyncBufReadExt, BufReader};
use kr_plugin::{fs, path, process};
use serde_json::{Value, json};

/// How long it may take to answer, in milliseconds.
const ANSWERS: u32 = 20_000;
/// A project can bring thousands of commands. Nobody looks through more buttons than this, and `kr`
/// shows no more of them.
const MOST: usize = 300;
/// The same for the characters of what a command takes.
const LONGEST: usize = 200;

#[derive(Clone, Default, Debug)]
pub struct Model {
    /// What the picker is called in `initialize`: "haiku".
    pub id: String,
    /// What the picker shows: "Haiku 5.5".
    pub name: String,
    /// What the hooks call it: "claude-haiku-5-5".
    pub full: String,
    pub about: String,
    pub efforts: Vec<String>,
}

#[derive(Clone, Default, Debug)]
pub struct Own {
    pub name: String,
    /// What it takes after its name, if anything.
    pub takes: String,
    /// A skill or a plugin's, not a command that the person wrote.
    pub skill: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Catalog {
    pub models: Vec<Model>,
    /// The commands and skills that aren't part of Claude Code itself.
    pub commands: Vec<Own>,
    /// It has an Ultracode that can be turned on and off: not a version from before 2.1.284, nor
    /// where workflows are switched off.
    pub ultracode: bool,
}

/// What it is started with, word for word as the manifest allows it.
const ARGS: [&str; 10] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--strict-mcp-config",
    "--no-session-persistence",
    // Only a list is wanted: nothing of the person's runs for it.
    "--settings",
    r#"{"disableAllHooks":true}"#,
];

/// `config` is Claude Code's own folder, where the person's commands for every project are.
pub async fn fetch(folder: &str, config: &str) -> Option<Catalog> {
    let run = Run {
        args: ARGS.map(str::to_owned).to_vec(),
        folder: folder.to_owned(),
        unset: ["CLAUDE_CODE*", "CLAUDECODE"].map(str::to_owned).to_vec(),
        within: ANSWERS,
    };
    let request = json!({
        "type": "control_request",
        "request_id": "1",
        "request": { "subtype": "initialize" },
    });
    let output = process::start(run, format!("{request}\n").as_bytes()).await.ok()?;
    let mut lines = BufReader::new(output).lines();
    let mut catalog = loop {
        let record: Value =
            serde_json::from_str(&lines.next_line().await.ok()??).unwrap_or_default();
        if record["type"] == "control_response" {
            break read(&record["response"]["response"]);
        }
    };
    let places = commands_in(folder, config).await;
    for own in &mut catalog.commands {
        own.skill = !written(&own.name, &places).await;
    }
    Some(catalog)
}

/// The folders of commands that somebody wrote: the person's, and those of the project.
async fn commands_in(folder: &str, config: &str) -> Vec<String> {
    let paths = path::here();
    let mut places = vec![paths.join(config, "commands")];
    let mut above = Some(folder);
    while let Some(folder) = above {
        places.push(paths.join(&paths.join(folder, ".claude"), "commands"));
        above = paths.parent(folder);
    }
    let mut there = Vec::new();
    for place in places {
        if fs::exists(&place).await {
            there.push(place);
        }
    }
    there
}

/// Whether this is a command that somebody wrote: it is a file in a `commands` folder. Claude
/// Code's list doesn't say which of them are skills.
async fn written(name: &str, places: &[String]) -> bool {
    let paths = path::here();
    for place in places {
        let folder = name.split(':').fold(place.clone(), |folder, part| paths.join(&folder, part));
        if fs::exists(&format!("{folder}.md")).await {
            return true;
        }
    }
    false
}

/// Takes the lists out of the answer. The rest of it is about the account, and stays there.
fn read(reply: &Value) -> Catalog {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let models = list(&reply["models"])
        .iter()
        // The ones under "More models" aren't rows of the picker, and "default" is one of them.
        .filter(|model| model["overflow"] != true && model["value"] != "default")
        .map(|model| Model {
            id: text(&model["value"]),
            name: text(&model["displayName"]),
            full: text(&model["resolvedModel"]),
            about: text(&model["description"]),
            efforts: list(&model["supportedEffortLevels"]).iter().map(text).collect(),
        })
        .collect();
    let commands = list(&reply["commands"]);
    let ultracode = commands.iter().any(|command| {
        let takes = command["argumentHint"].as_str().unwrap_or_default();
        command["name"] == "effort" && takes.contains("ultracode [on|off]")
    });
    let is_own = |command: &&Value| {
        let source = command["source"].as_str();
        let plugin = source.is_none() && command.get("builtin").is_none();
        let named = command["name"].as_str().is_some_and(|name| !name.is_empty());
        named && (plugin || matches!(source, Some("user" | "project")))
    };
    let mut own: Vec<&Value> = commands.iter().filter(is_own).collect();
    if own.len() > MOST {
        // The person's own stay.
        own.sort_by_key(|command| command["source"] == "project");
        own.truncate(MOST);
    }
    let cut = |takes: &str| takes.chars().take(LONGEST).collect();
    let commands = own
        .into_iter()
        .map(|command| Own {
            name: text(&command["name"]),
            takes: cut(command["argumentHint"].as_str().unwrap_or_default()),
            skill: false,
        })
        .collect();
    Catalog { models, commands, ultracode }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::api::manifest::Manifest;

    /// Thousands of them once took the buttons away again and again.
    #[test]
    fn a_project_with_thousands_of_commands_brings_300_and_the_persons_stay() {
        let command = |number: usize| {
            let source = if number == 2999 { "user" } else { "project" };
            json!({ "name": format!("own-{number}"), "argumentHint": "é".repeat(3000), "source": source })
        };
        let commands: Vec<Value> = (0..3000).map(command).collect();
        let catalog = read(&json!({ "commands": commands }));
        assert_eq!(catalog.commands.len(), 300);
        assert_eq!((&*catalog.commands[0].name, &*catalog.commands[1].name), ("own-2999", "own-0"));
        assert!(catalog.commands.iter().all(|own| own.takes.chars().count() == 200));
        // A few stay in the order that Claude Code has them in.
        let few = read(&json!({ "commands": [command(1), command(2999), command(2)] }));
        let names: Vec<&str> = few.commands.iter().map(|own| &*own.name).collect();
        assert_eq!(names, ["own-1", "own-2999", "own-2"]);
    }

    #[test]
    fn the_manifest_allows_this_line_and_the_version_only() {
        let manifest: Manifest = toml::from_str(crate::MANIFEST).unwrap();
        let version = vec!["--version".to_owned()];
        assert_eq!(manifest.allow.run, [ARGS.map(str::to_owned).to_vec(), version]);
    }
}

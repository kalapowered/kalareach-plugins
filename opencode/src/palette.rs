// SPDX-License-Identifier: Apache-2.0

//! The buttons while OpenCode is in front.

use kr_plugin::api::talk::{Choice, Does, PaletteCommand};
use kr_plugin::buttons::{button, fill, new_conversation, numbered, pick, summarise};
use kr_plugin::text::line;
use serde_json::Value;

/// More than this is no list to pick from on a phone.
const MODELS: usize = 100;
/// So many of the person's and the project's own commands are buttons, and so many of their skills.
/// The message box takes "/name" for all of them.
const OWN: usize = 200;
/// The most of what one of them says about itself.
const ABOUT: usize = 200;
/// The commands of OpenCode itself that are buttons, with a name in words.
const COMES_WITH_IT: [&str; 4] = ["review", "init", "goal", "automation"];

/// What there is to pick from, as the server listed it.
#[derive(Default)]
pub struct Catalog {
    pub models: Vec<Value>,
    pub agents: Vec<Value>,
    pub commands: Vec<Value>,
    pub skills: Vec<Value>,
    pub sessions: Vec<Value>,
}

/// What the palette shows depends on.
pub struct Now<'a> {
    /// The conversation on the screen, once there is one.
    pub session: Option<&'a str>,
    /// Nothing was said in it yet.
    pub empty: bool,
    pub agent: &'a str,
    /// Provider and model.
    pub model: Option<&'a (String, String)>,
    pub working: bool,
    /// The one in the terminal can be asked to end it.
    pub quits: bool,
    /// Milliseconds since 1970.
    pub time: u64,
}

fn choice(id: &str, name: &str, detail: &str) -> Choice {
    Choice { id: id.into(), name: name.into(), detail: detail.into() }
}

/// With what holds now in its name, as `called` it. Before the first message nothing says what
/// OpenCode will use, unless a phone has picked it.
fn chosen(mut command: PaletteCommand, called: &str, value: Option<String>) -> PaletteCommand {
    if let Does::Pick { choices, now } = &mut command.does {
        if let Some(held) = choices.iter().find(|choice| Some(&choice.id) == value.as_ref()) {
            command.name = format!("{called}: {}", held.name);
        }
        *now = value;
    }
    command
}

/// The people's models, with the provider of the one in use first.
fn models(catalog: &Catalog, model: Option<&(String, String)>) -> Vec<Choice> {
    let mut models: Vec<&Value> =
        catalog.models.iter().filter(|listed| listed["enabled"] != false).collect();
    let provider = model.map(|(provider, _)| provider.as_str());
    models.sort_by_key(|listed| listed["providerID"].as_str() != provider);
    let choices = models.into_iter().filter_map(|listed| {
        let (provider, id) = (listed["providerID"].as_str()?, listed["id"].as_str()?);
        let name = listed["name"].as_str().unwrap_or(id);
        Some(choice(&format!("{provider}/{id}"), name, provider))
    });
    choices.take(MODELS).collect()
}

/// Build, plan and the person's own agents.
fn agents(catalog: &Catalog) -> Vec<Choice> {
    let mine = catalog.agents.iter().filter(|a| a["hidden"] != true && a["mode"] != "subagent");
    mine.filter_map(|listed| {
        let id = listed["id"].as_str()?;
        let mut name = id.to_owned();
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        Some(choice(id, &name, ""))
    })
    .collect()
}

/// An earlier conversation as a choice: its title and how long ago.
fn conversation(listed: &Value, time: u64) -> Option<Choice> {
    let id = listed["id"].as_str()?;
    let title: String = listed["title"].as_str()?.chars().take(80).collect();
    let ago = time.saturating_sub(listed["time"]["updated"].as_u64()?) / 1000;
    let ago = match ago {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86400 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86400),
    };
    Some(choice(id, &title, &ago))
}

/// While the server is not up yet.
pub fn starting() -> Vec<PaletteCommand> {
    // A button of its own: a tap that arrives just after the start must stop nothing that runs.
    numbered(vec![button("cancel", "Stop", "Ctrl+C", "stop")])
}

/// For an OpenCode that we can't follow. A dialog of its own can open there at any moment, and Enter
/// takes what stands ready in it, which for a permission is to allow it. Nothing says in time that
/// one did, so these are only the keys that dismiss or leave.
pub fn unfollowed() -> Vec<PaletteCommand> {
    numbered(vec![
        button("escape", "Escape", "Esc", ""),
        button("stop", "Stop", "Esc", "stop"),
        button("quit", "Quit", "", "exit"),
    ])
}

pub fn commands(catalog: &Catalog, now: &Now) -> Vec<PaletteCommand> {
    let mut all = fitting(catalog, now);
    if now.quits {
        all.push(button("quit", "Quit", "/quit", "exit"));
    }
    // `kr` leaves out what is too much, from the end. A project can bring thousands.
    if !now.working {
        all.extend(own(catalog));
    }
    numbered(all)
}

/// What there is to do now, but for leaving and for what the person or the project has added.
fn fitting(catalog: &Catalog, now: &Now) -> Vec<PaletteCommand> {
    let mut all = Vec::new();
    if now.working {
        all.push(button("stop", "Stop", "Esc", "stop"));
    } else {
        let listed = catalog.sessions.iter().filter_map(|listed| conversation(listed, now.time));
        let (this, earlier): (Vec<Choice>, Vec<Choice>) =
            listed.partition(|listed| Some(listed.id.as_str()) == now.session);
        if now.session.is_some() {
            all.push(match (now.empty, this.is_empty()) {
                (true, _) => button("new", "New conversation", "/new", "new"),
                (_, false) => new_conversation("/new", "Resume brings this one back."),
                (_, true) => new_conversation("/new", "Resume doesn't list this one."),
            });
        }
        if !earlier.is_empty() {
            all.push(pick("resume", "Resume", "/sessions", "resume", earlier));
        }
    }
    let choices = models(catalog, now.model);
    if !choices.is_empty() {
        let using = now.model.map(|(provider, id)| format!("{provider}/{id}"));
        all.push(chosen(pick("model", "Model", "/models", "model", choices), "Model", using));
    }
    let choices = agents(catalog);
    if choices.len() > 1 {
        let using = Some(now.agent.to_owned()).filter(|agent| !agent.is_empty());
        let command = pick("agent", "Plan or build", "/agents", "plan", choices);
        all.push(chosen(command, "Mode", using));
    }
    if now.working {
        return all;
    }
    if now.session.is_some() {
        all.push(match now.empty {
            true => button("compact", "Summarise", "/compact", "compact"),
            false => summarise("OpenCode"),
        });
    }
    for command in &catalog.commands {
        let Some(name) = command["name"].as_str() else { continue };
        let id = format!("command/{name}");
        let hint = format!("/{name}");
        all.push(match name {
            "review" => button(&id, "Review changes", &hint, "review"),
            "init" => button(&id, "Set up AGENTS.md", &hint, "file"),
            "goal" => fill(&id, "Set a goal", &hint, "run", "The goal, or pause, resume or clear"),
            "automation" => {
                fill(&id, "Set an automation", &hint, "run", "What to do and when, or list")
            }
            _ => continue,
        });
    }
    all
}

/// The person's and the project's commands and skills.
fn own(catalog: &Catalog) -> Vec<PaletteCommand> {
    let commands = catalog.commands.iter().filter_map(|command| {
        let name = command["name"].as_str().filter(|name| !COMES_WITH_IT.contains(name))?;
        let about = line(command["description"].as_str().unwrap_or(name), ABOUT);
        Some(fill(&format!("command/{name}"), name, &format!("/{name}"), "run", &about))
    });
    let mut all: Vec<PaletteCommand> = commands.take(OWN).collect();
    let skills = catalog.skills.iter().filter_map(|skill| {
        // OpenCode's own are for the model to reach for, not for a person.
        let built_in = skill["path"].as_str().is_some_and(|path| {
            // Since OpenCode 2.7 they have an address of their own.
            ["/builtin/", "skill://"].iter().any(|start| path.starts_with(start))
        });
        let (id, name) = (skill["id"].as_str().filter(|_| !built_in)?, skill["name"].as_str()?);
        let about = line(skill["description"].as_str().unwrap_or_default(), 80);
        Some(fill(&format!("skill/{id}"), name, &about, "run", "What should it do?"))
    });
    all.extend(skills.take(OWN));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offers_what_fits_the_moment() {
        let catalog = Catalog {
            models: vec![json!({ "providerID": "a", "id": "m", "name": "M", "enabled": true })],
            agents: vec![
                json!({ "id": "build", "mode": "primary" }),
                json!({ "id": "plan", "mode": "primary" }),
                json!({ "id": "title", "mode": "primary", "hidden": true }),
            ],
            commands: ["review", "goal", "ship"].map(|name| json!({ "name": name })).into(),
            skills: ["/builtin/x.md", "skill://opencode/SKILL.md"]
                .map(|path| json!({ "id": "opencode", "name": "OpenCode", "path": path }))
                .into(),
            sessions: vec![json!({ "id": "ses_2", "title": "Old", "time": { "updated": 0 } })],
        };
        let model = ("a".to_owned(), "m".to_owned());
        let mut now = Now {
            session: Some("ses_1"),
            empty: false,
            agent: "plan",
            model: Some(&model),
            working: false,
            quits: true,
            time: 1,
        };
        let ids = |now: &Now| -> Vec<String> {
            commands(&catalog, now).into_iter().map(|command| command.id).collect()
        };
        assert_eq!(
            ids(&now),
            [
                "new",
                "resume",
                "model",
                "agent",
                "compact",
                "command/review",
                "command/goal",
                "quit",
                "command/ship"
            ]
        );
        // What OpenCode comes with has a name in words; a person's own command has theirs.
        let all = commands(&catalog, &now);
        let called: Vec<&str> = all.iter().map(|command| command.name.as_str()).collect();
        for name in ["Review changes", "Set a goal", "ship", "Model: M", "Mode: Plan"] {
            assert!(called.contains(&name), "{name}");
        }
        now.working = true;
        assert_eq!(ids(&now), ["stop", "model", "agent", "quit"]);
        // Before the first message.
        (now.working, now.session, now.agent, now.model) = (false, None, "", None);
        assert_eq!(ids(&now)[..4], ["resume", "model", "agent", "command/review"]);
        let all = commands(&catalog, &now);
        assert_eq!((all[1].name.as_str(), all[2].name.as_str()), ("Model", "Plan or build"));
    }
}

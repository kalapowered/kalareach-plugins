// SPDX-License-Identifier: Apache-2.0

//! The buttons while Codex is in front.

use crate::sandbox::{self, Missing};
use crate::shared::{Refused, Shared};
use kr_plugin::api::talk::{Choice, Does, PaletteCommand};
use kr_plugin::buttons::{button, fill, new_conversation, numbered, summarise};
use serde_json::{Value, json};

/// What there is to pick from, as the server listed it.
#[derive(Default)]
pub struct Catalog {
    pub models: Vec<Value>,
    pub skills: Vec<Value>,
    pub threads: Vec<Value>,
}

/// For a Codex that isn't followed. Enter isn't there: it could allow something on its screen.
pub fn unfollowed() -> Vec<PaletteCommand> {
    numbered(vec![
        button("escape", "Escape", "Esc", ""),
        button("stop", "Stop", "Esc", ""),
        button("quit", "Quit", "", "exit"),
    ])
}

/// Reads it for the conversations of this folder.
pub async fn catalog(shared: &Shared, folder: &str) -> Catalog {
    let data = |result: Result<Value, Refused>| match result {
        Ok(mut result) => result["data"].as_array_mut().map(std::mem::take),
        Err(_) => None,
    };
    let models = data(shared.read("model/list", json!({})).await).unwrap_or_default();
    let skills = data(shared.read("skills/list", json!({ "cwds": [folder] })).await);
    let skills = skills
        .into_iter()
        .flatten()
        .filter_map(|mut entry| entry["skills"].as_array_mut().map(std::mem::take))
        .flatten()
        .filter(|skill| skill["enabled"] != false)
        .filter(|skill| skill["scope"] == "user" || skill["scope"] == "repo")
        // A signed-in account brings plugins of Codex's own with dozens of skills, which would bury
        // the person's own buttons.
        .filter(|skill| skill["pluginId"].is_null())
        .collect();
    // As the screen's own list: not those of another account. The one that was left last has to be
    // among them, however long ago it began.
    let params = json!({ "cwd": folder, "limit": 20, "sortKey": "updated_at",
        "currentAccountOnly": true });
    let threads = data(shared.read("thread/list", params).await).unwrap_or_default();
    Catalog { models, skills, threads }
}

/// The choices of Codex's own menu, by its names: id, name, approval policy, profile, and who
/// says yes and no.
const PERMISSIONS: [(&str, &str, &str, &str, &str); 4] = [
    ("read-only", "Read Only", "on-request", ":read-only", "user"),
    ("default", "Ask for approval", "on-request", ":workspace", "user"),
    ("auto-review", "Approve for me", "on-request", ":workspace", "auto_review"),
    ("full", "Full Access", "never", ":danger-full-access", "user"),
];

/// What the buttons go by, apart from the conversation.
#[derive(Clone, Copy, Default)]
pub struct Of {
    pub working: bool,
    /// Nothing was said in the conversation yet.
    pub empty: bool,
    /// Commands of a turn that is over still run.
    pub left_running: bool,
    /// Set while Codex's sandbox on Windows isn't set up.
    pub sandbox: Option<Missing>,
    /// `kr codex` can be told to end it.
    pub quits: bool,
}

pub fn commands(
    catalog: &Catalog,
    settings: &Value,
    thread: &str,
    now: u64,
    of: Of,
) -> Vec<PaletteCommand> {
    let Of { working, empty, left_running, sandbox, quits } = of;
    let mut commands = Vec::new();
    if working {
        commands.push(button("stop", "Stop", "Esc", "stop"));
    } else {
        if left_running {
            let stop = button("stop-background", "Stop background commands", "/stop", "stop");
            commands.push(stop);
        }
        if let Some(missing) = sandbox {
            // The choice says what it grants, before it is taken.
            let set_up = Choice {
                id: sandbox::SET_UP.into(),
                name: "Set up".into(),
                detail: sandbox::explanation(missing),
            };
            let button = button("sandbox", "Set up sandbox", "", "");
            commands.push(picker(button, vec![set_up], None));
        }
        let threads = catalog.threads.iter().filter_map(|listed| conversation(listed, now));
        let (this, threads): (Vec<Choice>, Vec<Choice>) =
            threads.partition(|listed| listed.id == thread);
        commands.push(match empty {
            true => button("new", "New conversation", "/new", "new"),
            false => new_conversation("/new", &left(!this.is_empty(), left_running)),
        });
        if !threads.is_empty() {
            let resume = button("resume", "Resume", "/resume", "resume");
            commands.push(picker(resume, threads, None));
        }
    }
    let model = settings["model"].as_str();
    let models: Vec<Choice> = catalog
        .models
        .iter()
        .filter(|listed| listed["hidden"] != true)
        .filter_map(|listed| {
            let id = listed["model"].as_str()?;
            let name = listed["displayName"].as_str().unwrap_or(id);
            let detail = listed["description"].as_str().unwrap_or_default();
            Some(choice(id, name, detail))
        })
        .collect();
    if !models.is_empty() {
        commands.push(setting(button("model", "Model", "/model", "model"), models, model));
    }
    let efforts: Vec<Choice> = catalog
        .models
        .iter()
        .find(|listed| listed["model"].as_str() == model)
        .and_then(|listed| listed["supportedReasoningEfforts"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|effort| {
            let id = effort["reasoningEffort"].as_str()?;
            let detail = effort["description"].as_str().unwrap_or_default();
            Some(choice(id, &capital(id), detail))
        })
        .collect();
    if !efforts.is_empty() {
        let effort = settings["effort"].as_str().or_else(|| settings["reasoningEffort"].as_str());
        let button = button("effort", "Effort", "/model", "effort");
        commands.push(setting(button, efforts, effort));
    }
    let permissions = PERMISSIONS.iter().map(|(id, name, ..)| choice(id, name, "")).collect();
    let allowed = button("permissions", "Permissions", "/permissions", "permissions");
    commands.push(setting(allowed, permissions, permission(settings)));
    let modes = vec![choice("default", "Off", ""), choice("plan", "On", "")];
    let mode = settings["collaborationMode"]["mode"].as_str().unwrap_or("default");
    commands.push(setting(button("plan", "Plan mode", "/plan", "plan"), modes, Some(mode)));
    if !working {
        commands.push(match empty {
            true => button("compact", "Summarise", "/compact", "compact"),
            false => summarise("Codex"),
        });
        commands.push(button("review", "Review changes", "/review", "review"));
        commands.push(button("init", "Set up AGENTS.md", "/init", "file"));
    }
    // Also while Codex works, as `/quit` is at the desk.
    if quits {
        commands.push(button("quit", "Quit", "/quit", "exit"));
    }
    // Behind all of Codex' own: a project can have thousands, and `kr` shows only so many buttons.
    for skill in catalog.skills.iter().filter(|_| !working) {
        if let Some(name) = skill["name"].as_str() {
            let id = format!("skill/{name}");
            let hint = format!("${name}");
            commands.push(fill(&id, name, &hint, "run", "What should it do?"));
        }
    }
    numbered(commands)
}

/// What becomes of a conversation that is left for a new one.
fn left(listed: bool, running: bool) -> String {
    let back = match listed {
        true => "Resume brings this one back.",
        false => "Resume doesn't list this one.",
    };
    match running {
        true => format!("{back} Its background commands go on."),
        false => back.to_owned(),
    }
}

/// A button that shows choices, with the one that holds now.
fn picker(button: PaletteCommand, choices: Vec<Choice>, now: Option<&str>) -> PaletteCommand {
    PaletteCommand { does: Does::Pick { choices, now: now.map(str::to_owned) }, ..button }
}

/// The same with what holds now in its name. A pick leaves no other trace in the conversation, and
/// whoever has Full Access on should see it.
fn setting(button: PaletteCommand, choices: Vec<Choice>, now: Option<&str>) -> PaletteCommand {
    let held = choices.iter().find(|choice| Some(choice.id.as_str()) == now);
    let name = held.map_or(button.name.clone(), |held| format!("{}: {}", button.name, held.name));
    picker(PaletteCommand { name, ..button }, choices, now)
}

fn choice(id: &str, name: &str, detail: &str) -> Choice {
    Choice { id: id.into(), name: name.into(), detail: detail.into() }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// An earlier conversation as a choice: its name or first words, and how long ago.
fn conversation(listed: &Value, now: u64) -> Option<Choice> {
    let id = listed["id"].as_str()?;
    let name = listed["name"].as_str().or_else(|| listed["preview"].as_str())?;
    let name: String = name.lines().next()?.chars().take(80).collect();
    let ago = (now / 1000).saturating_sub(listed["updatedAt"].as_u64()?);
    let ago = match ago {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86400 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86400),
    };
    Some(choice(id, &name, &ago))
}

/// Which preset the settings are, if one of them.
fn permission(settings: &Value) -> Option<&'static str> {
    let policy = settings["approvalPolicy"].as_str()?;
    let sandbox = settings["sandboxPolicy"]["type"]
        .as_str()
        .or_else(|| settings["sandbox"]["type"].as_str())?;
    let profile = match sandbox {
        "readOnly" => ":read-only",
        "workspaceWrite" => ":workspace",
        "dangerFullAccess" => ":danger-full-access",
        _ => return None,
    };
    // As Codex's menu has it, who reviews tells two choices apart only in the workspace.
    let reviewer = match settings["approvalsReviewer"].as_str() {
        Some(by) if by != "user" && profile == ":workspace" => "auto_review",
        _ => "user",
    };
    let found = PERMISSIONS
        .iter()
        .find(|(.., asks, can, by)| *asks == policy && *can == profile && *by == reviewer);
    found.map(|(id, ..)| *id)
}

/// The same as words for `codex`. Empty where the settings are something else than Codex's menu has:
/// a conversation that is opened again keeps those that its last turn had.
pub fn permission_words(settings: &Value) -> Vec<String> {
    let now = permission(settings);
    let Some((.., policy, profile, by)) = PERMISSIONS.iter().find(|(id, ..)| Some(*id) == now)
    else {
        return Vec::new();
    };
    let sandbox = match *profile {
        ":read-only" => "read-only",
        ":workspace" => "workspace-write",
        _ => "danger-full-access",
    };
    let by = format!("approvals_reviewer=\"{by}\"");
    ["-a", policy, "-s", sandbox, "-c", &by].map(str::to_owned).to_vec()
}

/// The settings to send for a button that changes one.
pub fn change(command: &str, value: &str, settings: &Value) -> Option<Value> {
    Some(match command {
        "model" => json!({ "model": value }),
        "effort" => json!({ "effort": value }),
        "permissions" => {
            let (.., policy, profile, by) = PERMISSIONS.iter().find(|(id, ..)| *id == value)?;
            json!({ "approvalPolicy": policy, "permissions": profile, "approvalsReviewer": by })
        }
        "plan" => {
            let effort =
                settings["effort"].as_str().or_else(|| settings["reasoningEffort"].as_str());
            let chosen = json!({
                "model": settings["model"].as_str()?,
                "reasoning_effort": effort,
                "developer_instructions": null,
            });
            json!({ "collaborationMode": { "mode": value, "settings": chosen } })
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_what_fits_the_moment() {
        let catalog = Catalog {
            models: vec![
                json!({ "model": "m", "supportedReasoningEfforts": [{ "reasoningEffort": "low" }] }),
            ],
            skills: vec![json!({ "name": "release" })],
            threads: vec![json!({ "id": "t", "preview": "Fix it", "updatedAt": 0 })],
        };
        let settings = json!({ "model": "m", "approvalPolicy": "never", "sandbox": { "type": "dangerFullAccess" } });
        let ids = |working| {
            let of = Of { working, quits: true, ..Of::default() };
            let all = commands(&catalog, &settings, "other", 7_200_000, of);
            all.into_iter().map(|command| command.id).collect::<Vec<_>>()
        };
        let waiting = [
            "new",
            "resume",
            "model",
            "effort",
            "permissions",
            "plan",
            "compact",
            "review",
            "init",
            "quit",
            "skill/release",
        ];
        assert_eq!(ids(false), waiting);
        let names = |settings: &Value| -> Vec<String> {
            let of = Of { empty: true, ..Of::default() };
            let all = commands(&catalog, settings, "other", 0, of).into_iter();
            all.filter(|one| matches!(one.does, Does::Pick { .. })).map(|one| one.name).collect()
        };
        let plan = json!({ "model": "m", "effort": "low", "approvalPolicy": "on-request",
            "sandbox": { "type": "workspaceWrite" }, "collaborationMode": { "mode": "plan" } });
        let named = ["Model: m", "Effort: Low", "Permissions: Ask for approval", "Plan mode: On"];
        assert_eq!(names(&plan)[1..], named);
        let all = commands(&catalog, &plan, "other", 0, Of::default());
        let icon = |id: &str| all.iter().find(|one| one.id == id).map(|one| one.icon.as_str());
        assert_eq!(["effort", "permissions"].map(icon), [Some("effort"), Some("permissions")]);
        // Codex' menu has no name for these permissions.
        let other = json!({ "model": "x", "approvalPolicy": "untrusted" });
        assert_eq!(names(&other)[1..], ["Model", "Permissions", "Plan mode: Off"]);
        assert!(names(&settings).contains(&"Permissions: Full Access".to_owned()));
        let of = Of { left_running: true, ..Of::default() };
        let left = commands(&catalog, &settings, "other", 7_200_000, of);
        assert_eq!(left[0].id, "stop-background");
        let working = ["stop", "model", "effort", "permissions", "plan", "quit"];
        assert_eq!(ids(true), working);
        assert_eq!(permission(&settings), Some("full"));
        let held = |sandbox: &str, by: &str| {
            let sandbox = json!({ "type": sandbox });
            permission(
                &json!({ "approvalPolicy": "on-request", "sandbox": sandbox, "approvalsReviewer": by }),
            )
        };
        assert_eq!(held("workspaceWrite", "user"), Some("default"));
        assert_eq!(held("workspaceWrite", "auto_review"), Some("auto-review"));
        assert_eq!(held("readOnly", "auto_review"), Some("read-only"));
    }
}

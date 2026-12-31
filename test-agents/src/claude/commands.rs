// SPDX-License-Identifier: Apache-2.0

//! What is typed with a slash in front.

use super::app::{App, Mode, State, switch_mode, told};
use super::dialog::{About, Choice, Dialog, Look, Outcome, choices};
use super::page::Line;
use super::turn::{self, Message};
use crate::now;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// What each step of the slider stands for.
const EFFORTS: [(&str, &str); 5] = [
    ("low", "Quick, straightforward implementation"),
    ("medium", "Balanced approach with standard implementation and testing"),
    ("high", "Comprehensive implementation with extensive testing and documentation"),
    ("xhigh", "Deeper reasoning than high"),
    ("max", "Maximum capability with deepest reasoning"),
];

fn name(words: &str) -> &str {
    let words = words.trim_start_matches('/');
    words.split(' ').next().unwrap_or(words)
}

/// These keep it busy, and the others only open something.
pub fn takes_time(words: &str) -> bool {
    matches!(name(words.trim()), "clear" | "new" | "reset" | "resume" | "compact" | "context")
}

pub fn run(app: &Arc<App>, words: &str) {
    let args = words.split_once(' ').map_or("", |(_, args)| args.trim());
    match name(words) {
        "exit" | "quit" => app.quit(),
        "clear" | "new" | "reset" => clear(app),
        "resume" => resume(app, args),
        "compact" => compact(app, words),
        "model" if args.is_empty() => app.with(|state| {
            let dialog = models(state);
            state.dialogs.push_back(dialog);
        }),
        "model" => app.with(|state| set_model(app, state, args, false)),
        "effort" if args.is_empty() => app.with(|state| {
            let dialog = efforts(state);
            state.dialogs.push_back(dialog);
        }),
        "effort" => app.with(|state| set_effort(state, args, false)),
        "context" => app.with(|state| {
            let text = format!(
                "Context usage\n\n{}\n{}\n19.8k/400k tokens (5%)",
                state.named(&state.model),
                state.resolved(&state.model)
            );
            printed_by_system(state, "/context", &text);
        }),
        "usage" | "cost" | "stats" => app.with(|state| state.dialogs.push_back(usage())),
        "plan" => app.with(|state| {
            switch_mode(app, state, Mode::Plan);
            printed(state, "/plan", "Enabled plan mode", "Enabled plan mode");
        }),
        "init" => {
            let text = "do edit CLAUDE.md # Notes for this folder\ndo say The notes are there.";
            own(app, words, text.into());
        }
        other => match app.with(|state| find(&state.session.folder, other)) {
            Some(text) => own(app, words, text.replace("$ARGUMENTS", args)),
            None => app.with(|state| {
                let text = format!("Unknown command: /{other}");
                printed(state, words, &text, &text);
            }),
        },
    }
}

/// The text of a command or a skill that belongs to the folder.
fn find(folder: &Path, name: &str) -> Option<String> {
    let folder = folder.join(".claude");
    let command = folder.join("commands").join(format!("{}.md", name.replace(':', "/")));
    let skill = folder.join("skills").join(name).join("SKILL.md");
    let text = std::fs::read_to_string(command).or_else(|_| std::fs::read_to_string(skill)).ok()?;
    let rest = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---\n"));
    Some(rest.map_or(text.clone(), |(_, rest)| rest.to_owned()))
}

fn own(app: &Arc<App>, words: &str, text: String) {
    app.with(|state| {
        let message = Message { filled: Some(text), ..Message::typed(words.to_owned()) };
        turn::begin(app, state, vec![message]);
    });
}

fn tagged(words: &str) -> String {
    let (name, args) = words.split_once(' ').unwrap_or((words, ""));
    let gap = "\n            ";
    format!(
        "<command-name>{name}</command-name>{gap}<command-message>{}</command-message>{gap}\
         <command-args>{args}</command-args>",
        name.trim_start_matches('/')
    )
}

fn output(text: &str) -> Value {
    json!(format!("<local-command-stdout>{text}</local-command-stdout>"))
}

/// What a command said, on the page and in the transcript.
fn printed(state: &mut State, words: &str, shown: &str, written: &str) {
    state.show(vec![Line::new("❯ ", words), Line::new("  ⎿  ", shown)]);
    state.session.record("caveat", []);
    state.session.record("command", [("message.content", json!(tagged(words)))]);
    state.session.record("printed", [("message.content", output(written))]);
}

fn printed_by_system(state: &mut State, words: &str, text: &str) {
    state.show(vec![Line::new("❯ ", words), Line::new("  ⎿  ", text)]);
    state.session.record("command-system", [("content", json!(tagged(words)))]);
    let name = words.trim_start_matches('/');
    let values = [("content", output(text)), ("commandRun.command", json!(name))];
    state.session.record("printed-system", values);
}

fn clear(app: &Arc<App>) {
    app.ends("clear");
    app.with(|state| {
        state.session.begin();
        state.clear();
    });
    app.starts("clear");
    app.with(|state| {
        state.show(vec![Line::new("❯ ", "/clear"), Line::new("  ⎿  ", "(no content)")]);
        state.session.record("caveat", []);
        state.session.record("command", [("message.content", json!(tagged("/clear")))]);
        state.session.record("printed-system", []);
    });
}

fn resume(app: &Arc<App>, id: &str) {
    // The file of the one that is left has to be whole, because it may be the same.
    let known = app.with(|state| {
        state.session.flush();
        state.session.has(id)
    });
    if !known {
        return app.with(|state| {
            let text = format!("Session {id} was not found.");
            printed(state, &format!("/resume {id}"), &text, &text);
        });
    }
    app.ends("resume");
    app.with(|state| {
        let records = state.session.open(id).unwrap_or_default();
        state.clear();
        state.blocks = told(&records);
    });
    app.starts("resume");
}

fn compact(app: &Arc<App>, words: &str) {
    app.with(|state| {
        state.show(vec![Line::new("❯ ", words)]);
    });
    let summary = "The person ran a test. Everything that was asked is done.";
    let stop = app.with(|state| {
        let text = format!("<summary>\n{summary}\n</summary>");
        state.event("SubagentStop", [("last_assistant_message", json!(text))])
    });
    app.tell("SubagentStop", &stop);
    app.starts("compact");
    app.with(|state| {
        state.session.prompt = now::id();
        let before = state.session.cut();
        let none = json!([]);
        let values = [
            ("logicalParentUuid", before),
            ("compactMetadata.preservedMessages.uuids", none.clone()),
            ("compactMetadata.preservedMessages.allUuids", none),
        ];
        state.session.record("compacted", values);
        let text = format!(
            "This session is being continued from a previous conversation that ran out of \
             context. The summary below covers the earlier portion of the conversation.\n\n{summary}"
        );
        state.session.record("summary", [("message.content", json!(text))]);
        state.blocks.pop();
        let done = "Compacted (ctrl+o to see full summary)";
        printed(state, words, done, &format!("\x1b[2m{done}\x1b[22m"));
    });
}

fn picker(head: Vec<Line>, choices: Vec<Choice>, foot: Vec<Line>, about: About) -> Dialog {
    Dialog {
        head,
        choices,
        foot,
        at: 0,
        look: Look::Wide,
        ticks: None,
        typed: None,
        waits_for: "dialog open",
        about,
    }
}

fn models(state: &State) -> Dialog {
    let models = state.session.shapes.models();
    let row = |model: &Value| {
        let mut name = model["displayName"].as_str().unwrap_or_default().to_owned();
        if model["value"] == state.model {
            name += " ✔";
        }
        let about = model["description"].as_str().unwrap_or_default();
        let room = 23_usize.saturating_sub(name.chars().count());
        Choice { label: format!("{name}{}{about}", " ".repeat(room)), below: None }
    };
    let head = vec![
        Line::new("  ", "Select model"),
        Line::new(
            "  ",
            "Your pick is the default for new sessions. For other models, use --model.",
        ),
        Line::empty(),
    ];
    let mut effort = state.effort.clone();
    effort[..1].make_ascii_uppercase();
    let foot = vec![
        Line::empty(),
        Line::new("  ", &format!("◐ {effort} effort ←/→ to adjust")),
        Line::empty(),
        Line::new(
            "  ",
            "↑/↓ to navigate · s to use this session only · enter to save · esc to cancel",
        ),
    ];
    let at = models.iter().position(|model| model["value"] == state.model).unwrap_or_default();
    Dialog { at, ..picker(head, models.iter().map(row).collect(), foot, About::Model) }
}

fn switch(state: &State, model: &str, only: bool) -> Dialog {
    let named = state.named(model);
    let head = vec![
        Line::new("  ", "Switch model?"),
        Line::new("  ", "Your next response will be slower and use more tokens"),
        Line::empty(),
        Line::new(
            "  ",
            &format!(
                "This conversation is cached for the current model. Switching to {named} means \
                 the full history gets re-read."
            ),
        ),
        Line::empty(),
    ];
    let answers = choices(&[&format!("Yes, switch to {named}"), "No, go back"]);
    let foot = vec![Line::empty(), Line::new("  ", "enter to confirm · esc to cancel")];
    picker(head, answers, foot, About::Switch(model.into(), only))
}

fn efforts(state: &State) -> Dialog {
    let head = vec![Line::new("  ", "Effort"), Line::empty()];
    let foot = vec![
        Line::empty(),
        Line::empty(),
        Line::new(
            "  ",
            "←/→ to adjust · s to use this session only · enter to save · esc to cancel",
        ),
    ];
    let at = EFFORTS.iter().position(|(name, _)| *name == state.effort).unwrap_or(1);
    let steps = choices(&EFFORTS.map(|(name, _)| name));
    Dialog { at, look: Look::Slider, ..picker(head, steps, foot, About::Effort) }
}

fn usage() -> Dialog {
    let head = vec![
        Line::new("  ", "Settings  Status   Config   Usage   Stats"),
        Line::empty(),
        Line::new("  ", "Session"),
        Line::new("  ", "Estimated cost:         $0.0014"),
        Line::new("  ", "Total duration (API):   3s"),
        Line::empty(),
    ];
    let foot = vec![Line::new("  ", "←/→ to switch · esc to close")];
    picker(head, Vec::new(), foot, About::Panel("/usage"))
}

const RESETS: &str = "Jan 2, 2027 at 3pm";
pub const LIMIT: &str = "You've hit your weekly limit · resets Jan 2, 2027 at 3pm (Africa/Cairo) · out of usage credits";

pub fn at_limit() -> Dialog {
    let wait = format!("Wait here, then continue automatically at {RESETS}");
    let rows =
        ["Stop and wait for limit to reset", &wait, "Add funds to continue with usage credits"];
    Dialog {
        head: vec![Line::new("  ", "What do you want to do?"), Line::empty()],
        choices: choices(&rows),
        foot: vec![Line::empty(), Line::new("  ", "enter to confirm · esc to cancel")],
        at: 0,
        look: Look::Wide,
        ticks: None,
        typed: None,
        waits_for: "dialog open",
        about: About::Limit,
    }
}

/// What becomes of a picker's answer. Everything is drawn at once, so that nobody sees a page
/// without a question between two of them.
pub fn decided(app: &Arc<App>, state: &mut State, about: &About, outcome: &Outcome) {
    match (about, outcome) {
        (About::Model, Outcome::Chosen { at, only, .. }) => {
            let model = state.session.shapes.models()[*at]["value"].as_str();
            let model = model.unwrap_or_default().to_owned();
            // There is something to read again.
            if state.session.prompts > 0 && model != state.model {
                let dialog = switch(state, &model, *only);
                state.dialogs.push_front(dialog);
            } else {
                set_model(app, state, &model, *only);
            }
        }
        (About::Switch(model, only), Outcome::Chosen { at: 0, .. }) => {
            set_model(app, state, model, *only);
        }
        (About::Model | About::Switch(..), _) => {
            let name = state.named(&state.model);
            let text = format!("Kept model as {name}");
            printed(state, "/model", &text, &format!("Kept model as `{name}`"));
        }
        (About::Effort, Outcome::Chosen { at, only, .. }) => {
            set_effort(state, EFFORTS[*at].0, *only);
        }
        (About::Effort, Outcome::Cancelled) => {
            printed(state, "/effort", "Cancelled", "Cancelled");
        }
        (About::Limit, Outcome::Chosen { at: 1, .. }) => {
            state.continues = true;
            state.session.record("caveat", []);
            let command = json!(tagged("/rate-limit-options"));
            state.session.record("command", [("message.content", command)]);
            let text = format!("Claude Code will continue automatically at {RESETS}.");
            state.session.record("printed", [("message.content", json!(output(&text)))]);
            state.show(vec![Line::new("❯ ", "/rate-limit-options"), Line::new("  ⎿  ", &text)]);
        }
        // This costs money, so nothing may ever do it.
        (About::Limit, Outcome::Chosen { at: 2, .. }) => std::process::exit(1),
        (About::Limit, _) => {}
        (About::Panel(name), _) => printed_by_system(state, name, "Settings dialog dismissed"),
        // These never come here.
        (About::Turn(_) | About::Trust, _) => {}
    }
}

fn set_model(app: &Arc<App>, state: &mut State, model: &str, only: bool) {
    let from = state.resolved(&state.model);
    let to = state.resolved(model);
    model.clone_into(&mut state.model);
    let name = state.named(model);
    let rest =
        if only { "for this session only" } else { "and saved as your default for new sessions" };
    let written = format!("Set model to `{name}` {rest}");
    printed(state, "/model", &written.replace('`', ""), &written);
    let values =
        [("from_model", json!(from)), ("to_model", json!(to)), ("requested_model", json!(model))];
    let event = state.event("PostModelSwitch/picker", values);
    let app = app.clone();
    std::thread::spawn(move || app.tell("PostModelSwitch", &event));
}

fn set_effort(state: &mut State, effort: &str, only: bool) {
    let Some((_, about)) = EFFORTS.iter().find(|(name, _)| *name == effort) else {
        let text = format!("Unknown effort level: {effort}");
        return printed(state, "/effort", &text, &text);
    };
    effort.clone_into(&mut state.effort);
    let how = if only { " (this session only)" } else { "" };
    let text = format!("Set effort level to {effort}{how}: {about}");
    printed(state, "/effort", &text, &text);
}

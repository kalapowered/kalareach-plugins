// SPDX-License-Identifier: Apache-2.0

//! A conversation, and how it is kept so that a server that starts later knows it.

use super::command::Running;
use super::shapes::Shapes;
use super::turn::Nudge;
use crate::now;
use crate::recorded::with;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    pub forked_from: Option<String>,
    pub name: Option<String>,
    /// Without a file, and in no list. The screen has its titles written this way.
    pub ephemeral: bool,
    pub settings: Value,
    pub created: u64,
    pub updated: u64,
    pub turns: Vec<Turn>,
    pub queue: Vec<Value>,
    /// The first turn that nobody has read.
    pub unread: Option<String>,
    pub revision: String,
    /// The commands that the person allowed for good, by how they begin.
    pub allowed: Vec<String>,
    #[serde(skip)]
    pub active: Option<Active>,
    /// What was started here and isn't over, also when its turn is.
    #[serde(skip)]
    pub commands: Vec<Arc<Running>>,
}

/// The turn that is going on.
#[derive(Clone)]
pub struct Active {
    pub turn: String,
    pub flags: Vec<&'static str>,
    pub nudge: Sender<Nudge>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    pub status: String,
    pub error: Value,
    pub started: u64,
    pub completed: Option<u64>,
    /// Those that are over.
    pub items: Vec<Value>,
}

impl Thread {
    pub fn file(shapes: &Shapes, id: &str) -> PathBuf {
        shapes.codex_home.join("sessions").join(format!("rollout-{id}.json"))
    }

    pub fn load(shapes: &Shapes, id: &str) -> Option<Thread> {
        // An id is a UUID. Anything else could name another file.
        if id.contains(['/', '\\', '.']) {
            return None;
        }
        serde_json::from_slice(&std::fs::read(Thread::file(shapes, id)).ok()?).ok()
    }

    /// All that were ever kept.
    pub fn load_all(shapes: &Shapes) -> Vec<Thread> {
        let folder = std::fs::read_dir(shapes.codex_home.join("sessions"));
        let files = folder.into_iter().flatten().flatten().map(|entry| entry.path());
        files.filter_map(|path| serde_json::from_slice(&std::fs::read(path).ok()?).ok()).collect()
    }

    pub fn save(&self, shapes: &Shapes) {
        // The real one keeps nothing either before something was said.
        if self.ephemeral || self.turns.is_empty() {
            return;
        }
        let path = Thread::file(shapes, &self.id);
        let folder = path.parent().expect("it is in a folder");
        // Whole or not at all: this process is made to die at any moment.
        let new = path.with_extension("new");
        let text = serde_json::to_string(self).expect("it is JSON");
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&new, text))
            .and_then(|()| std::fs::rename(&new, &path))
            .unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    }

    pub fn status(&self) -> Value {
        match &self.active {
            Some(active) => json!({ "type": "active", "activeFlags": active.flags }),
            None if self.turns.last().is_some_and(|turn| turn.status == "failed") => {
                json!({ "type": "systemError" })
            }
            None => json!({ "type": "idle" }),
        }
    }

    /// What the person said first.
    pub fn first(&self) -> &str {
        let mut items = self.turns.iter().flat_map(|turn| &turn.items);
        items.find_map(|item| item["content"][0]["text"].as_str()).unwrap_or_default()
    }

    pub fn read_state(&self) -> Value {
        let unread = self.unread.as_ref().map(|turn| json!({ "type": "turn", "turnId": turn }));
        json!({ "firstUnread": unread, "revision": self.revision })
    }

    /// As the server describes it.
    pub fn shape(&self, shapes: &Shapes, turns: bool) -> Value {
        let cwd = &self.settings["cwd"];
        let turns = self.turns.iter().filter(|_| turns);
        with(
            shapes.says("thread/started")["thread"].take(),
            [
                ("id", json!(self.id)),
                ("sessionId", json!(self.id)),
                ("forkedFromId", json!(self.forked_from)),
                ("name", json!(self.name)),
                ("preview", json!(self.first())),
                ("ephemeral", json!(self.ephemeral)),
                ("model", self.settings["model"].clone()),
                ("cwd", cwd.clone()),
                ("environments", self.settings["environments"].clone()),
                ("path", json!((!self.ephemeral).then(|| Thread::file(shapes, &self.id)))),
                ("createdAt", json!(self.created / 1000)),
                ("updatedAt", json!(self.updated / 1000)),
                ("recencyAt", json!(self.updated / 1000)),
                ("status", self.status()),
                ("turns", turns.map(|turn| turn.shape(shapes, "full")).collect()),
            ],
        )
    }

    /// The settings go in at the top of an answer, as with `thread/start`.
    pub fn opened(&self, shapes: &Shapes, answer: Value, turns: bool) -> Value {
        let settings = &self.settings;
        with(
            answer,
            [
                ("thread", self.shape(shapes, turns)),
                ("model", settings["model"].clone()),
                ("serviceTier", settings["serviceTier"].clone()),
                ("cwd", settings["cwd"].clone()),
                ("runtimeWorkspaceRoots", json!([settings["cwd"]])),
                ("approvalPolicy", settings["approvalPolicy"].clone()),
                ("approvalsReviewer", settings["approvalsReviewer"].clone()),
                ("sandbox", settings["sandboxPolicy"].clone()),
                ("reasoningEffort", settings["effort"].clone()),
            ],
        )
    }

    /// Takes over the settings that came with a request, and says whether one is new.
    pub fn absorb(&mut self, params: &Value) -> bool {
        let before = self.settings.clone();
        for name in [
            "approvalPolicy",
            "approvalsReviewer",
            "collaborationMode",
            "cwd",
            "effort",
            "model",
            "personality",
            "sandboxPolicy",
            "serviceTier",
            "summary",
        ] {
            if !params[name].is_null() {
                self.settings[name] = params[name].clone();
            }
        }
        let kind = match params["sandbox"].as_str() {
            Some("read-only") => Some("readOnly"),
            Some("workspace-write") => Some("workspaceWrite"),
            Some("danger-full-access") => Some("dangerFullAccess"),
            _ => None,
        };
        if let Some(kind) = kind {
            self.settings["sandboxPolicy"] = json!({ "type": kind });
        }
        let sandbox = &mut self.settings["sandboxPolicy"];
        if sandbox["type"] != "dangerFullAccess" && sandbox["networkAccess"].is_null() {
            sandbox["networkAccess"] = json!(false);
        }
        let cwd = self.settings["cwd"].clone();
        for environment in self.settings["environments"].as_array_mut().into_iter().flatten() {
            environment["cwd"] = cwd.clone();
            environment["runtimeWorkspaceRoots"] = json!([cwd]);
        }
        self.settings != before
    }

    pub fn turn(&mut self, id: &str) -> &mut Turn {
        self.turns.iter_mut().find(|turn| turn.id == id).expect("a turn that was begun")
    }

    pub fn touch(&mut self) {
        self.updated = now::ms();
    }
}

impl Turn {
    /// `view` is how much of its items it carries: `full`, `summary` or `notLoaded`.
    pub fn shape(&self, shapes: &Shapes, view: &str) -> Value {
        let said = |item: &&Value| item["type"] == "agentMessage";
        let items: Vec<Value> = match view {
            "full" => self.items.clone(),
            "summary" => self.items.iter().rfind(said).cloned().into_iter().collect(),
            _ => Vec::new(),
        };
        let view = if items.is_empty() { "notLoaded" } else { view };
        with(
            shapes.says("turn/started")["turn"].take(),
            [
                ("id", json!(self.id)),
                ("rootTurnId", json!(self.id)),
                ("items", json!(items)),
                ("itemsView", json!(view)),
                ("status", json!(self.status)),
                ("error", self.error.clone()),
                ("startedAt", json!((self.started > 0).then_some(self.started / 1000))),
                ("completedAt", json!(self.completed.map(|at| at / 1000))),
                ("durationMs", json!(self.completed.map(|at| at - self.started))),
            ],
        )
    }
}

/// One page of a list that is kept oldest first, and the cursors to the ones beside it.
pub fn page(thread: &str, kind: &str, list: &[Value], params: &Value) -> Value {
    let cursor = |at: usize, include: bool| {
        json!({
            "requestedThreadId": thread,
            "rolloutOrdinal": at,
            "includeAnchor": include,
            "scope": { "kind": kind },
        })
        .to_string()
    };
    let newest_first = params["sortDirection"] != "asc";
    let limit = params["limit"].as_u64().map_or(100, |limit| limit as usize);
    let from: Option<Value> =
        params["cursor"].as_str().and_then(|text| serde_json::from_str(text).ok());
    let mut order: Vec<usize> = (0..list.len()).collect();
    if newest_first {
        order.reverse();
    }
    if let Some(from) = from {
        let anchor = from["rolloutOrdinal"].as_u64().unwrap_or_default() as usize;
        let include = from["includeAnchor"] == true;
        order.retain(|&at| {
            (at == anchor && include) || if newest_first { at < anchor } else { at > anchor }
        });
    }
    let more = order.len() > limit;
    order.truncate(limit);
    json!({
        "data": order.iter().map(|&at| list[at].clone()).collect::<Vec<_>>(),
        "nextCursor": order.last().filter(|_| more).map(|&at| cursor(at, false)),
        "backwardsCursor": order.first().map(|&at| cursor(at, true)),
    })
}

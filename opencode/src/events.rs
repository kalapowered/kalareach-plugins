// SPDX-License-Identifier: Apache-2.0

//! What the server says as it happens, about the conversation on the screen.

use crate::api::Api;
use crate::calls::Call;
use crate::follow::Follow;
use crate::history::model_of;
use crate::items;
use crate::queue;
use crate::reports;
use kr_plugin::api::talk::What;
use kr_plugin::spawn;
use kr_plugin::text::closing_line;
use kr_plugin::time::{Duration, Instant, now};
use serde_json::Value;

/// How often text that is being written reaches the phones.
const FLUSH: Duration = Duration::from_millis(150);
/// The server loads what there is to pick from over a few events. This long after the first of
/// them, it is read once.
const SOON: Duration = Duration::from_millis(300);

/// Whether what there is to pick from may be another now.
fn changes_the_catalog(kind: &str) -> bool {
    let listed = ["command", "model", "agent", "skill", "session"];
    let conversations = [
        "session.renamed",
        "session.created",
        "session.deleted",
        "session.archived",
        "session.unarchived",
    ];
    let updated = kind.strip_suffix(".updated").is_some_and(|what| listed.contains(&what));
    updated || conversations.contains(&kind)
}

impl Follow {
    pub fn event(&mut self, mut event: Value) {
        let kind = event["type"].as_str().unwrap_or_default();
        let data = &event["data"];
        if changes_the_catalog(kind) {
            self.stale.get_or_insert_with(|| Instant::now() + SOON);
        }
        let session = data["sessionID"].as_str().unwrap_or_default();
        let shown = self.shared.session().as_deref() == Some(session);
        let mut replaced = false;
        match kind {
            // While the history is read, what waits isn't all known: the stop is taken with the
            // replay, after what was said before it.
            "session.execution.interrupted" => match shown && self.loading.is_some() {
                // The next turn may begin before that, and forget what the stop was for.
                true => replaced = self.shared.state().replacing.remove(session),
                false => self.stopped(session),
            },
            // A stop that "Interrupt and send" asked for is over with the turn, however it ended.
            _ if kind.starts_with("session.execution.") => {
                self.shared.state().replacing.remove(session);
            }
            _ => {}
        }
        if self.turns.event(kind, data) {
            if shown && kind.starts_with("session.execution.") {
                match &mut self.loading {
                    Some(held) => {
                        if replaced {
                            event["replaced"] = true.into();
                        }
                        held.push(event);
                    }
                    None => self.turn(kind),
                }
            }
            self.publish();
            return;
        }
        if !shown {
            // One that waits there has its row here, from when that conversation was on the screen.
            if kind == "session.inbox.delivered" {
                self.delivered(data);
            }
            return;
        }
        if let Some(held) = &mut self.loading {
            held.push(event);
            return;
        }
        self.on_screen(kind, session, data);
    }

    fn on_screen(&mut self, kind: &str, session: &str, data: &Value) {
        let message = data["assistantMessageID"].as_str().unwrap_or_default();
        let ordinal = data["ordinal"].as_u64().unwrap_or_default();
        let text = data["text"].as_str().unwrap_or_default();
        let delta = data["delta"].as_str().unwrap_or_default();
        match kind {
            // Says which model and agent a turn uses, also when nobody picked them.
            "session.step.started" => {
                if let Some(agent) = data["agent"].as_str() {
                    let mut state = self.shared.state();
                    state.agent = agent.to_owned();
                    state.model = model_of(&data["model"]);
                }
                self.publish();
            }
            "session.inbox.enqueued" => {
                self.enqueued(session, data["inboxID"].as_str().unwrap_or_default(), &data["item"]);
            }
            "session.inbox.delivered" => self.delivered(data),
            "session.inbox.cancelled" => {
                let id = data["inboxID"].as_str().unwrap_or_default();
                self.reports.remove(id);
                let ours = self.shared.state().taking.contains_key(id);
                if ours {
                    queue::confirmed(&self.shared, id);
                    self.shared.state().taking.remove(id);
                } else if self.cx.waiting(id).is_some() && !self.cx.is_held(id) {
                    self.cx.forget(id, "A queued message was taken back.", false);
                }
            }
            "session.text.started" => {
                self.show_thoughts();
                self.texts.insert(items::part(message, 't', ordinal), String::new());
                self.cx.line("Writing");
            }
            "session.text.delta" => {
                let id = items::part(message, 't', ordinal);
                self.texts.entry(id.clone()).or_default().push_str(delta);
                self.dirty.insert(id);
                self.flush.get_or_insert_with(|| Instant::now() + FLUSH);
            }
            "session.text.ended" => {
                let id = items::part(message, 't', ordinal);
                self.texts.remove(&id);
                self.dirty.remove(&id);
                self.wrote(id, text);
            }
            "session.reasoning.delta" => {
                let id = items::part(message, 'r', ordinal);
                self.thoughts.entry(id).or_default().push_str(delta);
            }
            "session.reasoning.ended" => {
                let id = items::part(message, 'r', ordinal);
                self.thoughts.remove(&id);
                if !text.trim().is_empty() {
                    self.cx.put(id, What::Thought { text: text.to_owned() });
                }
            }
            "session.tool.input.started" => {
                self.show_thoughts();
                let id = data["id"].as_str().unwrap_or_default();
                let name = data["name"].as_str().unwrap_or_default();
                let mut call = Call::new(items::call_row(message, id), name, now());
                call.started = Some(Instant::now());
                self.calls.insert(id.to_owned(), call);
            }
            "session.tool.called" | "session.tool.progress" => self.running(kind, data),
            "session.tool.success" => self.ended(data, "completed"),
            "session.tool.failed" => self.ended(data, "error"),
            "session.step.failed" if data["error"]["type"] != "aborted" => {
                let text = data["error"]["message"].as_str().unwrap_or("Something went wrong.");
                let what = What::Note { text: text.to_owned(), bad: true };
                self.cx.put(format!("{message}:error"), what);
            }
            "session.compaction.ended" | "session.shell.ended" => self.load(),
            "session.model.selected" => {
                self.shared.state().model = model_of(&data["model"]);
                self.publish();
            }
            "session.agent.selected" => {
                if let Some(agent) = data["agent"].as_str() {
                    self.shared.state().agent = agent.to_owned();
                    self.publish();
                }
            }
            "session.renamed" => {
                self.title = data["title"].as_str().unwrap_or_default().to_owned();
            }
            _ => {}
        }
    }

    /// Something waits in OpenCode's queue, from the person or from itself.
    pub fn enqueued(&mut self, session: &str, id: &str, item: &Value) {
        match item["type"].as_str() {
            Some("user") => self.said(session, id, &item["payload"], item["delivery"] == "queue"),
            Some("synthetic") => {
                self.reports.extend(reports::row(&item["payload"]).map(|row| (id.to_owned(), row)));
            }
            _ => {}
        }
    }

    /// OpenCode took something out of a queue to answer it.
    fn delivered(&mut self, data: &Value) {
        let id = data["inboxID"].as_str().unwrap_or_default();
        if let Some(row) = self.reports.remove(id) {
            self.cx.put(id, row);
        }
        self.shared.state().taking.remove(id);
        // Its row says it as it was written.
        if self.cx.waiting(id).is_some() {
            self.cx.took(id);
        }
    }

    fn wrote(&mut self, id: String, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.words = closing_line(text);
        if let Some(turn) = &mut self.making {
            turn.reply.push_str(text);
            turn.reply.push('\n');
        }
        self.look_for_links(text);
        self.cx.put(id, What::Wrote { text: text.to_owned(), writing: false });
    }

    pub fn look_for_links(&self, text: &str) {
        if text.contains("://") {
            self.cx.links(text);
        }
    }

    /// A turn was stopped. Unless something is said in its place, what waits is held back.
    pub fn stopped(&mut self, session: &str) {
        if self.shared.state().replacing.remove(session) {
            return;
        }
        // An app from before shows a held message as one that waits, with no way to send it.
        if !self.cx.shows_held() {
            return;
        }
        let mut ids = self.cx.queued(session);
        // Somebody at the computer who presses Esc finds what they queued there where it was.
        if self.shared.stop_of(session).is_none() {
            ids.retain(|id| queue::from_a_phone(id));
        }
        let api: Option<Api> = self.shared.api().filter(|_| !ids.is_empty());
        if let Some(api) = api {
            self.tasks.spawn(queue::stopped(self.shared.clone(), api, session.to_owned(), ids));
        }
    }

    /// A turn of the conversation on the screen starts or ends.
    pub fn turn(&mut self, kind: &str) {
        if kind == "session.execution.started" {
            self.words.clear();
            self.making = Some(self.making_since(now()));
        } else {
            self.finish_texts();
            self.turns.line(kind, &self.words);
            if let Some(turn) = self.making.take() {
                let cx = self.cx.clone();
                spawn(async move { cx.made(turn).await });
            }
        }
    }

    pub fn flush(&mut self) {
        self.flush = None;
        for id in self.dirty.drain() {
            if let Some(text) = self.texts.get(&id) {
                self.cx.put(id, What::Wrote { text: text.clone(), writing: true });
            }
        }
    }

    /// The thinking so far, before what follows it gets a row.
    fn show_thoughts(&self) {
        for (id, text) in &self.thoughts {
            if !text.trim().is_empty() {
                self.cx.put(id.clone(), What::Thought { text: text.clone() });
            }
        }
    }

    /// Text that was cut off stays as far as it came.
    fn finish_texts(&mut self) {
        self.flush = None;
        self.dirty.clear();
        self.thoughts.clear();
        for (id, text) in self.texts.drain() {
            if !text.trim().is_empty() {
                self.cx.put(id, What::Wrote { text, writing: false });
            }
        }
    }
}

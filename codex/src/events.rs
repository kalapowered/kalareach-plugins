// SPDX-License-Identifier: Apache-2.0

//! What Codex's server says while it works, as the conversation shows it.

use crate::follow::Follow;
use crate::history::made_in;
use crate::{items, queue};
use kr_plugin::api::Made;
use kr_plugin::api::talk::{Ran, SessionState, TodoEntry, TodoState, What};
use kr_plugin::spawn;
use kr_plugin::time::{Duration, Instant, now, timeout};
use serde_json::Value;
use std::collections::HashSet;

/// How often text that is being written reaches the phones.
const FLUSH: Duration = Duration::from_millis(150);
/// The most web apps that one terminal is watched for.
const LINKS: usize = 32;
/// The most of a command's output that is kept.
const OUTPUT: usize = 256 * 1024;
/// How much of an output that grows is looked through for addresses each time.
const NEWEST: usize = 32 * 1024;
/// The clock of files may be that much behind ours, in milliseconds. So long after a turn, what was
/// written isn't surely the next one's.
const COARSE: u64 = 2000;

impl Follow {
    pub fn server(&mut self, mut message: Value) {
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        if let Some(id) = message.get("id").cloned() {
            self.request(id, &method, &message["params"]);
            return;
        }
        let params = message["params"].take();
        match method.as_str() {
            "serverRequest/resolved" => {
                let key = params["requestId"].to_string();
                self.desk.remove(&key);
                self.asks.remove(&key);
                return;
            }
            "windowsSandbox/setupCompleted" => return self.sandbox_set_up(&params),
            "account/rateLimits/updated" => {
                self.limits = params["rateLimits"].clone();
                return;
            }
            _ => {}
        }
        // Helpers and Codex's own side conversations have threads of their own.
        if params["threadId"].as_str() != self.thread.as_deref() {
            return;
        }
        match method.as_str() {
            "turn/started" if !self.reviewing => self.started(&params["turn"]["id"]),
            "turn/completed" => self.turn_over(&params["turn"]),
            "item/started" => self.item_started(&params),
            "item/completed" => self.item_completed(&params),
            "item/agentMessage/delta" | "item/plan/delta" => self.grow(&params, "text"),
            "item/commandExecution/outputDelta" => self.grow(&params, "aggregatedOutput"),
            "turn/plan/updated" => self.todo(&params),
            "thread/settings/updated" => {
                if let (Some(thread), Some(new)) =
                    (&mut self.shared.state().thread, params["threadSettings"].as_object())
                {
                    for (key, value) in new {
                        thread.settings[key] = value.clone();
                    }
                }
                self.publish();
            }
            "error" if params["willRetry"] == true => self.cx.line("Trying again"),
            _ => {}
        }
    }

    fn started(&mut self, turn: &Value) {
        self.since = Some(now());
        self.ended = SessionState::Idle;
        self.words.clear();
        if let Some(turn) = turn.as_str() {
            self.turns.entry(turn.to_owned()).or_default().since = now();
        }
        self.plan = None;
        if let Some(thread) = &mut self.shared.state().thread {
            thread.turn = turn.as_str().map(str::to_owned);
        }
        self.cx.line("Thinking");
        self.publish();
    }

    pub fn turn_over(&mut self, turn: &Value) {
        let id = turn["id"].as_str();
        let (replaced, now) = {
            let mut state = self.shared.state();
            if state.begun.as_deref() == id {
                state.begun = None;
            }
            let replaced = state.replacing.take_if(|turn| Some(turn.as_str()) == id).is_some();
            (replaced, state.thread.as_ref().and_then(|thread| thread.turn.clone()))
        };
        self.close_words();
        if turn["status"] == "interrupted" && !replaced {
            let id = format!("stopped-{}", id.unwrap_or_default());
            self.cx.put(id, What::Note { text: "Stopped.".to_owned(), bad: false });
            self.stopped();
        }
        self.offer_files(turn);
        // The end of a turn may come after the next one has started.
        if now.is_none_or(|now| id == Some(now.as_str())) {
            self.reviewing = false;
            self.finished(turn);
        }
    }

    fn item_started(&mut self, params: &Value) {
        let item = &params["item"];
        // A review's turn is announced by its first item only.
        if item["type"] == "enteredReviewMode" {
            self.started(&params["turnId"]);
        }
        self.doing(item);
        self.show(item, false);
        if let (Some(_), Some(id)) = (self.since, item["id"].as_str()) {
            let turn = params["turnId"].as_str().unwrap_or_default().to_owned();
            let began = params["startedAtMs"].as_u64().unwrap_or_else(now);
            self.turns.entry(turn).or_default().began.insert(id.to_owned(), began);
        }
        self.keep_going(item.clone());
    }

    fn item_completed(&mut self, params: &Value) {
        let item = &params["item"];
        if let Some(id) = item["id"].as_str() {
            self.going.remove(id);
            self.dirty.remove(id);
        }
        self.show(item, true);
        self.completed(item);
        if self.since.is_none() {
            // The last of those that ran on takes their button with it.
            self.publish();
        } else {
            let turn = params["turnId"].as_str().unwrap_or_default().to_owned();
            self.turns.entry(turn).or_default().completed(item, &self.folder);
        }
    }

    pub fn keep_going(&mut self, item: Value) {
        if let Some(id) = item["id"].as_str() {
            self.going.insert(id.to_owned(), item);
        }
    }

    /// One line about what it is doing now.
    fn doing(&self, item: &Value) {
        let line = match item["type"].as_str().unwrap_or_default() {
            "commandExecution" => {
                let line = item["command"].as_str().unwrap_or_default();
                format!("Running {}", items::headline(&items::unwrapped(line)).0)
            }
            "fileChange" => "Editing files".into(),
            "agentMessage" => "Writing".into(),
            "reasoning" => "Thinking".into(),
            "webSearch" => "Searching the web".into(),
            "mcpToolCall" => format!("Using {}", item["server"].as_str().unwrap_or_default()),
            "contextCompaction" => "Summarising the conversation".into(),
            _ => return,
        };
        self.cx.line(line);
    }

    pub fn reviews(&mut self, item: &Value) {
        match item["type"].as_str() {
            Some("enteredReviewMode") => self.reviewing = true,
            Some("exitedReviewMode") => self.reviewing = false,
            _ => {}
        }
    }

    /// A message of ours that Codex has taken. True if the conversation has its row, which keeps
    /// what the person wrote: Codex gives a queued picture back as bytes, without its name.
    pub fn takes(&self, item: &Value) -> bool {
        item["type"] == "userMessage" && ours(item).is_some_and(|id| self.cx.took(id))
    }

    pub fn show(&mut self, item: &Value, done: bool) {
        let rows = items::shown(item, done, &self.folder);
        self.puts(item, rows);
    }

    /// The same with its rows, which are much work for a long output.
    pub fn puts(&mut self, item: &Value, rows: Vec<(String, What)>) {
        self.reviews(item);
        // What the reviewer was told to do, which the person didn't say.
        if self.reviewing && item["type"] == "userMessage" || self.takes(item) {
            return;
        }
        for (id, what) in rows {
            // A message of ours keeps the id that it had while it waited in the queue.
            let id = ours(item).map_or(id, str::to_owned);
            if let What::Ran(Ran { more: true, .. }) = what
                && let Some(output) = item["aggregatedOutput"].as_str()
            {
                self.shared.keep_output(&id, output.to_owned());
            }
            self.cx.put(id, what);
        }
    }

    /// Words that a turn was cut off in the middle of never end by themselves, and would look as
    /// if they were still being written. A command that runs on is another matter.
    fn close_words(&mut self) {
        let words = |item: &&Value| matches!(item["type"].as_str(), Some("agentMessage" | "plan"));
        let cut: Vec<Value> = self.going.values().filter(words).cloned().collect();
        for item in cut {
            if let Some(id) = item["id"].as_str() {
                self.going.remove(id);
                self.dirty.remove(id);
            }
            self.show(&item, true);
        }
    }

    fn completed(&mut self, item: &Value) {
        match item["type"].as_str().unwrap_or_default() {
            "agentMessage" => {
                let text = item["text"].as_str().unwrap_or_default();
                self.words = text.lines().next().unwrap_or_default().to_owned();
                self.links(text, true);
                if item["delivery"] == "async" {
                    self.passing(item);
                }
            }
            "commandExecution" => {
                self.links(item["aggregatedOutput"].as_str().unwrap_or_default(), true);
            }
            "userMessage" => {
                self.goes_on();
                self.answered_in_passing(item);
                self.plan_answered(item);
            }
            "plan" => self.plan = item["text"].as_str().map(str::to_owned),
            _ => {}
        }
    }

    fn grow(&mut self, params: &Value, key: &str) {
        let (Some(id), Some(delta)) = (params["itemId"].as_str(), params["delta"].as_str()) else {
            return;
        };
        let Some(item) = self.going.get_mut(id) else { return };
        let mut text = match item[key].take() {
            Value::String(text) => text,
            _ => String::new(),
        };
        text.push_str(delta);
        if text.len() > OUTPUT {
            text.drain(..text.ceil_char_boundary(text.len() - OUTPUT / 2));
        }
        item[key] = text.into();
        self.dirty.insert(id.to_owned());
        self.flush.get_or_insert_with(|| Instant::now() + FLUSH);
    }

    pub fn flush(&mut self) {
        self.flush = None;
        for id in std::mem::take(&mut self.dirty) {
            let Some(item) = self.going.get(&id).cloned() else { continue };
            self.show(&item, false);
            // A dev server prints its address and keeps running.
            if let Some(output) = item["aggregatedOutput"].as_str() {
                let newest = output.ceil_char_boundary(output.len().saturating_sub(NEWEST));
                self.links(&output[newest..], false);
            }
        }
    }

    /// Said again at each mention: a server may need longer to start than `kr` looks for it, and
    /// what finds it later knows only its port. `whole`: nothing more comes behind it.
    fn links(&mut self, text: &str, whole: bool) {
        let mut said = HashSet::new();
        for address in items::links(text) {
            let cut = !whole && text.ends_with(address);
            let host = address.split('/').nth(2).unwrap_or(address);
            let port = host.rsplit(':').next().unwrap_or(host);
            if cut
                || said.contains(port)
                || self.links.len() >= LINKS && !self.links.contains_key(port)
            {
                continue;
            }
            said.insert(port);
            // The first one of a port is the one that it says for the person.
            let first = self.links.entry(port.to_owned()).or_insert_with(|| address.to_owned());
            self.cx.links(&**first);
        }
    }

    fn todo(&mut self, params: &Value) {
        let steps = params["plan"].as_array().into_iter().flatten();
        let entries = steps.filter_map(|step| {
            let state = match step["status"].as_str()? {
                "completed" => TodoState::Done,
                "inProgress" => TodoState::Doing,
                _ => TodoState::Open,
            };
            Some(TodoEntry { text: step["step"].as_str()?.to_owned(), state })
        });
        let id = format!("todo-{}", params["turnId"].as_str().unwrap_or_default());
        self.cx.put(id, What::Todo { entries: entries.collect() });
    }

    /// Has the files that a turn made put into the conversation, now that it is over.
    fn offer_files(&mut self, turn: &Value) {
        let (Some(id), Some(thread)) = (turn["id"].as_str(), self.thread.clone()) else { return };
        let did = self.turns.remove(id).unwrap_or_default();
        // One that began before this main process did: the server knows what was done in it.
        let whole = did.since > 0;
        let began = turn["startedAt"].as_u64().map(|seconds| seconds * 1000);
        let since = if whole { did.since } else { began.unwrap_or_else(now) };
        // However soon this turn began after the one before.
        let since = since.max(self.over + COARSE);
        self.over = now();
        let (shared, id, folder) = (self.shared.clone(), id.to_owned(), self.folder.clone());
        self.tasks.spawn(async move {
            let made = match whole {
                true => did.made,
                false => {
                    let read = made_in(&shared, &thread, &id, &folder);
                    timeout(Duration::from_secs(10), read).await.unwrap_or_default()
                }
            };
            shared.cx.made(Made { since, folder, ..made }).await;
        });
    }

    /// A turn was stopped, and nothing was said in its place: what waits is held back.
    fn stopped(&mut self) {
        // An app from before shows a held message as one that waits, with no way to send it.
        if let Some(thread) = self.thread.clone().filter(|_| self.cx.shows_held()) {
            let ids = self.cx.queued(&thread);
            spawn(queue::hold(self.shared.clone(), thread, ids));
        }
    }

    fn finished(&mut self, turn: &Value) {
        self.since = None;
        if let Some(thread) = &mut self.shared.state().thread {
            thread.turn = None;
        }
        self.flush();
        // A command that still runs goes on in the background, as at the desk: what it prints
        // still reaches the phones, and they can stop it.
        self.going
            .retain(|_, item| item["type"] == "commandExecution" && item["status"] == "inProgress");
        self.desk.clear();
        // A question asked in passing stays on the phone after its turn: an answer only has to start
        // the next one, and a phone may not have been looked at yet. One more turn, and it goes.
        for key in std::mem::take(&mut self.left_open) {
            self.asks.remove(&key);
        }
        if turn["status"] == "completed" {
            let passing = self.asks.keys().filter(|key| key.starts_with("q:"));
            self.left_open = passing.cloned().collect();
        } else {
            self.asks.retain(|key, _| !key.starts_with("q:"));
        }
        match turn["status"].as_str().unwrap_or_default() {
            "interrupted" => {
                self.ended = SessionState::Idle;
                self.cx.line("Stopped");
            }
            "failed" => {
                self.ended = SessionState::Finished { at: now(), failed: true };
                let error = &turn["error"];
                let mut text = error["message"].as_str().unwrap_or("Codex stopped.").to_owned();
                if error["codexErrorInfo"] == "usageLimitExceeded"
                    && let Some(back) = back_in(&self.limits, now() / 1000)
                {
                    text = format!("Codex reached its usage limit. It is back in {back}.");
                }
                self.cx.line(text.clone());
                let id = format!("failed-{}", turn["id"].as_str().unwrap_or_default());
                self.cx.put(id, What::Note { text, bad: true });
            }
            _ => {
                self.ended = SessionState::Finished { at: now(), failed: false };
                self.cx.line(self.words.clone());
                self.ask_about_the_plan();
            }
        }
        self.load_catalog();
        self.publish();
    }
}

/// The id that we gave a message, if it is one of ours.
fn ours(item: &Value) -> Option<&str> {
    item["clientId"].as_str().filter(|id| id.starts_with("kr-"))
}

/// How long until a used-up limit starts again, in words.
fn back_in(limits: &Value, now: u64) -> Option<String> {
    let used_up = ["primary", "secondary"]
        .iter()
        .map(|window| &limits[*window])
        .filter(|window| window["usedPercent"].as_f64().is_some_and(|used| used >= 100.0));
    let resets = used_up.filter_map(|window| window["resetsAt"].as_u64()).max()?;
    let minutes = resets.checked_sub(now)?.div_ceil(60);
    Some(match minutes {
        0..60 => format!("{minutes} minutes"),
        60..1440 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} days", minutes.div_ceil(1440)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn says_when_a_limit_is_over() {
        let limits = json!({
            "primary": { "usedPercent": 100, "resetsAt": 8000 },
            "secondary": { "usedPercent": 40, "resetsAt": 900_000 },
        });
        assert_eq!(back_in(&limits, 200).as_deref(), Some("2 h 10 min"));
        assert_eq!(back_in(&json!({}), 200), None);
    }
}

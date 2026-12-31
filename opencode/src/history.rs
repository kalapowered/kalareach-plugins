// SPDX-License-Identifier: Apache-2.0

//! The conversation on the screen as the server has it: read when it comes to the screen, and
//! again whenever events may have been missed.

use crate::api::{Api, Refused};
use crate::calls::{self, Call};
use crate::follow::{Follow, News, Read};
use crate::items::{self, Shown};
use crate::queue;
use kr_plugin::api::Made;
use kr_plugin::api::talk::What;
use kr_plugin::spawn;
use kr_plugin::text::closing_line;
use kr_plugin::time::{Duration, now, sleep};
use serde_json::Value;
use std::collections::HashSet;

/// How many of a conversation's messages are read, from the end. The server gives no more at once.
const LATEST: usize = 200;
/// And how many where the newest ones are too large to be read at once.
const FEWEST: usize = 1;
/// How many of their rows a phone gets. One message can have dozens, and `kr` takes some thousand from
/// us at once.
const ROWS: usize = 600;

/// The newest messages, the newest first, and whether there are older ones.
async fn newest(api: &Api, session: &str) -> Result<(Vec<Value>, bool), Refused> {
    let path = format!("/api/session/{session}/message");
    let mut limit = LATEST;
    loop {
        let query = [("limit", &*limit.to_string()), ("order", "desc")];
        match api.search(&path, &query).await {
            Err(refused) if refused.large && limit > FEWEST => limit = FEWEST.max(limit / 4),
            Err(refused) => return Err(refused),
            Ok(messages) => {
                let more = messages.len() >= limit;
                return Ok((messages, more));
            }
        }
    }
}

impl Follow {
    /// The conversation that was asked about, unless it is a helper's, which stays in its parent's.
    pub fn session(&mut self, info: &Value) {
        let Some(id) = info["id"].as_str() else { return };
        if self.wanted.as_deref() != Some(id) {
            return;
        }
        let before = {
            let mut state = self.shared.state();
            if state.next.as_deref() == Some(id) {
                state.next = None;
            }
            if info["parentID"].is_string() {
                return;
            }
            state.agent = info["agent"].as_str().unwrap_or("build").to_owned();
            state.model = model_of(&info["model"]);
            state.shown.retain(|other| other != id);
            state.shown.push(id.to_owned());
            state.outputs.clear();
            state.session.replace(id.to_owned())
        };
        if before.as_deref() == Some(id) {
            return;
        }
        if before.is_some() {
            self.switched += 1;
        }
        self.shared.state().empty = false;
        self.note = self.switched > 0;
        self.title = info["title"].as_str().unwrap_or_default().to_owned();
        self.directory = info["location"]["directory"].as_str().unwrap_or_default().to_owned();
        self.texts.clear();
        self.thoughts.clear();
        self.dirty.clear();
        self.calls.clear();
        self.making = None;
        self.words.clear();
        self.turns.shown();
        self.load();
        self.load_catalog();
        self.publish();
    }

    /// Reads the conversation on the screen. Its events wait until that is done.
    pub fn load(&mut self) {
        let (Some(api), Some(session)) = (self.shared.api(), self.shared.session()) else { return };
        // A stop that waits for what is read is not lost with a read that is started over.
        let mut before = self.loading.take().unwrap_or_default();
        before.retain(|event| event["type"] == "session.execution.interrupted");
        self.loading = Some(before);
        self.loads += 1;
        let load = self.loads;
        let news = self.news.clone();
        // One that is said from here on may be missing in the queue that is read.
        let mut waits = self.cx.queued(&session);
        waits.retain(|id| !self.shared.state().flying.contains_key(id));
        self.tasks.spawn(async move {
            let mut read = None;
            for wait in [0, 1, 5] {
                sleep(Duration::from_secs(wait)).await;
                // The queue first: what OpenCode takes meanwhile is in the messages then.
                let inbox = api.inbox(&session).await;
                let messages = newest(&api, &session).await;
                // Large files that wait there are no reason to show nothing of the conversation.
                if let Ok((messages, more)) = messages
                    && (wait == 5 || inbox.as_ref().err().is_none_or(|refused| refused.large))
                {
                    read = Some(Read { messages, more, inbox: inbox.ok(), waits });
                    break;
                }
            }
            let _ = news.send(News::History { load, session, read });
        });
    }

    pub fn history(&mut self, session: &str, read: Read) {
        if self.shared.session().as_deref() != Some(session) {
            return;
        }
        let Read { messages, mut more, inbox, waits } = read;
        let folder = self.folder();
        if std::mem::take(&mut self.note) {
            let text = match messages.is_empty() {
                true => "New conversation".to_owned(),
                false => format!("Resumed: {}", self.title),
            };
            let what = What::Note { text, bad: false };
            self.cx.put(format!("switch-{}-{session}", self.switched), what);
        }
        // What is still being written is in what was read. Anything else has ended.
        self.texts.clear();
        self.thoughts.clear();
        self.dirty.clear();
        let mut running = HashSet::new();
        let mut listed = Vec::new();
        for message in messages.iter().rev() {
            if message["type"] == "assistant" && message["time"]["completed"].is_null() {
                self.going_on(message, &mut running);
            }
            let rows = items::message(message, &folder).into_iter();
            listed.extend(rows.map(|shown| {
                let at = items::came(message, &shown.0);
                (shown, at)
            }));
        }
        let older = listed.len().saturating_sub(ROWS);
        listed.drain(..older);
        more |= older > 0;
        // The conversation may be there already, or its newest part: from before a restart or an
        // update. What is older than that and isn't there would be added after the newest, so it
        // stays out.
        let held: Vec<bool> = listed.iter().map(|((id, _), _)| self.cx.has(id)).collect();
        let newest = newest_held(&listed, &held);
        if more && newest.is_none() {
            let text = "Older messages are only in Terminal.".to_owned();
            // It stands above them, so it is no newer than the first.
            let at = listed.first().map_or_else(now, |(_, at)| *at);
            self.cx.put_at(format!("older:{session}"), What::Note { text, bad: false }, at);
        }
        for (number, ((id, what), at)) in listed.into_iter().enumerate() {
            if let What::Wrote { text, .. } = &what {
                self.words = closing_line(text);
            }
            // What a phone wrote says what the phone wrote, not what OpenCode made of it.
            if matches!(what, What::Said(_)) && self.cx.took(&id) {
                continue;
            }
            if held[number] || newest.is_none_or(|newest| number > newest) {
                self.cx.put_at(id, what, at);
            }
        }
        self.calls.retain(|call, _| running.contains(call));
        // Of one that ended while we didn't look, only a part was here.
        let rows: HashSet<&str> = self.calls.values().map(|call| call.row.as_str()).collect();
        self.shared.state().outputs.retain(|row, _| rows.contains(row.as_str()));
        // A new one can't be opened again before something is said in it.
        let talk = |message: &Value| matches!(message["type"].as_str(), Some("user" | "assistant"));
        match messages.iter().any(talk) {
            true => self.goes_on(),
            false => {
                self.shared.state().empty = true;
                self.cx.nothing_to_open();
            }
        }
        let working = self.shared.state().busy.contains(session) || !running.is_empty();
        if working && self.making.is_none() {
            self.making = self.made_so_far(&messages);
        }
        if let Some(inbox) = inbox {
            self.queue(session, &inbox, waits);
        }
        self.replay(session);
        self.publish();
    }

    /// What waits, as OpenCode has it. `waits`: as we had it before that was read.
    fn queue(&mut self, session: &str, inbox: &[Value], mut waits: Vec<String>) {
        let still = self.cx.queued(session);
        waits.retain(|id| still.contains(id));
        for waiting in inbox.iter().filter(|waiting| waiting["type"] == "user") {
            if let Some(id) = waiting["id"].as_str() {
                waits.retain(|one| one != id);
                self.said(session, id, &waiting["payload"], waiting["delivery"] == "queue");
            }
        }
        waits.retain(|id| !self.shared.state().flying.contains_key(id));
        if let Some(api) = self.shared.api().filter(|_| !waits.is_empty()) {
            let session = session.to_owned();
            self.tasks.spawn(queue::settle(self.shared.clone(), api, session, waits));
        }
    }

    /// So that a phone can open the conversation again after a restart of the computer.
    fn goes_on(&self) {
        self.shared.state().empty = false;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        if let Some(session) = self.shared.session().filter(|id| id.bytes().all(plain)) {
            self.cx.goes_on("OpenCode", &["--session", &session]);
        }
    }

    /// Takes the events that waited for the history.
    pub fn replay(&mut self, session: &str) {
        for event in self.loading.take().unwrap_or_default() {
            match event["type"].as_str() {
                // What it says about working was taken when it came.
                Some(kind) if kind.starts_with("session.execution.") => {
                    let of = event["data"]["sessionID"].as_str().unwrap_or_default();
                    if kind == "session.execution.interrupted" && event["replaced"].is_null() {
                        self.stopped(of);
                    }
                    if of == session {
                        self.turn(kind);
                    }
                }
                _ => self.event(event),
            }
        }
    }

    /// Keeps what the live events of an unfinished message will add to.
    fn going_on(&mut self, message: &Value, running: &mut HashSet<String>) {
        let Some(message_id) = message["id"].as_str() else { return };
        let (mut texts, mut thoughts) = (0, 0);
        for content in message["content"].as_array().into_iter().flatten() {
            let text = || content["text"].as_str().unwrap_or_default().to_owned();
            match content["type"].as_str() {
                Some("text") => {
                    self.texts.insert(items::part(message_id, 't', texts), text());
                    texts += 1;
                }
                Some("reasoning") => {
                    self.thoughts.insert(items::part(message_id, 'r', thoughts), text());
                    thoughts += 1;
                }
                Some("tool") => {
                    let state = &content["state"];
                    // "streaming" while the model still writes what the call gets.
                    let status = state["status"].as_str();
                    let Some(id) = content["id"].as_str() else { continue };
                    if !matches!(status, Some("running" | "streaming")) {
                        continue;
                    }
                    running.insert(id.to_owned());
                    // One that we know keeps its start and what reads its output.
                    let call = self.calls.entry(id.to_owned()).or_insert_with(|| {
                        let name = content["name"].as_str().unwrap_or_default();
                        Call::new(items::call_row(message_id, id), name, calls::began(content))
                    });
                    if status == Some("running") {
                        call.input = state["input"].clone();
                        call.metadata = state["metadata"].clone();
                    }
                }
                _ => {}
            }
        }
    }

    /// Something that the person said, which may still wait.
    pub fn said(&mut self, session: &str, id: &str, payload: &Value, queued: bool) {
        self.goes_on();
        if !queued {
            if !self.cx.took(id) {
                self.cx.put(id, What::Said(queue::said(payload)));
            }
            return;
        }
        // A stop takes it out right now.
        if self.shared.state().taking.contains_key(id) {
            return;
        }
        // Typed at the computer, or a phone's that got there after we took it for lost.
        if self.cx.waiting(id).is_none() || self.cx.is_held(id) {
            self.cx.queue(id, queue::message(session, id, payload));
        }
        let (cx, id) = (self.cx.clone(), id.to_owned());
        spawn(async move { cx.sending(&id).await });
    }

    /// Nothing done yet in a turn that started then.
    pub fn making_since(&self, since: u64) -> Made {
        Made { since, folder: self.folder(), ..Made::default() }
    }

    /// What a turn that goes on had done before we looked, for the files that it made.
    fn made_so_far(&self, newest_first: &[Value]) -> Option<Made> {
        let start = newest_first.iter().position(|message| message["type"] == "user")?;
        let mut turn = self.making_since(newest_first[start]["time"]["created"].as_u64()?);
        for message in newest_first[..start].iter().rev() {
            for content in message["content"].as_array().into_iter().flatten() {
                let state = &content["state"];
                match content["type"].as_str() {
                    Some("text") => {
                        turn.reply.push_str(content["text"].as_str().unwrap_or_default());
                        turn.reply.push('\n');
                    }
                    Some("tool") if state["status"] == "completed" => {
                        let name = content["name"].as_str().unwrap_or_default();
                        let (input, metadata) = (&state["input"], &state["metadata"]);
                        calls::name_files(&mut turn, name, input, metadata, calls::began(content));
                    }
                    _ => {}
                }
            }
        }
        Some(turn)
    }
}

/// Provider and model of a `Model.Ref`.
pub fn model_of(model: &Value) -> Option<(String, String)> {
    let (provider, id) = (model["providerID"].as_str()?, model["id"].as_str()?);
    Some((provider.to_owned(), id.to_owned()))
}

/// The last item of a history that is in the conversation already, of those that the person didn't
/// say. A message of theirs is in it from when it was queued, which can be before replies that it
/// was taken after: those must not count as older than it.
fn newest_held(listed: &[(Shown, u64)], held: &[bool]) -> Option<usize> {
    let ours =
        |(((_, what), _), held): (&(Shown, u64), &bool)| *held && !matches!(what, What::Said(_));
    listed.iter().zip(held).rposition(ours)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_queued_message_taken_while_kr_was_away_hides_no_reply() {
        // A reply that the phone has, the one that came while kr was away, and the message that
        // waited: the phone has had it since it was queued.
        let messages = [
            json!({"id": "msg_1", "type": "assistant", "content": [{"type": "text", "text": "A"}]}),
            json!({"id": "msg_2", "type": "assistant", "content": [{"type": "text", "text": "B"}]}),
            json!({"id": "msg_3", "type": "user", "text": "queued"}),
        ];
        let listed: Vec<(Shown, u64)> = messages
            .iter()
            .flat_map(|message| items::message(message, "/w"))
            .map(|shown| (shown, 0))
            .collect();
        assert_eq!(listed.len(), 3);
        assert_eq!(newest_held(&listed, &[true, false, true]), Some(0));
    }
}

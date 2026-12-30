// SPDX-License-Identifier: Apache-2.0

//! What a person says, on its way to OpenCode, in its queue, and back out of it. Messages that wait
//! when the person stops OpenCode would go out with whatever is said next. So they are taken out,
//! and `kr` keeps them until the person says what happens to them.

use crate::act::{failed, gone};
use crate::api::{Api, Refused};
use crate::items;
use crate::shared::Shared;
use kr_plugin::api::talk::{Said, Why};
use kr_plugin::api::{Did, Message, On};
use kr_plugin::text::cut;
use kr_plugin::time::{Instant, now};
use kr_plugin::{no, random, spawn};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::rc::Rc;

/// Larger files than this are named by where they are, not by their bytes: `kr` saves what is held
/// back with the session, and has room for little.
const SMALL: usize = 1 << 20;

/// Something that the person said, which `kr` has and OpenCode doesn't yet.
pub struct Kept {
    pub id: String,
    send: String,
}

/// Remembers it before OpenCode has it, as that may take it up before it answers: a stop can then
/// hold it, and its row says what was written. `body` is a prompt without its id.
pub fn keep(shared: &Shared, session: &str, mut body: Value) -> Kept {
    let id = message_id();
    body["id"] = id.clone().into();
    let (said, send) = (said(&body), body.to_string());
    shared.state().flying.insert(id.clone(), false);
    shared.cx.queue(&id, Message { conversation: session.to_owned(), said, send: send.clone() });
    Kept { id, send }
}

/// Gives it to OpenCode. `by`: how long whoever said it waits for that.
pub async fn give(
    shared: &Rc<Shared>,
    api: &Api,
    session: &str,
    Kept { id, send }: &Kept,
    by: Option<Instant>,
) -> Result<(), Refused> {
    match hand_over(shared, api, session, id, send, by).await {
        // A stop was first, and has kept it.
        Err(_) if shared.cx.is_held(id) => Ok(()),
        given => given,
    }
}

/// Sends a message that `kr` keeps.
async fn hand_over(
    shared: &Rc<Shared>,
    api: &Api,
    session: &str,
    id: &str,
    body: &str,
    by: Option<Instant>,
) -> Result<(), Refused> {
    shared.state().flying.insert(id.to_owned(), false);
    let made = match shared.cx.sending(id).await {
        // To keep that can take a while where the disk is slow.
        true if by.is_some_and(|by| Instant::now() >= by) => Err(Refused {
            words: "That took too long, so nothing was sent. Try again.".to_owned(),
            ..Refused::default()
        }),
        true => {
            let on = On::Message { item: id.to_owned() };
            api.post_text(on, &format!("/api/session/{session}/prompt"), body).await.map(drop)
        }
        false => Err(Refused {
            words: "It was stopped before OpenCode had it.".to_owned(),
            ..Refused::default()
        }),
    };
    let wanted = shared.state().flying.remove(id).unwrap_or_default();
    if wanted {
        // One that surely isn't there is nothing to take out, but the stop waited for it.
        let there = made.as_ref().err().is_none_or(|refused| refused.unsure);
        let ids = there.then(|| id.to_owned()).into_iter().collect();
        spawn(stopped(shared.clone(), api.clone(), session.to_owned(), ids));
    }
    made
}

/// An id in the shape of OpenCode's own, which sort by when they were made.
fn message_id() -> String {
    thread_local!(static LAST: Cell<u64> = const { Cell::new(0) });
    let time = now().wrapping_mul(0x1000).max(LAST.get() + 1);
    LAST.set(time);
    format!("msg_{:012x}kr{}", time & 0xffff_ffff_ffff, random::hex(6))
}

/// Whether a phone sent the message of this id, and not somebody at the computer.
pub fn from_a_phone(id: &str) -> bool {
    id.get(16..18) == Some("kr")
}

/// A stop holds these, and is done then.
pub async fn stopped(shared: Rc<Shared>, api: Api, session: String, ids: Vec<String>) {
    let stop = shared.stop_of(&session);
    hold(shared.clone(), api, session, ids).await;
    // One that is still on its way comes here again by itself.
    let all = !shared.state().flying.values().any(|wanted| *wanted);
    if all {
        shared.stop_is_done(stop);
    }
}

/// Takes what waits out of OpenCode's queue. `ids` are those that waited when the stop came.
async fn hold(shared: Rc<Shared>, api: Api, session: String, mut ids: Vec<String>) {
    // One that is still on its way may get there yet. Whoever sent it comes back here.
    ids.retain(|id| match shared.state().flying.get_mut(id) {
        Some(wanted) => {
            *wanted = true;
            false
        }
        None => true,
    });
    if ids.is_empty() {
        return;
    }
    let inbox = api.inbox(&session).await;
    for id in ids {
        let message = match &inbox {
            Ok(inbox) => inbox
                .iter()
                .find(|one| one["id"] == id.as_str())
                .map(|waiting| message(&session, &id, &waiting["payload"])),
            // Its files are too many to read, say. Then what `kr` has of it stays, or the message
            // itself where it is if `kr` has only a part of it.
            Err(_) => match shared.cx.waiting(&id) {
                Some(message) if !is_whole(&message) => continue,
                message => message,
            },
        };
        let Some(message) = message else {
            settle_one(&shared, &api, &session, &id).await;
            continue;
        };
        // From here on `kr` may be the only one that has it.
        if shared.cx.waiting(&id).is_some_and(|ours| !is_whole(&ours)) {
            shared.cx.queue(&id, message.clone());
        }
        // Told before: the event that says it is gone may be here before the answer.
        shared.state().taking.insert(id.clone(), Some(message));
        let path = format!("/api/session/{session}/inbox/{id}");
        match api.delete(On::Nobody, &path).await {
            Ok(_) => confirmed(&shared, &id),
            // OpenCode has started on it.
            Err(refused) if !refused.unsure => {
                shared.state().taking.remove(&id);
            }
            // Its event will tell.
            Err(_) => {}
        }
    }
}

/// Events come with long strings cut, so a large file in what we made from one isn't the file.
fn is_whole(message: &Message) -> bool {
    let body: Value = serde_json::from_str(&message.send).unwrap_or_default();
    let mut files = body["files"].as_array().into_iter().flatten();
    files.all(|file| file["uri"].as_str().is_none_or(|uri| cut(uri).is_none()))
        && body["text"].as_str().is_none_or(|text| cut(text).is_none())
}

/// OpenCode says that a message which we took out is gone, and only then is it held.
pub fn confirmed(shared: &Shared, id: &str) {
    let message = shared.state().taking.get_mut(id).and_then(Option::take);
    if let Some(message) = message {
        shared.cx.queue(id, message);
        shared.cx.hold(id);
    }
}

/// A message that isn't in OpenCode's queue. It has taken it, as its history says, or it never got
/// there.
async fn settle_one(shared: &Shared, api: &Api, session: &str, id: &str) {
    match api.get(&format!("/api/session/{session}/message/{id}")).await {
        Ok(_) => {
            shared.cx.took(id);
        }
        // An app from before shows a held message as one that waits, with no way to send it.
        Err(refused) if refused.missing && shared.cx.shows_held() => {
            let flying = shared.state().flying.contains_key(id);
            if !flying {
                shared.cx.hold(id);
            }
        }
        // We can't tell, so it stays as it is: sending it again could say it twice.
        Err(_) => {}
    }
}

/// The same for those that waited when we began, or when we couldn't see what happens to them.
pub async fn settle(shared: Rc<Shared>, api: Api, session: String, ids: Vec<String>) {
    for id in ids {
        settle_one(&shared, &api, &session, &id).await;
    }
}

/// "Send" on a held message: it starts at once, or waits its turn if OpenCode works again by now.
pub async fn send(shared: &Rc<Shared>, id: &str, by: Instant) -> Did {
    let cx = &shared.cx;
    let (api, session) = {
        let state = shared.state();
        (state.api.clone(), state.current())
    };
    let Some(api) = api else {
        cx.hold(id);
        return gone();
    };
    let Some(session) = session else {
        cx.hold(id);
        return no(Why::NotNow, "Open the conversation that it was written in first.");
    };
    let message = match cx.claim(id, &session) {
        Ok(message) => message,
        Err(not_now) => return not_now,
    };
    match hand_over(shared, &api, &session, id, &message.send, Some(by)).await {
        Ok(()) => Did::Done,
        // OpenCode may have it all the same, so then it stays as one that waits.
        Err(refused) => {
            if !refused.unsure {
                cx.hold(id);
            }
            failed(refused)
        }
    }
}

/// A message as OpenCode's queue has it. With the bytes of its files, where they are small: a file
/// may be another by the time it goes out.
pub fn message(session: &str, id: &str, payload: &Value) -> Message {
    let (said, send) = (said(payload), body(id, payload).to_string());
    Message { conversation: session.to_owned(), said, send }
}

pub fn said(payload: &Value) -> Said {
    let text = payload["text"].as_str().unwrap_or_default().to_owned();
    Said { text, files: items::files(payload) }
}

/// The same as a prompt takes it. That refuses a field that it doesn't know.
fn body(id: &str, payload: &Value) -> Value {
    let only = |from: &Value, keys: &[&str]| {
        let kept = keys.iter().filter(|key| !from[**key].is_null());
        kept.map(|key| ((*key).to_owned(), from[*key].clone())).collect::<Map<_, _>>()
    };
    let each = |name: &str, keys: &[&str]| {
        let all = payload[name].as_array().into_iter().flatten();
        all.map(|one| Value::Object(only(one, keys))).collect::<Vec<_>>()
    };
    let files = payload["files"].as_array().into_iter().flatten().map(|file| {
        let mut taken = only(file, &["name", "mention"]);
        // The bytes that the queue has, before the file that they came from, unless they are too
        // many to keep and the file is there to be read again.
        let source = file["source"]["uri"].as_str().filter(|uri| uri.starts_with("file:"));
        let uri = match file["data"].as_str() {
            Some(data) if data.len() <= SMALL || source.is_none() => {
                let mime = file["mime"].as_str().unwrap_or("application/octet-stream");
                format!("data:{mime};base64,{data}")
            }
            _ => source.or(file["source"]["uri"].as_str()).unwrap_or_default().to_owned(),
        };
        taken.insert("uri".to_owned(), uri.into());
        Value::Object(taken)
    });
    let mut body = json!({
        "id": id,
        // At once when OpenCode is idle, and in its turn if it works again by then.
        "delivery": "queue",
        "text": payload["text"],
        "files": files.collect::<Vec<_>>(),
        "agents": each("agents", &["name", "mention"]),
        "skills": each("skills", &["id", "mention"]),
    });
    if !payload["metadata"].is_null() {
        body["metadata"] = payload["metadata"].clone();
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_queue_holds_as_bytes_goes_out_as_those_bytes() {
        let payload = json!({ "text": "look", "files": [
            { "data": "YQ==", "mime": "text/plain", "name": "a", "source": { "uri": "file:///a" } },
            { "mime": "image/png", "source": { "uri": "file:///b" } },
        ] });
        let body = body("msg_1", &payload);
        assert_eq!(body["files"][0], json!({ "uri": "data:text/plain;base64,YQ==", "name": "a" }));
        assert_eq!(body["files"][1], json!({ "uri": "file:///b" }));
        // Too large to keep: the file is named instead.
        let payload = json!({ "files": [
            { "data": "A".repeat(SMALL + 4), "source": { "uri": "file:///big" } },
        ] });
        assert_eq!(self::body("msg_2", &payload)["files"][0], json!({ "uri": "file:///big" }));
    }
}

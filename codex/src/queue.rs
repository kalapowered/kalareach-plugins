// SPDX-License-Identifier: Apache-2.0

//! What a person says, on its way to Codex, in its queue, and back out of it. At the desk the words
//! that waited go back to the box when somebody stops Codex. So here too nothing sends them until
//! the person says so: they are taken out of the queue, and `kr` keeps them.

use crate::shared::{Refused, Shared, written_at};
use kr_plugin::api::talk::{Said, Why};
use kr_plugin::api::{Did, Message, On};
use kr_plugin::{no, spawn};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::rc::Rc;

/// So many pages of its queue are read: one that never ends isn't one.
const PAGES: usize = 50;

const STARTING: &str = "Codex isn't ready yet. Look at the terminal.";

/// The conversation that a person's words go to.
pub fn conversation(shared: &Shared) -> Result<String, Did> {
    // Both from one look: what is said while the screen changes is for the one that comes.
    let state = shared.state();
    let thread = state.thread.as_ref().filter(|_| !state.switching());
    thread.map(|thread| thread.id.clone()).ok_or_else(|| no(Why::NotNow, STARTING))
}

/// Says something new. `input` is what Codex gets, and `said` what the row shows. If it surely
/// didn't get there, nothing is kept of it.
pub async fn say(shared: &Rc<Shared>, said: Said, input: Vec<Value>, now: bool) -> Did {
    let conversation = match conversation(shared) {
        Ok(conversation) => conversation,
        Err(not_yet) => return not_yet,
    };
    let (id, cx) = (shared.message_id(), &shared.cx);
    let message = Message { conversation, said, send: Value::from(input).to_string() };
    // Before Codex has it, as Codex may take it up before it replies.
    cx.queue(&id, message.clone());
    match hand_over(shared, &id, &message, now).await {
        Ok(()) => Did::Done,
        // A stop was first, and has kept it.
        Err(_) if cx.is_held(&id) => Did::Done,
        Err(refused) => {
            if !refused.unsure() {
                cx.forget(&id, "This wasn't sent.", true);
            }
            refused.did()
        }
    }
}

/// "Send" on a held message: it starts at once, or waits its turn if Codex works again by now.
pub async fn send(shared: &Rc<Shared>, id: &str) -> Did {
    let cx = &shared.cx;
    let claimed = conversation(shared).inspect_err(|_| cx.hold(id));
    let message = match claimed.and_then(|conversation| cx.claim(id, &conversation)) {
        Ok(message) => message,
        Err(not_now) => return not_now,
    };
    match hand_over(shared, id, &message, false).await {
        Ok(()) => Did::Done,
        Err(refused) => {
            // Codex may have it all the same, and then it stays as one that waits.
            if !refused.unsure() {
                cx.hold(id);
            }
            refused.did()
        }
    }
}

/// Gives Codex a message that `kr` keeps.
async fn hand_over(
    shared: &Rc<Shared>,
    id: &str,
    message: &Message,
    now: bool,
) -> Result<(), Refused> {
    shared.state().flying.insert(id.to_owned(), false);
    let went = match shared.cx.sending(id).await {
        true => give(shared, id, message, now).await,
        false => Err(Refused::Stopped),
    };
    let wanted = shared.state().flying.remove(id).unwrap_or_default();
    match &went {
        Err(Refused::Stopped) if shared.cx.shows_held() => shared.cx.hold(id),
        Ok(()) | Err(Refused::Unheard) if wanted => {
            let ids = vec![id.to_owned()];
            spawn(hold(shared.clone(), message.conversation.clone(), ids));
        }
        _ => {}
    }
    went
}

/// Starts a turn with this, or queues it behind the one that runs, or interrupts that one.
async fn give(shared: &Rc<Shared>, id: &str, message: &Message, now: bool) -> Result<(), Refused> {
    let input: Value = serde_json::from_str(&message.send).unwrap_or_default();
    let thread = &message.conversation;
    let on = On::Message { item: id.to_owned() };
    let params = json!({ "threadId": thread, "clientUserMessageId": id, "input": input });
    let turn = {
        let state = shared.state();
        let shown = state.thread.as_ref().filter(|shown| shown.id == *thread);
        // Another one came to the screen in this moment.
        shown.ok_or(Refused::Stopped)?.turn.clone()
    };
    let mut stopped = false;
    if let Some(turn) = turn {
        if !now {
            return shared.call(on, "thread/queue/add", params).await.map(drop);
        }
        let interrupt = json!({ "threadId": thread, "turnId": turn });
        shared.state().replacing = Some(turn);
        match shared.call(on.clone(), "turn/interrupt", interrupt).await {
            Err(Refused::Stopped) => {
                shared.state().replacing = None;
                return Err(Refused::Stopped);
            }
            // It may have finished in the meantime, and then there is nothing to interrupt.
            Err(_) => shared.state().replacing = None,
            Ok(_) => stopped = true,
        }
    }
    let started = match shared.call(on, "turn/start", params).await {
        Ok(started) => started,
        Err(refused) => {
            // The turn before is stopped, and nothing came in its place: so what waits is held.
            if stopped && !refused.unsure() && shared.cx.shows_held() {
                shared.state().replacing = None;
                spawn(hold(shared.clone(), thread.clone(), shared.cx.queued(thread)));
            }
            return Err(refused);
        }
    };
    shared.state().begun = started["turn"]["id"].as_str().map(str::to_owned);
    // It is what that turn is about.
    shared.cx.took(id);
    Ok(())
}

/// The messages of ours in Codex's queue, each with the id that it has there. None if they couldn't
/// all be read.
pub async fn listed(shared: &Shared, thread: &str) -> Option<Vec<(String, Value)>> {
    let mut queue = Vec::new();
    let mut params = json!({ "threadId": thread, "limit": 100 });
    for _ in 0..PAGES {
        let mut page = shared.read("thread/queue/list", params.clone()).await.ok()?;
        for one in page["data"].as_array_mut()?.iter_mut() {
            if let Some(message) = one["clientUserMessageId"].as_str().map(str::to_owned) {
                queue.push((message, one["id"].take()));
            }
        }
        let next = page["nextCursor"].take();
        if next.is_null() {
            return Some(queue);
        }
        params["cursor"] = next;
    }
    None
}

/// Takes what waits out of Codex's queue. Left there, Codex would run it after whatever turn came
/// next. `ids` are those that waited when the stop came. One is held only once Codex has surely
/// given it back: anything else it has, or will say that it has.
pub async fn hold(shared: Rc<Shared>, thread: String, mut ids: Vec<String>) {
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
    let Some(queue) = listed(&shared, &thread).await else { return };
    for id in ids {
        let Some((_, place)) = queue.iter().find(|(message, _)| *message == id) else { continue };
        let params = json!({ "threadId": thread, "queuedSubmissionId": place });
        let deleted = shared.read("thread/queue/delete", params).await;
        if deleted.is_ok_and(|reply| reply["deleted"] == true) {
            shared.cx.hold(&id);
        }
    }
}

/// The messages that wait and aren't being sent right now.
pub fn at_rest(shared: &Shared, thread: &str) -> Vec<String> {
    let mut all = shared.cx.queued(thread);
    all.retain(|id| !shared.state().flying.contains_key(id));
    all
}

/// Messages that were on their way when the main process before this one ended, or when `kr codex`
/// couldn't be reached. All of the conversation was read, from `oldest` on, and those of them that
/// Codex has said it took don't wait any more. `ours` were [`at_rest`] before its `queue` was read:
/// one of those that isn't in it either never got there, so it is the person's to send again.
pub fn settle(
    shared: &Rc<Shared>,
    thread: &str,
    ours: &[String],
    queue: &HashSet<String>,
    oldest: Option<u64>,
) {
    // An app from before shows a held message as one that waits, with no way to send it.
    if !shared.cx.shows_held() {
        return;
    }
    let mut waits = at_rest(shared, thread);
    waits.retain(|id| ours.contains(id));
    let (there, lost): (Vec<String>, Vec<String>) =
        waits.into_iter().partition(|id| queue.contains(id));
    for id in lost {
        let unread =
            oldest.is_some_and(|oldest| written_at(&id).is_none_or(|written| written < oldest));
        if !unread {
            shared.cx.hold(&id);
        }
    }
    // Codex takes up what waits as soon as a turn is done. Where none runs, somebody stopped the
    // last one while we were away, or looked at another conversation.
    let runs = shared.state().thread.as_ref().is_some_and(|thread| thread.turn.is_some());
    if !runs && !there.is_empty() {
        spawn(hold(shared.clone(), thread.to_owned(), there));
    }
}

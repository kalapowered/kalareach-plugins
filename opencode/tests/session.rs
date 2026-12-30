// SPDX-License-Identifier: Apache-2.0

//! OpenCode followed in the main process, with a server of the test's own.

mod server;

use kr_plugin::api::talk::{Answer, AskWhat, SessionState, What};
use kr_plugin::api::{Did, Phones, Stands, Taken, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};
use server::{Shared, URL};

/// OpenCode in front, with this server behind it.
fn follows(server: &Shared) -> Kr {
    let mut program = program("opencode");
    program.process.stand_in = true;
    let answers = server.clone();
    let kr = Kr::new(kr_opencode::plugin(), program);
    kr.on_http(move |http, body| answers.borrow_mut().answer(http, body)).start()
}

/// What the one in the terminal says.
fn up(kr: &mut Kr, up: &Value) {
    kr.stand_in_says(format!("{up}\n"));
}

/// Its first words, with `ses_1` on the screen.
fn joins(kr: &mut Kr) {
    let hello = json!({ "kind": "hello", "instance": "i1", "url": URL, "password": "front",
        "folder": "/w" });
    up(kr, &hello);
    up(kr, &json!({ "kind": "screen", "session": "ses_1" }));
    kr.pass(Duration::from_millis(500));
}

fn opened(server: &Shared) -> Kr {
    let mut kr = follows(server);
    kr.phones(Phones { look: true, show_held: true });
    joins(&mut kr);
    kr
}

fn event(kr: &mut Kr, kind: &str, mut data: Value) {
    if data["sessionID"].is_null() {
        data["sessionID"] = "ses_1".into();
    }
    kr.server_says(format!("data: {}\n\n", json!({ "type": kind, "data": data })));
}

/// OpenCode has this message in its queue, and says so.
fn enqueued(kr: &mut Kr, server: &Shared, body: &Value) {
    let item = json!({ "type": "user", "delivery": "queue", "payload": { "text": body["text"] } });
    let mut waits = item.clone();
    waits["id"] = body["id"].clone();
    server.borrow_mut().inbox.push(waits);
    event(kr, "session.inbox.enqueued", json!({ "inboxID": body["id"], "item": item }));
}

const PROMPT: &str = "POST /api/session/ses_1/prompt";

/// A message that waits in OpenCode's queue while it works, and its id.
fn waits(kr: &mut Kr, server: &Shared, text: &str) -> String {
    kr.say(text);
    let body = server.borrow_mut().take(PROMPT).remove(0);
    enqueued(kr, server, &body);
    body["id"].as_str().unwrap().to_owned()
}

fn stands(kr: &Kr, id: &str) -> Option<Stands> {
    kr.waits.iter().find(|one| one.item == id).map(|one| one.stands)
}

fn said(kr: &Kr) -> Vec<&str> {
    let text = kr.items.iter().filter_map(|(_, what)| match what {
        What::Said(said) => Some(said.text.as_str()),
        What::Wrote { text, .. } | What::Note { text, .. } => Some(text.as_str()),
        _ => None,
    });
    text.collect()
}

#[test]
fn a_message_goes_to_the_server_and_its_answer_comes_back() {
    let server = server::new();
    let mut kr = opened(&server);
    let say = kr.say("fix it");
    let body = server.borrow_mut().take(PROMPT).remove(0);
    assert_eq!((&body["text"], &body["delivery"]), (&json!("fix it"), &json!("queue")));
    assert!(matches!(kr.did(say), Some(Did::Done)));
    event(&mut kr, "session.execution.started", json!({}));
    assert!(matches!(kr.shows.state, Some(SessionState::Working { .. })));
    enqueued(&mut kr, &server, &body);
    event(&mut kr, "session.inbox.delivered", json!({ "inboxID": body["id"] }));
    assert!(kr.waits.is_empty());
    let part = |text: &str| json!({ "assistantMessageID": "msg_9", "ordinal": 0, "delta": text, "text": text });
    event(&mut kr, "session.text.delta", part("Done"));
    kr.pass(Duration::from_millis(200));
    assert!(matches!(&kr.items.last().unwrap().1, What::Wrote { writing: true, .. }));
    event(&mut kr, "session.text.ended", part("Done."));
    event(&mut kr, "session.execution.succeeded", json!({}));
    assert_eq!(said(&kr), ["fix it", "Done."]);
    assert!(matches!(kr.shows.state, Some(SessionState::Finished { failed: false, .. })));
    let reopens = kr.reopens.as_ref().unwrap();
    assert_eq!(reopens.args, ["--session", "ses_1"]);
}

#[test]
fn a_stop_takes_what_waits_out_of_the_queue_and_send_gives_it_back() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let id = waits(&mut kr, &server, "and the tests");
    assert_eq!(stands(&kr, &id), Some(Stands::Sent));
    let stop = kr.wish(Wish::Stop);
    assert_eq!(kr.has, [stop]);
    assert_eq!(server.borrow_mut().take("POST /api/session/ses_1/interrupt").len(), 1);
    assert!(matches!(kr.did(stop), Some(Did::Done)));
    // OpenCode may still take it until it says that the turn is over.
    assert_eq!(stands(&kr, &id), Some(Stands::Sent));
    event(&mut kr, "session.execution.interrupted", json!({}));
    assert_eq!(stands(&kr, &id), Some(Stands::Held));
    assert!(server.borrow().inbox.is_empty());
    let send = kr.send_held(&id);
    let again = server.borrow_mut().take(PROMPT).remove(0);
    assert_eq!((&again["id"], &again["text"]), (&json!(id), &json!("and the tests")));
    assert!(matches!(kr.did(send), Some(Did::Done)));
    assert_eq!(stands(&kr, &id), Some(Stands::Sent));
}

#[test]
fn a_message_that_nobody_can_find_is_neither_lost_nor_said_twice() {
    let server = server::new();
    let mut kr = opened(&server);
    server.borrow_mut().gone = true;
    let say = kr.say("nobody hears this");
    assert!(matches!(kr.did(say), Some(Did::No { .. })), "it surely didn't leave");
    assert!(kr.waits.is_empty());
    server.borrow_mut().gone = false;
    event(&mut kr, "session.execution.started", json!({}));
    let id = waits(&mut kr, &server, "second");
    // The main process ends, and OpenCode takes the message while nobody looks.
    server.borrow_mut().inbox.clear();
    let taken = json!({ "id": id, "type": "user", "text": "second", "time": { "created": 5 } });
    let messages = "/api/session/ses_1/message".to_owned();
    server.borrow_mut().has.insert(messages.clone(), json!([taken]));
    server.borrow_mut().has.insert(format!("{messages}/{id}"), taken);
    kr.restart();
    joins(&mut kr);
    assert_eq!(kr.waits.len(), 0);
    assert_eq!(said(&kr).iter().filter(|text| **text == "second").count(), 1);
    assert!(server.borrow_mut().take(PROMPT).is_empty());
}

#[test]
fn a_message_that_never_got_there_is_kept_for_the_person() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let id = waits(&mut kr, &server, "second");
    server.borrow_mut().inbox.clear();
    kr.restart();
    kr.phones(Phones { look: true, show_held: true });
    joins(&mut kr);
    assert_eq!(stands(&kr, &id), Some(Stands::Held));
}

#[test]
fn a_permission_is_answered_from_either_side() {
    let server = server::new();
    let mut kr = opened(&server);
    let asked =
        |id: &str| json!({ "id": id, "action": "bash", "resources": ["ls -la"], "save": ["ls *"] });
    event(&mut kr, "permission.asked", asked("per_1"));
    kr.pass(Duration::from_millis(400));
    assert_eq!(kr.asks.len(), 1);
    assert!(matches!(kr.asks[0].what, AskWhat::Permission { .. }));
    let ask = kr.asks[0].id.clone();
    kr.answer(&ask, Answer::Allow { always: None });
    let reply = "POST /api/session/ses_1/permission/per_1/reply";
    assert_eq!(server.borrow_mut().take(reply), [json!({ "decision": "once" })]);
    assert!(kr.asks.is_empty());
    assert!(matches!(kr.answered[0].1, Taken::Taken));
    event(&mut kr, "permission.asked", asked("per_2"));
    kr.pass(Duration::from_millis(400));
    event(&mut kr, "permission.replied", json!({ "requestID": "per_2", "reply": "reject" }));
    assert!(kr.asks.is_empty());
    assert_eq!(kr.unasked.len(), 1);
}

#[test]
fn quitting_goes_to_the_terminal_and_not_to_the_keyboard() {
    let server = server::new();
    let mut kr = opened(&server);
    let quit = kr.run("quit", None);
    assert_eq!(kr.told.last().unwrap(), b"{\"kind\":\"quit\"}\n");
    assert!(matches!(kr.did(quit), Some(Did::Done)));
    up(&mut kr, &json!({ "kind": "left" }));
    assert!(kr.reopens.is_none());
    assert!(kr.typed.is_empty());
}

#[test]
fn a_slow_start_says_so_and_can_be_stopped() {
    let mut kr = follows(&server::new());
    kr.stand_in_says("{\"kind\":\"starting\"}\n");
    assert_eq!(kr.shows.line.as_deref(), Some("OpenCode is starting"));
    // Words wait for it, but not for ever.
    let say = kr.say("hello");
    assert!(kr.did(say).is_none());
    let stop = kr.wish(Wish::Stop);
    assert_eq!(kr.has, [stop]);
    kr.pass(Duration::from_secs(21));
    assert!(matches!(kr.did(say), Some(Did::No { .. })));
}

#[test]
fn an_opencode_that_cannot_be_followed_gets_keys() {
    let mut kr = follows(&server::new());
    kr.stand_in_says("{\"kind\":\"plain\",\"other\":\"This OpenCode is too old.\"}\n");
    assert_eq!(said(&kr), ["This OpenCode is too old."]);
    let say = kr.say("hello");
    assert!(matches!(kr.did(say), Some(Did::No { .. })));
    let stop = kr.run("stop", None);
    assert!(matches!(kr.did(stop), Some(Did::Done)));
    assert_eq!(kr.all_typed(), "\x03");
    assert_eq!(kr.shows.ready, Some(true));
}

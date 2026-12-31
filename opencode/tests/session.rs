// SPDX-License-Identifier: Apache-2.0

//! OpenCode followed in the main process, with a server of the test's own.

mod server;

use kr_plugin::api::talk::{
    Answer, AskWhat, Does, QuestionReply, Ran, RunState, SessionState, What,
};
use kr_plugin::api::{Did, Phones, Stands, Taken, Wish};
use kr_plugin::buttons::START;
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::{Duration, now};
use serde_json::{Value, json};
use server::{Shared, URL};
use std::fmt::Write as _;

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
        "folder": "/w", "quits": true });
    up(kr, &hello);
    up(kr, &json!({ "kind": "screen", "session": "ses_1" }));
    kr.pass(Duration::from_millis(500));
}

fn opened(server: &Shared) -> Kr {
    let mut kr = follows(server);
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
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
    event(&mut kr, "session.text.ended", part("Done. Shall I push it?"));
    event(&mut kr, "session.execution.succeeded", json!({}));
    assert_eq!(said(&kr), ["fix it", "Done. Shall I push it?"]);
    assert_eq!(kr.shows.line.as_deref(), Some("Shall I push it?"), "the push asks it");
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
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    joins(&mut kr);
    assert_eq!(stands(&kr, &id), Some(Stands::Held));
}

#[test]
fn a_permission_is_answered_from_either_side() {
    let server = server::new();
    let mut kr = opened(&server);
    let page = "https://example.com/";
    let asked =
        |id: &str| json!({ "id": id, "action": "webfetch", "resources": [page], "save": [page] });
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
fn several_questions_show_each_with_its_answer() {
    let server = server::new();
    let mut kr = opened(&server);
    let field = |key: &str, title: &str| json!({ "key": key, "title": title, "type": "boolean" });
    // Their keys sort another way than they were asked.
    let fields = [field("z", "Tea?"), field("m", "Milk?"), field("a", "Sugar?")];
    let form = |id: &str| json!({ "form": { "id": id, "sessionID": "ses_1", "fields": fields } });
    let rows = |kr: &Kr| {
        let rows = kr.items.iter().filter_map(|(_, what)| match what {
            What::Asked { title, reply, .. } => Some((title.clone(), reply.clone())),
            _ => None,
        });
        rows.collect::<Vec<_>>()
    };
    let row = |title: &str, reply: &str| (title.to_owned(), Some(reply.to_owned()));
    event(&mut kr, "form.created", form("frm_1"));
    kr.pass(Duration::from_millis(400));
    assert_eq!(rows(&kr), [("Tea?".to_owned(), None)]);
    let reply = |question: &str, choice: &str| QuestionReply {
        question: question.to_owned(),
        choices: vec![choice.to_owned()],
        text: None,
    };
    let ask = kr.asks[0].id.clone();
    let replies = vec![reply("a", "false"), reply("z", "true")];
    kr.answer(&ask, Answer::Replies { replies });
    let sent = server.borrow_mut().take("POST /api/session/ses_1/form/frm_1/reply");
    assert_eq!(sent, [json!({ "answer": { "z": true, "a": false } })]);
    let first = [row("Tea?", "Yes"), row("Milk?", "Not answered"), row("Sugar?", "No")];
    assert_eq!(rows(&kr), first);
    // The same at the computer.
    event(&mut kr, "form.created", form("frm_2"));
    kr.pass(Duration::from_millis(400));
    let answer = json!({ "a": true, "m": false, "z": false });
    event(&mut kr, "form.replied", json!({ "id": "frm_2", "answer": answer }));
    let second = [row("Tea?", "No"), row("Milk?", "No"), row("Sugar?", "Yes")];
    assert_eq!(rows(&kr)[3..], second);
    event(&mut kr, "form.created", form("frm_3"));
    kr.pass(Duration::from_millis(400));
    event(&mut kr, "form.cancelled", json!({ "id": "frm_3" }));
    assert_eq!(rows(&kr)[6..], [row("Tea?", "Dismissed")]);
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
fn one_from_before_an_update_that_cannot_quit_is_not_asked_to() {
    let mut kr = follows(&server::new());
    let hello = json!({ "kind": "hello", "instance": "i1", "url": URL, "password": "front",
        "folder": "/w" });
    up(&mut kr, &hello);
    kr.pass(Duration::from_millis(500));
    assert!(!kr.shows.commands.iter().flatten().any(|command| command.id == "quit"));
    let quit = kr.say("/quit");
    assert!(matches!(kr.did(quit), Some(Did::No { .. })));
    assert!(kr.told.is_empty());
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
    kr.pass(Duration::from_millis(500));
    assert!(matches!(kr.did(stop), Some(Did::Done)));
    // Not Ctrl+C, which ends an OpenCode that does nothing.
    assert_eq!(kr.all_typed(), "\x1b\x1b");
    assert_eq!(kr.shows.ready, Some(true));
}

#[test]
fn a_stop_goes_on_where_an_update_of_kr_interrupted_it() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let id = waits(&mut kr, &server, "and the tests");
    kr.wish(Wish::Stop);
    assert_eq!(server.borrow_mut().take("POST /api/session/ses_1/interrupt").len(), 1);
    // OpenCode says that the turn is over while nobody listens.
    kr.restart();
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    joins(&mut kr);
    assert_eq!(stands(&kr, &id), Some(Stands::Held));
    assert!(server.borrow().inbox.is_empty());
    // The person sends it after all, and it stays sent over the next update.
    let send = kr.send_held(&id);
    assert!(matches!(kr.did(send), Some(Did::Done)));
    let body = server.borrow_mut().take(PROMPT).remove(0);
    enqueued(&mut kr, &server, &body);
    kr.restart();
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    joins(&mut kr);
    assert_eq!(stands(&kr, &id), Some(Stands::Sent));
}

#[test]
fn words_for_a_conversation_that_left_the_screen_go_nowhere() {
    let server = server::new();
    let other = json!({ "id": "ses_2", "title": "Another", "location": { "directory": "/w" } });
    server.borrow_mut().has.insert("/api/session/ses_2".to_owned(), other);
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    // This one waits until the turn is over, and the next one waits behind it.
    let compact = Wish::Say { text: "/compact".to_owned(), files: Vec::new(), now: true };
    let compact = kr.wish(compact);
    let say = kr.say("delete it");
    up(&mut kr, &json!({ "kind": "screen", "session": "ses_2" }));
    event(&mut kr, "session.execution.interrupted", json!({}));
    kr.pass(Duration::from_secs(1));
    assert!(matches!(kr.did(compact), Some(Did::No { .. })));
    assert!(matches!(kr.did(say), Some(Did::No { .. })));
    let asked = server.borrow().asked.clone();
    assert!(asked.iter().all(|(request, _)| request.ends_with("/interrupt")), "{asked:?}");
}

#[test]
fn a_stop_also_ends_what_waits_for_another_one() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let compact = Wish::Say { text: "/compact".to_owned(), files: Vec::new(), now: true };
    let compact = kr.wish(compact);
    kr.stop();
    event(&mut kr, "session.execution.interrupted", json!({}));
    kr.pass(Duration::from_secs(1));
    assert!(matches!(kr.did(compact), Some(Did::No { .. })));
    let asked = server.borrow().asked.clone();
    assert!(asked.iter().all(|(request, _)| request.ends_with("/interrupt")), "{asked:?}");
}

#[test]
fn a_stop_that_comes_late_still_stops() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    kr.stop_late();
    assert_eq!(server.borrow_mut().take("POST /api/session/ses_1/interrupt").len(), 1);
}

#[test]
fn an_esc_at_the_computer_leaves_what_was_queued_there() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let phone = waits(&mut kr, &server, "from the phone");
    let desk = "msg_2c8624ec7000abcdefghijklmn";
    enqueued(&mut kr, &server, &json!({ "id": desk, "text": "from the computer" }));
    event(&mut kr, "session.execution.interrupted", json!({}));
    assert_eq!(stands(&kr, &phone), Some(Stands::Held));
    assert_eq!(stands(&kr, desk), Some(Stands::Sent));
    assert_eq!(server.borrow().inbox.len(), 1);
    // A phone's Stop is for everything that waits.
    event(&mut kr, "session.execution.started", json!({}));
    kr.stop();
    event(&mut kr, "session.execution.interrupted", json!({}));
    assert_eq!(stands(&kr, desk), Some(Stands::Held));
    assert!(server.borrow().inbox.is_empty());
}

#[test]
fn a_message_with_a_large_file_is_held_whole_or_not_at_all() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let picture = "A".repeat(600 << 10);
    let id = "msg_2c8624ec7000abcdefghijklmn";
    let payload = json!({ "text": "look", "files": [
        { "data": picture, "mime": "image/png", "name": "a.png" },
    ] });
    let item = json!({ "type": "user", "delivery": "queue", "payload": payload });
    let mut waits = item.clone();
    waits["id"] = id.into();
    server.borrow_mut().inbox.push(waits);
    // An event has only the two ends of the picture.
    event(&mut kr, "session.inbox.enqueued", json!({ "inboxID": id, "item": item }));
    server.borrow_mut().fails.push("/api/session/ses_1/inbox");
    kr.stop();
    event(&mut kr, "session.execution.interrupted", json!({}));
    assert_eq!(server.borrow().inbox.len(), 1, "nobody else has the picture");
    server.borrow_mut().fails.clear();
    event(&mut kr, "session.execution.started", json!({}));
    kr.stop();
    event(&mut kr, "session.execution.interrupted", json!({}));
    assert_eq!(stands(&kr, id), Some(Stands::Held));
    kr.send_held(id);
    let sent = server.borrow_mut().take(PROMPT).remove(0);
    let uri = format!("data:image/png;base64,{picture}");
    assert!(sent["files"][0]["uri"] == uri.as_str(), "all of it");
}

#[test]
fn first_words_wait_for_the_conversation_of_the_command_line() {
    let server = server::new();
    let hello = json!({ "kind": "hello", "instance": "i1", "url": URL, "password": "front",
        "folder": "/w", "quits": true, "picks": true });
    let mut kr = follows(&server);
    up(&mut kr, &hello);
    kr.pass(Duration::from_secs(3));
    let say = kr.say("go on");
    assert!(server.borrow().asked.is_empty(), "nobody knows yet where they go");
    up(&mut kr, &json!({ "kind": "screen", "session": "ses_1" }));
    kr.pass(Duration::from_secs(1));
    assert_eq!(server.borrow_mut().take(PROMPT).len(), 1);
    assert!(matches!(kr.did(say), Some(Did::Done)));
    // One that isn't there any more never comes to the screen.
    let server = server::new();
    let mut kr = follows(&server);
    up(&mut kr, &hello);
    kr.pass(Duration::from_secs(3));
    kr.say("go on");
    kr.pass(Duration::from_secs(16));
    assert_eq!(server.borrow_mut().take("POST /api/session").len(), 1);
}

#[test]
fn a_new_conversation_asks_first_where_something_was_said() {
    /// What the one choice of "New conversation" says, or nothing where a tap starts one.
    fn asks(kr: &Kr) -> Option<&str> {
        let new = kr.shows.commands.iter().flatten().find(|button| button.id == "new");
        match &new.expect("the button").does {
            Does::Pick { choices, .. } => Some(&choices[0].detail),
            _ => None,
        }
    }
    let begun = |server: &Shared| server.borrow_mut().take("POST /api/session").len();
    let server = server::new();
    let listed = json!([{ "id": "ses_1", "title": "Fix it", "time": { "updated": 0 } }]);
    server.borrow_mut().has.insert("/api/session".to_owned(), listed);
    let mut kr = opened(&server);
    assert_eq!(asks(&kr), None);
    kr.run("new", None);
    assert_eq!(begun(&server), 1);
    let turn = |kr: &mut Kr| {
        event(kr, "session.execution.started", json!({}));
        let body = json!({ "id": "msg_1", "text": "fix it" });
        enqueued(kr, &server, &body);
        event(kr, "session.inbox.delivered", json!({ "inboxID": "msg_1" }));
        event(kr, "session.execution.succeeded", json!({}));
    };
    let mut kr = opened(&server);
    turn(&mut kr);
    assert_eq!(asks(&kr), Some("Resume brings this one back."));
    // A phone that still has the button of before.
    let old = kr.run("new", None);
    let Some(Did::No { text, .. }) = kr.did(old) else { panic!() };
    assert_eq!((text.as_str(), begun(&server)), ("Tap New conversation again.", 0));
    let summarised = "POST /api/session/ses_1/compact";
    let old = kr.run("compact", None);
    let Some(Did::No { text, .. }) = kr.did(old) else { panic!() };
    assert_eq!(text, "Tap Summarise again.");
    assert!(server.borrow_mut().take(summarised).is_empty());
    kr.run("compact", Some(START));
    assert_eq!(server.borrow_mut().take(summarised).len(), 1);
    kr.run("new", Some(START));
    assert_eq!(begun(&server), 1);
    // Words that somebody has typed say it well enough.
    let mut kr = opened(&server);
    turn(&mut kr);
    kr.say("/new");
    assert_eq!(begun(&server), 1);
    // OpenCode gives a conversation its name only later.
    server
        .borrow_mut()
        .has
        .insert("/api/session".to_owned(), json!([{ "id": "ses_1", "time": { "updated": 0 } }]));
    let mut kr = opened(&server);
    turn(&mut kr);
    assert_eq!(asks(&kr), Some("Resume doesn't list this one."));
}

#[test]
fn a_turn_that_goes_on_over_an_update_of_kr_never_looks_idle() {
    let server = server::new();
    let mut kr = opened(&server);
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
    event(&mut kr, "session.execution.started", json!({}));
    let active = "/api/session/active";
    server.borrow_mut().has.insert(active.to_owned(), json!({ "ses_1": {} }));
    // The server takes its time to say what it works on.
    let works = |kr: &Kr| matches!(kr.shows.state, Some(SessionState::Working { .. }));
    for fails in [&[active][..], &[active, "/api/permission/request"]] {
        server.borrow_mut().fails.extend(fails);
        kr.restart();
        joins(&mut kr);
        assert!(works(&kr), "{:?}", kr.shows.state);
        server.borrow_mut().fails.clear();
        kr.pass(Duration::from_secs(4));
        assert!(works(&kr), "{:?}", kr.shows.state);
    }
    // One that ended while nobody listened is over.
    server.borrow_mut().has.insert(active.to_owned(), json!({}));
    kr.restart();
    joins(&mut kr);
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
    // And one that ends before the server has said anything.
    event(&mut kr, "session.execution.started", json!({}));
    server.borrow_mut().fails.extend([active, "/api/permission/request"]);
    kr.restart();
    joins(&mut kr);
    assert!(works(&kr), "{:?}", kr.shows.state);
    event(&mut kr, "session.execution.succeeded", json!({}));
    assert!(matches!(kr.shows.state, Some(SessionState::Finished { .. })), "{:?}", kr.shows.state);
}

#[test]
fn a_question_that_could_not_be_read_is_read_again() {
    let server = server::new();
    let permission = json!([{ "id": "per_1", "sessionID": "ses_1", "action": "bash",
        "resources": ["ls -la"], "save": [] }]);
    server.borrow_mut().has.insert("/api/permission/request".to_owned(), permission);
    server.borrow_mut().fails.push("/api/permission/request");
    let mut kr = opened(&server);
    assert!(kr.asks.is_empty());
    server.borrow_mut().fails.clear();
    kr.pass(Duration::from_secs(4));
    assert_eq!(kr.asks.len(), 1);
}

#[test]
fn a_very_long_conversation_comes_with_its_newest_part() {
    let server = server::new();
    let calls = |message: usize| {
        let call = |number: usize| {
            json!({ "type": "tool", "id": format!("c{message}-{number}"), "name": "bash",
                "state": { "status": "completed", "input": { "command": "ls" }, "content": [] } })
        };
        (0..20).map(call).collect::<Vec<_>>()
    };
    let messages: Vec<Value> = (0..200)
        .rev()
        .map(
            |at| json!({ "id": format!("msg_{at:03}"), "type": "assistant", "content": calls(at) }),
        )
        .collect();
    server.borrow_mut().has.insert("/api/session/ses_1/message".to_owned(), json!(messages));
    let kr = opened(&server);
    assert!((500..1000).contains(&kr.items.len()), "{}", kr.items.len());
    assert!(kr.items.iter().any(|(id, _)| id.contains("c199-19")), "the newest");
    assert!(said(&kr).iter().any(|text| text.starts_with("Older messages")));
}

#[test]
fn a_dialog_of_the_server_never_gets_enter() {
    let permission = "
  ┃
  ┃  △ Permission required
  ┃  $ rm -r build
  ┃
  ┃   Allow once   Allow always   Reject
  ┃
  ┃  ctrl+f fullscreen  ⇆ select  enter confirm
  ┃";
    let server = server::new();
    server.borrow_mut().gone = true;
    let mut kr = follows(&server);
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    kr.change(|screen| (screen.full, screen.cursor_shown) = (true, false));
    kr.draw(permission);
    joins(&mut kr);
    assert!(kr.card.is_none(), "nobody knows yet what waits");
    server.borrow_mut().gone = false;
    kr.pass(Duration::from_secs(5));
    let card = kr.card.as_ref().expect("a way to dismiss it");
    assert!(card.only_back);
}

/// Screens of the real OpenCode 2.7.0. Behind each name stands what Enter took there, or "-" where
/// it isn't said which row that is, or "no list". A page has its name and its words instead.
const LISTS: &str = include_str!("lists.txt");

#[test]
fn a_list_shows_which_row_enter_takes() {
    let server = server::new();
    let mut kr = opened(&server);
    let mut seen = 0;
    for screen in LISTS.split("\n== ").map(|screen| screen.trim_start_matches("== ")) {
        let (head, rows) = screen.split_once('\n').expect("a screen under its name");
        let (name, takes) = head.split_once(": ").expect("what Enter takes");
        let cols = name.split(' ').nth(1).and_then(|cols| cols.parse().ok()).expect("its size");
        kr.change(|screen| {
            (screen.full, screen.cols, screen.lines) = (true, cols, 34);
            (screen.cursor, screen.cursor_shown) = ((0, 0), false);
        });
        kr.draw(rows);
        let card = kr.card.as_ref().unwrap_or_else(|| panic!("no card for {name}"));
        seen += 1;
        if let Some((page, says)) = takes.split_once(" page: ") {
            assert_eq!(card.page.as_deref(), Some(page), "{name}: {card:?}");
            assert_eq!(
                (card.says.join(" "), &card.keys[..]),
                (says.to_owned(), &["esc".to_owned()][..])
            );
            continue;
        }
        assert_eq!(card.page, None, "{name}");
        assert_eq!(card.only_back, takes == "-", "{name}: {card:?}");
        let marked: Vec<&String> = card.says.iter().filter(|row| row.starts_with("› ")).collect();
        match takes {
            "no list" => assert!(card.says.is_empty(), "{name}: {card:?}"),
            "-" => assert!(marked.is_empty(), "{name}: {card:?}"),
            takes => {
                let [marked] = marked.as_slice() else { panic!("{name}: {:#?}", card.says) };
                let marked = marked.trim_start_matches("› ").trim_start_matches("▪ ");
                assert!(marked.starts_with(takes), "{name}: {marked}");
                let others = card.says.iter().filter(|row| row.starts_with("  ")).count();
                assert_eq!((others + 1, card.rows.len()), (card.says.len(), card.says.len()));
                assert!(card.says[0].ends_with(" esc") && !card.says[0].contains("The Moon"));
            }
        }
    }
    assert!(seen >= 19, "{seen}");
    // The last one is a page, which stays while OpenCode works. A list doesn't.
    event(&mut kr, "session.execution.started", json!({}));
    let page = |kr: &Kr| kr.card.as_ref().and_then(|card| card.page.clone());
    assert_eq!(page(&kr).as_deref(), Some("Help"));
    let list = LISTS.split("\n== ").next().unwrap().split_once('\n').unwrap().1;
    kr.change(|screen| screen.cols = 100);
    kr.draw(list);
    assert!(kr.card.is_none(), "{:?}", kr.card);
    // What reads like a page in the conversation hides none, and is none.
    event(&mut kr, "session.execution.succeeded", json!({}));
    let said = format!("{:23}Usage{:46}esc", "", "");
    kr.draw(&list.replacen("\n\n\n", &format!("\n\n{said}\n"), 1));
    let card = kr.card.as_ref().expect("the list");
    assert!(card.page.is_none() && card.says[0].starts_with("  Connect"), "{card:?}");
}

#[test]
fn words_with_a_refusal_survive_an_update_of_kr() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let asked = json!({ "id": "per_1", "action": "bash", "resources": ["ls -la"], "save": [] });
    event(&mut kr, "permission.asked", asked);
    kr.pass(Duration::from_millis(400));
    let ask = kr.asks[0].id.clone();
    kr.answer(&ask, Answer::Deny { say: Some("use the other folder".to_owned()) });
    assert!(server.borrow_mut().take(PROMPT).is_empty(), "the turn isn't over");
    kr.restart();
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    joins(&mut kr);
    assert_eq!(kr.waits.len(), 1);
    assert_eq!(kr.waits[0].message.said.text, "use the other folder");
}

#[test]
fn words_with_a_refusal_that_got_nowhere_come_back() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let asked = json!({ "id": "per_1", "action": "bash", "resources": ["ls -la"], "save": [] });
    event(&mut kr, "permission.asked", asked);
    kr.pass(Duration::from_millis(400));
    let ask = kr.asks[0].id.clone();
    kr.answer(&ask, Answer::Deny { say: Some("use the other folder".to_owned()) });
    server.borrow_mut().gone = true;
    event(&mut kr, "session.execution.interrupted", json!({}));
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.waits.len(), 1);
    assert_eq!(kr.waits[0].message.said.text, "use the other folder");
    assert_eq!(kr.waits[0].stands, Stands::Held);
}

#[test]
fn a_model_that_is_picked_before_the_first_message_is_the_one_that_it_gets() {
    let server = server::new();
    let model = |id: &str| json!({ "providerID": "a", "id": id, "name": id, "enabled": true });
    let agent = |id: &str| json!({ "id": id, "mode": "primary" });
    server.borrow_mut().has.extend([
        ("/api/model".to_owned(), json!([model("m"), model("n")])),
        ("/api/agent".to_owned(), json!([agent("build"), agent("plan")])),
    ]);
    let mut kr = follows(&server);
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let hello = json!({ "kind": "hello", "instance": "i1", "url": URL, "password": "front",
        "folder": "/w", "quits": true });
    up(&mut kr, &hello);
    kr.pass(Duration::from_millis(500));
    let now = |kr: &Kr, id: &str| {
        let command = kr.shows.commands.iter().flatten().find(|command| command.id == id);
        match &command.expect("a button before the first message").does {
            Does::Pick { now, .. } => now.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((now(&kr, "model"), now(&kr, "agent")), (None, None));
    for (button, value) in [("model", "a/n"), ("agent", "plan")] {
        let picked = kr.run(button, Some(value));
        assert!(matches!(kr.did(picked), Some(Did::Done)));
        assert_eq!(now(&kr, button).as_deref(), Some(value));
    }
    kr.say("hello");
    kr.pass(Duration::from_millis(500));
    let begun = server.borrow_mut().take("POST /api/session");
    assert_eq!(begun.len(), 1);
    assert_eq!(begun[0]["model"], json!({ "providerID": "a", "id": "n" }));
    assert_eq!(begun[0]["agent"], "plan");
}

#[test]
fn a_phone_hears_that_plain_opencode_goes_on_after_a_fault_of_ours() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let call = json!({ "id": "c1", "name": "shell", "assistantMessageID": "m1" });
    event(&mut kr, "session.tool.input.started", call);
    let input =
        json!({ "id": "c1", "input": { "command": "sleep 60" }, "assistantMessageID": "m1" });
    event(&mut kr, "session.tool.called", input);
    assert!(matches!(kr.shows.state, Some(SessionState::Working { .. })));
    kr.plain_takes_over();
    kr.pass(Duration::from_secs(3));
    let words = "KalaReach can't show this conversation any more. OpenCode keeps running: go on in \
        Terminal.";
    let notes = kr
        .items
        .iter()
        .filter(|(_, what)| matches!(what, What::Note { text, bad: true } if text == words));
    assert_eq!(notes.count(), 1);
    // Nothing looks as if it still ran.
    let state = kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
    assert_eq!(kr.shows.line.as_deref(), Some(words), "the push says it");
    let ran = kr.items.iter().find_map(|(_, what)| match what {
        What::Ran(ran) => Some(ran.state),
        _ => None,
    });
    assert_eq!(ran, Some(RunState::Stopped));
}

fn row(text: &mut String, state: &str, kr: &Kr) {
    let mut buttons = kr.shows.commands.clone().unwrap();
    buttons.sort_by_key(|button| button.order);
    writeln!(text, "== {state}").unwrap();
    for button in buttons {
        writeln!(text, "{}", serde_json::to_string(&button).unwrap()).unwrap();
    }
}

/// The buttons in each state, held against rows.txt, so that a change of any of them shows there. The
/// demo of KalaReach's apps is made of that file. Run with `KR_BLESS=1` to write it again.
#[test]
fn offers_in_each_state_what_the_file_says() {
    let mut text = String::new();
    let server = server::new();
    let mut kr = follows(&server);
    let model = |id: &str, name: &str| json!({ "providerID": "opencode", "id": id, "name": name, "enabled": true });
    let agent = |id: &str| json!({ "id": id, "mode": "primary" });
    let command = |name: &str| json!({ "name": name, "description": name });
    let session = json!({ "id": "ses_1", "title": "Fix the build", "agent": "build",
        "model": { "providerID": "opencode", "id": "crux-alpha" }, "location": { "directory": "/w" },
        "time": { "updated": now() } });
    let earlier = json!({ "id": "ses_2", "title": "Write the notes",
        "time": { "updated": now() - 4 * 3_600_000 } });
    let commands = ["init", "review", "goal", "automation"].map(command);
    server.borrow_mut().has.extend([
        (
            "/api/model".to_owned(),
            json!([model("crux-alpha", "Crux-Alpha Free"), model("flint", "Flint 1.1 Free")]),
        ),
        ("/api/agent".to_owned(), json!([agent("build"), agent("plan")])),
        ("/api/command".to_owned(), json!(commands)),
        ("/api/session".to_owned(), json!([session, earlier])),
        ("/api/session/ses_1".to_owned(), session.clone()),
    ]);
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let hello = json!({ "kind": "hello", "instance": "i1", "url": URL, "password": "front",
        "folder": "/w", "quits": true });
    up(&mut kr, &hello);
    kr.pass(Duration::from_millis(500));
    row(&mut text, "new", &kr);
    up(&mut kr, &json!({ "kind": "screen", "session": "ses_1" }));
    kr.pass(Duration::from_millis(500));
    event(&mut kr, "session.execution.started", json!({}));
    enqueued(&mut kr, &server, &json!({ "id": "msg_1", "text": "Fix the build" }));
    event(&mut kr, "session.inbox.delivered", json!({ "inboxID": "msg_1" }));
    event(&mut kr, "session.execution.succeeded", json!({}));
    kr.pass(Duration::from_millis(500));
    row(&mut text, "rests", &kr);
    event(&mut kr, "session.execution.started", json!({}));
    kr.pass(Duration::from_millis(500));
    row(&mut text, "works", &kr);

    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rows.txt");
    if std::env::var_os("KR_BLESS").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(file).unwrap_or_default());
}

fn ran<'a>(kr: &'a Kr, id: &str) -> &'a Ran {
    match kr.items.iter().find(|(item, _)| item == id) {
        Some((_, What::Ran(ran))) => ran,
        other => panic!("{id}: {other:?}"),
    }
}

/// OpenCode 2.7 runs each subagent in the background, and puts its report into its own queue.
#[test]
fn a_subagent_shows_its_order_and_then_its_report() {
    let server = server::new();
    let mut kr = opened(&server);
    event(&mut kr, "session.execution.started", json!({}));
    let call = |more: Value| {
        let mut data = json!({ "assistantMessageID": "msg_9", "id": "call_1", "name": "subagent" });
        data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        data
    };
    let order = json!({ "description": "Review the shop", "prompt": "Find **Command exited with code 3**." });
    event(&mut kr, "session.tool.input.started", call(json!({})));
    event(&mut kr, "session.tool.called", call(json!({ "input": order })));
    let content = json!([{ "type": "text", "text": "The subagent is working in the background." }]);
    let about = json!({ "sessionID": "ses_2", "status": "running" });
    let done = json!({ "content": content, "metadata": about });
    event(&mut kr, "session.tool.success", call(done));
    let row = ran(&kr, "msg_9:call_1");
    assert_eq!(row.title, "Subagent: Review the shop");
    assert_eq!((row.output.as_str(), row.words), ("Find **Command exited with code 3**.", true));

    let text = "<background-result kind=\"subagent\" sessionID=\"ses_2\" state=\"completed\" \
        description=\"Review the shop\">\nThree orders wait.\n</background-result>";
    let about = json!({ "source": "subagent", "childID": "ses_2", "state": "completed" });
    let mut report = json!({ "text": text, "description": "Review the shop", "metadata": about });
    let item = json!({ "type": "synthetic", "payload": report });
    let before = kr.items.len();
    event(&mut kr, "session.inbox.enqueued", json!({ "inboxID": "msg_r", "item": item }));
    assert_eq!(kr.items.len(), before, "it comes where OpenCode takes it");
    event(&mut kr, "session.inbox.delivered", json!({ "inboxID": "msg_r" }));
    let row = ran(&kr, "msg_r");
    assert_eq!(row.title, "Subagent finished: Review the shop");
    assert_eq!((row.output.as_str(), row.words), ("Three orders wait.", true));

    // All of it, for an old row of which `kr` keeps little.
    report["id"] = "msg_r".into();
    report["type"] = "synthetic".into();
    server.borrow_mut().has.insert("/api/session/ses_1/message/msg_r".to_owned(), report);
    let wish = kr.wish(Wish::Output { item: "msg_r".to_owned() });
    let did = kr.did(wish);
    assert!(matches!(did, Some(Did::Text { text }) if text == "Three orders wait."), "{did:?}");
}

/// The same from the history, where `kr` began in the middle.
#[test]
fn a_report_that_came_before_kr_looked_is_there_too() {
    let server = server::new();
    let text = "<background-result kind=\"subagent\" sessionID=\"ses_2\" state=\"error\" \
        description=\"Review the shop\">\nNo model.\n</background-result>";
    let about = json!({ "source": "subagent", "childID": "ses_2", "state": "error" });
    let payload = json!({ "text": text, "description": "Review the shop", "metadata": about });
    let mut taken = payload.clone();
    (taken["id"], taken["type"]) = ("msg_5".into(), "synthetic".into());
    let first =
        json!({ "id": "msg_1", "type": "user", "text": "Start it", "time": { "created": 1 } });
    server.borrow_mut().has.insert("/api/session/ses_1/message".to_owned(), json!([taken, first]));
    let waits = json!({ "id": "msg_6", "type": "synthetic", "payload": payload });
    server.borrow_mut().inbox.push(waits);
    let mut kr = opened(&server);
    assert_eq!(ran(&kr, "msg_5").title, "Subagent failed: Review the shop");
    assert!(!kr.items.iter().any(|(id, _)| id == "msg_6"));
    event(&mut kr, "session.inbox.delivered", json!({ "inboxID": "msg_6" }));
    assert_eq!(ran(&kr, "msg_6").output, "No model.");
}

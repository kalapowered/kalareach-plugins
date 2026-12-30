// SPDX-License-Identifier: Apache-2.0

//! Codex followed in the main process. The test is `kr codex` with the server behind it.

use kr_plugin::api::talk::{Answer, AskWhat, DetailIs, FileRef, SessionState, What};
use kr_plugin::api::{Did, Phones, Stands, Taken, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};

/// The server and `kr codex` as far as the plugin sees them.
struct Codex {
    kr: Kr,
    /// How many lines of ours were read.
    read: usize,
}

const T: &str = "th-1";

impl Codex {
    fn new() -> Codex {
        let mut program = program("codex");
        program.process.stand_in = true;
        let kr = Kr::new(kr_codex::plugin(), program).start();
        let mut codex = Codex { kr, read: 0 };
        codex.kr.phones(Phones { look: true, show_held: true });
        codex
    }

    /// With this conversation on the screen, and nothing in it.
    fn opened() -> Codex {
        let mut codex = Codex::new();
        codex.hello(json!([]));
        codex.history(json!([]));
        codex
    }

    fn hello(&mut self, pending: Value) {
        let thread = json!({ "id": T, "settings": settings() });
        self.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
            "pending": pending }));
    }

    fn up(&mut self, up: Value) {
        self.kr.stand_in_says(format!("{up}\n"));
    }

    fn server(&mut self, method: &str, mut params: Value) {
        if params["threadId"].is_null() {
            params["threadId"] = T.into();
        }
        self.up(json!({ "kind": "server", "message": { "method": method, "params": params } }));
    }

    fn request(&mut self, id: u64, method: &str, params: Value) {
        let message = json!({ "id": id, "method": method, "params": params });
        self.up(json!({ "kind": "server", "message": message }));
    }

    /// What it was told since the last time.
    fn told(&mut self) -> Vec<Value> {
        let new = self.kr.told[self.read..].iter();
        let new = new.map(|line| serde_json::from_slice(line).unwrap()).collect();
        self.read = self.kr.told.len();
        new
    }

    /// The calls of this method since the last time, each as its id and its params.
    fn calls(&mut self, method: &str) -> Vec<(Value, Value)> {
        let calls = self.told().into_iter().filter(|down| down["kind"] == "call");
        let calls = calls.map(|mut down| down["message"].take());
        let calls = calls.filter(|message| message["method"] == method);
        calls.map(|mut message| (message["id"].take(), message["params"].take())).collect()
    }

    #[track_caller]
    fn call(&mut self, method: &str) -> (Value, Value) {
        let mut calls = self.calls(method);
        assert_eq!(calls.len(), 1, "{method}: {calls:?}");
        calls.remove(0)
    }

    fn reply(&mut self, id: &Value, result: Value) {
        self.up(json!({ "kind": "reply", "message": { "id": id, "result": result } }));
    }

    fn refuse(&mut self, id: &Value, why: &str) {
        let error = json!({ "code": -32600, "message": why });
        self.up(json!({ "kind": "reply", "message": { "id": id, "error": error } }));
    }

    /// Answers the look for the conversation's items with these, oldest first.
    #[track_caller]
    fn history(&mut self, items: Value) {
        let (id, _) = self.call("thread/items/list");
        let mut items: Vec<Value> = items.as_array().unwrap().clone();
        items.reverse();
        let empty = items.is_empty();
        self.reply(&id, json!({ "data": items, "nextCursor": null }));
        if empty {
            let (id, _) = self.call("thread/read");
            self.reply(&id, json!({ "thread": { "historyMode": "paginated" } }));
        }
    }

    fn starts(&mut self, turn: &str) {
        self.server("turn/started", json!({ "turn": { "id": turn } }));
    }

    fn ends(&mut self, turn: &str, status: &str) {
        self.server("turn/completed", json!({ "turn": { "id": turn, "status": status } }));
    }

    fn item(&mut self, method: &str, turn: &str, item: Value) {
        self.server(method, json!({ "turnId": turn, "item": item }));
    }

    /// Codex takes a message of ours.
    fn takes(&mut self, turn: &str, ours: &str, text: &str) {
        let content = json!([{ "type": "text", "text": text }]);
        let item = json!({ "type": "userMessage", "id": format!("u-{ours}"), "clientId": ours,
            "content": content });
        self.item("item/started", turn, item.clone());
        self.item("item/completed", turn, item);
    }

    fn stands(&self, id: &str) -> Option<Stands> {
        self.kr.waits.iter().find(|one| one.item == id).map(|one| one.stands)
    }

    fn said(&self) -> Vec<&str> {
        let text = self.kr.items.iter().filter_map(|(_, what)| match what {
            What::Said(said) => Some(said.text.as_str()),
            What::Wrote { text, .. } | What::Note { text, .. } => Some(text.as_str()),
            What::Asked { reply, .. } => Some(reply.as_deref().unwrap_or("…")),
            _ => None,
        });
        text.collect()
    }

    /// Says something while Codex works, and Codex has it in its queue. Gives its id.
    fn queued(&mut self, text: &str) -> String {
        self.kr.say(text);
        let (id, params) = self.call("thread/queue/add");
        self.reply(&id, json!({}));
        params["clientUserMessageId"].as_str().unwrap().to_owned()
    }
}

fn settings() -> Value {
    json!({ "cwd": "/w", "model": "gpt", "reasoningEffort": "high" })
}

fn text(params: &Value) -> &str {
    params["input"][0]["text"].as_str().unwrap()
}

fn runs(id: &str) -> Value {
    json!({ "type": "commandExecution", "id": id, "command": "/bin/bash -lc 'npm run dev'",
        "cwd": "/w", "status": "inProgress" })
}

#[test]
fn a_message_goes_to_codex_and_its_answer_comes_back() {
    let mut codex = Codex::opened();
    let say = codex.kr.say("fix it");
    let (id, params) = codex.call("turn/start");
    assert_eq!((text(&params), &params["threadId"]), ("fix it", &json!(T)));
    let ours = params["clientUserMessageId"].as_str().unwrap().to_owned();
    assert_eq!(codex.stands(&ours), Some(Stands::Sent));
    codex.reply(&id, json!({ "turn": { "id": "t1" } }));
    assert!(matches!(codex.kr.did(say), Some(Did::Done)));
    codex.starts("t1");
    assert!(matches!(codex.kr.shows.state, Some(SessionState::Working { .. })));
    codex.takes("t1", &ours, "fix it");
    assert!(codex.kr.waits.is_empty());
    codex.item("item/started", "t1", json!({ "type": "agentMessage", "id": "m1", "text": "" }));
    codex.server("item/agentMessage/delta", json!({ "itemId": "m1", "delta": "Do" }));
    codex.kr.pass(Duration::from_millis(200));
    assert!(matches!(&codex.kr.items.last().unwrap().1, What::Wrote { writing: true, .. }));
    codex.item(
        "item/completed",
        "t1",
        json!({ "type": "agentMessage", "id": "m1", "text": "Done." }),
    );
    codex.ends("t1", "completed");
    assert_eq!(codex.said(), ["fix it", "Done."]);
    assert!(matches!(codex.kr.shows.state, Some(SessionState::Finished { failed: false, .. })));
    assert_eq!(codex.kr.shows.line.as_deref(), Some("Done."));
    assert_eq!(codex.kr.reopens.as_ref().unwrap().args, ["resume", T]);
    codex.kr.until("its files were asked for", |kr| kr.made.len() == 1);
    assert!(codex.kr.made[0].reply.starts_with("Done."));
}

#[test]
fn a_stop_takes_what_waits_out_of_the_queue_and_send_gives_it_back() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let ours = codex.queued("and the tests");
    assert_eq!(codex.stands(&ours), Some(Stands::Sent));
    let stop = codex.kr.wish(Wish::Stop);
    assert_eq!(codex.kr.has, [stop]);
    let (id, params) = codex.call("turn/interrupt");
    assert_eq!(params, json!({ "threadId": T, "turnId": "t1" }));
    codex.reply(&id, json!({}));
    assert!(matches!(codex.kr.did(stop), Some(Did::Done)));
    // Codex may still take it until it says that the turn is over.
    assert_eq!(codex.stands(&ours), Some(Stands::Sent));
    codex.ends("t1", "interrupted");
    // Behind a first page that has only others'.
    let (id, _) = codex.call("thread/queue/list");
    codex.reply(&id, json!({ "data": [{ "id": "q0" }], "nextCursor": "2" }));
    let (id, params) = codex.call("thread/queue/list");
    assert_eq!(params["cursor"], "2");
    let entry = json!({ "id": "q1", "clientUserMessageId": ours });
    codex.reply(&id, json!({ "data": [entry], "nextCursor": null }));
    let (id, params) = codex.call("thread/queue/delete");
    assert_eq!(params["queuedSubmissionId"], "q1");
    assert_eq!(codex.stands(&ours), Some(Stands::Sent), "only once it is surely out");
    codex.reply(&id, json!({ "deleted": true }));
    assert_eq!(codex.stands(&ours), Some(Stands::Held));
    let send = codex.kr.send_held(&ours);
    let (id, params) = codex.call("turn/start");
    assert_eq!((text(&params), &params["clientUserMessageId"]), ("and the tests", &json!(ours)));
    codex.reply(&id, json!({ "turn": { "id": "t2" } }));
    assert!(matches!(codex.kr.did(send), Some(Did::Done)));
    assert!(codex.stands(&ours).is_none());
}

#[test]
fn a_message_that_codex_took_as_the_stop_came_isn_t_held() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let ours = codex.queued("next");
    codex.ends("t1", "interrupted");
    let (id, _) = codex.call("thread/queue/list");
    // Not there any more: Codex has begun with it, and says so only now.
    codex.reply(&id, json!({ "data": [], "nextCursor": null }));
    assert_eq!(codex.stands(&ours), Some(Stands::Sent));
    codex.starts("t2");
    codex.takes("t2", &ours, "next");
    assert!(codex.stands(&ours).is_none());
    assert_eq!(codex.said().iter().filter(|text| **text == "next").count(), 1);
}

#[test]
fn a_message_that_was_on_its_way_at_a_stop_comes_out_too() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let say = codex.kr.say("one more");
    let (add, params) = codex.call("thread/queue/add");
    let ours = params["clientUserMessageId"].as_str().unwrap().to_owned();
    codex.ends("t1", "interrupted");
    assert!(codex.calls("thread/queue/list").is_empty(), "it isn't there yet");
    codex.reply(&add, json!({}));
    assert!(matches!(codex.kr.did(say), Some(Did::Done)));
    let (id, _) = codex.call("thread/queue/list");
    let entry = json!({ "id": "q1", "clientUserMessageId": ours });
    codex.reply(&id, json!({ "data": [entry], "nextCursor": null }));
    let (id, _) = codex.call("thread/queue/delete");
    codex.reply(&id, json!({ "deleted": true }));
    assert_eq!(codex.stands(&ours), Some(Stands::Held));
}

#[test]
fn a_message_that_codex_refuses_or_never_answers() {
    let mut codex = Codex::opened();
    let refused = codex.kr.say("one");
    let (id, _) = codex.call("turn/start");
    codex.refuse(&id, "no");
    assert!(matches!(codex.kr.did(refused), Some(Did::No { .. })));
    assert!(codex.kr.waits.is_empty());
    let unheard = codex.kr.say("two");
    let (_, params) = codex.call("turn/start");
    let ours = params["clientUserMessageId"].as_str().unwrap().to_owned();
    codex.kr.pass(Duration::from_secs(16));
    assert!(matches!(codex.kr.did(unheard), Some(Did::Unsure { .. })));
    assert_eq!(codex.stands(&ours), Some(Stands::Sent), "Codex may have it");
}

#[test]
fn after_a_restart_each_message_is_where_it_got_to() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let taken = codex.queued("taken");
    let waits = codex.queued("waits");
    let lost = codex.queued("lost");
    codex.kr.restart();
    codex.kr.phones(Phones { look: true, show_held: true });
    codex.hello(json!([]));
    let (id, _) = codex.call("thread/queue/list");
    let entry = json!({ "id": "q1", "clientUserMessageId": waits });
    codex.reply(&id, json!({ "data": [entry], "nextCursor": null }));
    let item = json!({ "type": "userMessage", "id": "u1", "clientId": taken,
        "content": [{ "type": "text", "text": "taken" }] });
    codex.history(json!([{ "turnId": "t1", "startedAtMs": 1, "item": item }]));
    codex.kr.pass(Duration::from_secs(6));
    assert_eq!(codex.stands(&taken), None);
    assert_eq!(codex.stands(&waits), Some(Stands::Sent));
    assert_eq!(codex.stands(&lost), Some(Stands::Held));
    assert!(codex.calls("turn/start").is_empty());
}

#[test]
fn a_queue_that_can_t_be_read_holds_nothing() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let ours = codex.queued("later");
    codex.kr.restart();
    codex.hello(json!([]));
    let (id, _) = codex.call("thread/queue/list");
    codex.refuse(&id, "not now");
    codex.history(json!([]));
    assert_eq!(codex.stands(&ours), Some(Stands::Sent));
}

#[test]
fn a_permission_is_answered_from_either_side() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    codex.item("item/started", "t1", runs("c1"));
    let params = json!({ "threadId": T, "turnId": "t1", "itemId": "c1",
        "command": "/bin/bash -lc 'npm run dev'", "cwd": "/w" });
    let method = "item/commandExecution/requestApproval";
    codex.request(7, method, params.clone());
    assert!(matches!(&codex.kr.asks[0].what, AskWhat::Permission { .. }));
    let ask = codex.kr.asks[0].id.clone();
    assert_eq!(ask, "codex-i1-7");
    codex.told();
    codex.kr.answer(&ask, Answer::Allow { always: None });
    let answer = codex.told().remove(0);
    assert_eq!((&answer["kind"], &answer["id"]), (&json!("answer"), &json!(7)));
    assert_eq!(answer["result"]["decision"], "accept");
    assert!(codex.kr.answered.is_empty(), "Codex hasn't said that it has it");
    codex.up(json!({ "kind": "answered", "id": 7, "here": false, "result": answer["result"] }));
    assert!(matches!(codex.kr.answered[0].1, Taken::Taken));
    // The desk is sooner with the next one.
    codex.request(8, method, params.clone());
    codex.up(json!({ "kind": "answered", "id": 8, "here": true,
        "result": { "decision": "accept" } }));
    assert!(codex.kr.asks.is_empty());
    assert_eq!(codex.kr.unasked.len(), 1);
    // And one that Codex takes back.
    codex.request(9, method, params);
    codex.server("serverRequest/resolved", json!({ "requestId": 9 }));
    assert!(codex.kr.asks.is_empty());
    let rows: Vec<_> = codex.said();
    assert_eq!(rows, ["No answer needed"], "each run has one row");
}

#[test]
fn a_plan_is_asked_about_whole_and_shows_once() {
    let mut codex = Codex::new();
    let mut settings = settings();
    settings["collaborationMode"] = json!({ "mode": "plan" });
    let thread = json!({ "id": T, "settings": settings });
    codex.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
        "pending": [] }));
    codex.history(json!([]));
    codex.starts("t1");
    let plan = "1. Look\n2. Finish";
    codex.item("item/completed", "t1", json!({ "type": "plan", "id": "p1", "text": plan }));
    codex.ends("t1", "completed");
    let AskWhat::Permission { detail, detail_is, .. } = &codex.kr.asks[0].what else { panic!() };
    assert_eq!((detail.as_str(), *detail_is), (plan, DetailIs::Text));
    let asked = codex.kr.items.iter().find_map(|(_, what)| match what {
        What::Asked { title, detail, .. } => Some((title.as_str(), detail.as_str())),
        _ => None,
    });
    assert_eq!(asked, Some(("Implement this plan", "")), "the plan stands above it");
}

#[test]
fn an_answer_that_the_desk_was_sooner_with_is_told_to_the_phone() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let params = json!({ "threadId": T, "turnId": "t1", "itemId": "c1", "command": "ls",
        "cwd": "/w" });
    codex.request(7, "item/commandExecution/requestApproval", params);
    let ask = codex.kr.asks[0].id.clone();
    codex.kr.answer(&ask, Answer::Deny { say: None });
    codex.up(json!({ "kind": "answered", "id": 7, "here": true,
        "result": { "decision": "accept" } }));
    assert!(matches!(&codex.kr.answered[0].1, Taken::Refused { .. }));
}

#[test]
fn what_nobody_of_ours_can_answer_is_a_card_with_the_screen() {
    let mut codex = Codex::opened();
    codex.kr.change(|screen| screen.cursor_shown = false);
    codex
        .kr
        .draw("\n  Trust this folder?\n\n› 1. Yes, continue\n  2. No, quit\n\n  enter to confirm");
    codex.kr.change(|screen| screen.cursor_shown = false);
    let card = codex.kr.card.clone().expect("a card");
    assert!(["1", "2", "esc"].iter().all(|key| card.keys.iter().any(|one| one == key)));
    codex.kr.draw("› Ask Codex to do anything\n\n  gpt high · /w");
    codex.kr.change(|screen| screen.cursor_shown = true);
    assert!(codex.kr.card.is_none());
}

#[test]
fn a_dev_server_s_address_is_told_once_and_whole() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    codex.item("item/started", "t1", runs("c1"));
    let output = "item/commandExecution/outputDelta";
    codex.server(output, json!({ "itemId": "c1", "delta": "Local: http://localhost:51" }));
    codex.kr.pass(Duration::from_millis(200));
    assert!(codex.kr.links.is_empty(), "more of it may come");
    codex.server(output, json!({ "itemId": "c1", "delta": "73/\n" }));
    codex.kr.pass(Duration::from_millis(200));
    codex.server(output, json!({ "itemId": "c1", "delta": "http://localhost:5173/\n" }));
    codex.kr.pass(Duration::from_millis(200));
    assert_eq!(codex.kr.links, ["http://localhost:5173/"]);
    codex.ends("t1", "completed");
    assert!(codex.kr.shows.commands.as_ref().unwrap().iter().any(|b| b.id == "stop-background"));
}

#[test]
fn what_is_said_while_the_screen_changes_is_for_the_one_that_comes() {
    let mut codex = Codex::opened();
    let new = codex.kr.run("new", None);
    assert_eq!(codex.told().last().unwrap()["kind"], "restart");
    assert!(matches!(codex.kr.did(new), Some(Did::Done)));
    let say = codex.kr.say("first words");
    assert!(codex.calls("turn/start").is_empty());
    codex.up(json!({ "kind": "thread", "thread": { "id": "th-2", "settings": settings() } }));
    codex.kr.pass(Duration::from_millis(200));
    let start = codex.call("turn/start").1;
    assert_eq!(start["threadId"], "th-2");
    assert!(codex.kr.did(say).is_none());
}

#[test]
fn files_go_by_their_paths_and_pictures_as_pictures() {
    let mut codex = Codex::opened();
    let file = |path: &str| FileRef { path: path.into(), ..FileRef::default() };
    let files = vec![file("/x/a.png"), file("/x/b.log")];
    codex.kr.wish(Wish::Say { text: "see [b.log]".into(), files, now: false });
    let (_, params) = codex.call("turn/start");
    assert_eq!(text(&params), "see /x/b.log");
    assert_eq!(params["input"][1], json!({ "type": "localImage", "path": "/x/a.png" }));
}

#[test]
fn the_files_of_a_conversation_that_is_opened_again_stand_below_their_turns() {
    let mut codex = Codex::new();
    codex.kr.made_files = vec!["/w/chart.png".to_owned()];
    codex.hello(json!([]));
    let wrote = |turn: &str, id: &str, at: u64| {
        let item = json!({ "type": "agentMessage", "id": id, "text": "chart.png" });
        json!({ "turnId": turn, "startedAtMs": at, "completedAtMs": at + 1, "item": item })
    };
    codex.history(json!([wrote("t1", "m1", 1000), wrote("t2", "m2", 9000)]));
    codex.kr.until("the history is in", |kr| kr.items.len() > 2);
    let ids: Vec<_> = codex.kr.items.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["m1", "m2", "made-t2-0"], "only at the last turn that names it");
}

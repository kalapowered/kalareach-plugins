// SPDX-License-Identifier: Apache-2.0

//! Codex followed in the main process. The test is `kr codex` with the server behind it.

use kr_plugin::api::talk::{
    Answer, AskWhat, DetailIs, Does, FileRef, QuestionReply, RunState, SessionState, What,
};
use kr_plugin::api::{Did, Over, Phones, Shown, Stands, Taken, Want, Wish};
use kr_plugin::buttons::START;
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::{Duration, now};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// The server and `kr codex` as far as the plugin sees them.
struct Codex {
    kr: Kr,
    /// How many lines of ours were read.
    read: usize,
}

const T: &str = "th-1";
const PLAN: &str = "1. Look\n2. Finish";

impl Codex {
    fn new() -> Codex {
        let mut program = program("codex");
        program.process.stand_in = true;
        let kr = Kr::new(kr_codex::plugin(), program).start();
        let mut codex = Codex { kr, read: 0 };
        codex.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
        codex
    }

    /// With this conversation on the screen, and nothing in it.
    fn opened() -> Codex {
        let mut codex = Codex::new();
        codex.hello(json!([]));
        codex.history(json!([]));
        codex
    }

    /// In plan mode, with a plan that waits for a yes.
    fn planned() -> Codex {
        let mut codex = Codex::new();
        let mut settings = settings();
        settings["collaborationMode"] = json!({ "mode": "plan" });
        let thread = json!({ "id": T, "settings": settings });
        codex.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
            "pending": [] }));
        codex.history(json!([]));
        codex.starts("t1");
        codex.item("item/completed", "t1", json!({ "type": "plan", "id": "p1", "text": PLAN }));
        codex.ends("t1", "completed");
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

    /// Answers the look for what there is to pick from, with these conversations.
    #[track_caller]
    fn lists(&mut self, threads: Value) {
        for (method, data) in
            [("model/list", json!([])), ("skills/list", json!([])), ("thread/list", threads)]
        {
            let (id, _) = self.call(method);
            self.reply(&id, json!({ "data": data }));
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
        json!({ "type": "agentMessage", "id": "m1", "text": "Done: [a.py](/w/a.py). Shall I push it?" }),
    );
    codex.ends("t1", "completed");
    assert_eq!(codex.said(), ["fix it", "Done: [a.py](/w/a.py). Shall I push it?"]);
    assert!(matches!(codex.kr.shows.state, Some(SessionState::Finished { failed: false, .. })));
    assert_eq!(codex.kr.shows.line.as_deref(), Some("Shall I push it?"), "the push asks it");
    assert_eq!(codex.kr.reopens.as_ref().unwrap().args, ["resume", T]);
    codex.kr.until("its files were asked for", |kr| kr.made.len() == 1);
    assert!(codex.kr.made[0].reply.starts_with("Done: [a.py]"));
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
    codex.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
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
fn what_waits_after_a_stop_that_nobody_saw_is_held() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let ours = codex.queued("later");
    // The turn is stopped while the main process is away.
    codex.kr.restart();
    codex.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    codex.hello(json!([]));
    let entry = json!({ "id": "q1", "clientUserMessageId": ours });
    let queue = json!({ "data": [entry], "nextCursor": null });
    let (id, _) = codex.call("thread/queue/list");
    codex.reply(&id, queue.clone());
    codex.history(json!([]));
    let (id, _) = codex.call("thread/queue/list");
    codex.reply(&id, queue);
    let (id, params) = codex.call("thread/queue/delete");
    assert_eq!(params["queuedSubmissionId"], "q1");
    codex.reply(&id, json!({ "deleted": true }));
    assert_eq!(codex.stands(&ours), Some(Stands::Held));
}

#[test]
fn a_message_that_is_sent_while_the_queue_is_read_isn_t_held() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let first = codex.queued("first");
    codex.kr.stand_in_leaves();
    codex.kr.pass(Duration::from_secs(2));
    let thread = json!({ "id": T, "turn": "t1", "settings": settings() });
    codex.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
        "pending": [] }));
    let (id, _) = codex.call("thread/queue/list");
    let entry = json!({ "id": "q1", "clientUserMessageId": first });
    codex.reply(&id, json!({ "data": [entry], "nextCursor": null }));
    let (history, _) = codex.call("thread/items/list");
    let second = codex.queued("second");
    let item = json!({ "type": "agentMessage", "id": "m1", "text": "hello" });
    let items = json!([{ "turnId": "t1", "startedAtMs": 1, "item": item }]);
    codex.reply(&history, json!({ "data": items, "nextCursor": null }));
    codex.kr.pass(Duration::from_secs(6));
    assert_eq!(codex.stands(&first), Some(Stands::Sent));
    assert_eq!(codex.stands(&second), Some(Stands::Sent));
}

#[test]
fn a_wish_whose_time_is_over_starts_nothing() {
    let mut codex = Codex::opened();
    codex.kr.say("one");
    let (first, _) = codex.call("turn/start");
    let init = codex.kr.run("init", None);
    codex.kr.pass(Duration::from_secs(6));
    codex.reply(&first, json!({ "turn": { "id": "t1" } }));
    codex.kr.pass(Duration::from_secs(1));
    let told = codex.told();
    assert!(told.iter().all(|down| down["message"]["method"] != "turn/start"), "{told:?}");
    assert!(!matches!(codex.kr.did(init), Some(Did::Done)));
}

#[test]
fn words_go_to_the_conversation_that_the_person_saw() {
    let mut codex = Codex::opened();
    codex.kr.say("one");
    let (first, _) = codex.call("turn/start");
    let second = codex.kr.say("two");
    // Somebody at the desk opens another one meanwhile.
    codex.up(json!({ "kind": "thread", "thread": { "id": "th-2", "settings": settings() } }));
    codex.reply(&first, json!({ "turn": { "id": "t1" } }));
    codex.kr.pass(Duration::from_secs(1));
    assert!(codex.calls("turn/start").is_empty());
    let Some(Did::No { text, .. }) = codex.kr.did(second) else { panic!() };
    assert!(text.contains("another conversation"), "{text}");
}

#[test]
fn words_with_a_late_no_go_nowhere() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let params = json!({ "threadId": T, "turnId": "t1", "itemId": "c1", "command": "ls",
        "cwd": "/w" });
    codex.request(7, "item/commandExecution/requestApproval", params);
    assert_eq!(codex.kr.asks[0].folder.as_deref(), Some("/w"));
    let ask = codex.kr.asks[0].id.clone();
    codex.kr.answer(&ask, Answer::Deny { say: Some("use the other folder".to_owned()) });
    codex.kr.pass(Duration::from_secs(8));
    codex.told();
    codex.up(json!({ "kind": "answered", "id": 7, "here": false,
        "result": { "decision": "decline" } }));
    codex.kr.pass(Duration::from_secs(1));
    assert!(codex.told().is_empty(), "Codex may be at something else by now");
    let unsaid = codex.said().into_iter().any(|text| text.ends_with(": use the other folder"));
    assert!(unsaid, "{:?}", codex.said());
}

#[test]
fn a_plan_from_before_a_restart_is_asked_about_when_its_turn_ends() {
    let plans = || {
        let mut settings = settings();
        settings["collaborationMode"] = json!({ "mode": "plan" });
        json!({ "id": T, "turn": "t1", "settings": settings })
    };
    let mut codex = Codex::new();
    let hello = json!({ "kind": "hello", "instance": "i1", "thread": plans(), "quits": true,
        "pending": [] });
    codex.up(hello.clone());
    codex.history(json!([]));
    let plan = json!({ "type": "plan", "id": "p1", "text": PLAN });
    codex.item("item/completed", "t1", plan.clone());
    codex.kr.restart();
    codex.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    codex.up(hello);
    codex.history(json!([{ "turnId": "t1", "startedAtMs": 1, "item": plan }]));
    assert!(codex.kr.asks.is_empty(), "the turn goes on");
    codex.ends("t1", "completed");
    let AskWhat::Permission { detail, .. } = &codex.kr.asks[0].what else { panic!() };
    assert_eq!(detail, PLAN);
}

#[test]
fn a_plan_is_carried_out_only_where_it_was_made() {
    let mut codex = Codex::planned();
    let ask = codex.kr.asks[0].id.clone();
    codex.told();
    codex.kr.answer(&ask, Answer::Allow { always: None });
    assert_eq!(codex.told().last().unwrap()["kind"], "restart");
    let again = |id: &str| {
        let mut settings = settings();
        settings["collaborationMode"] = json!({ "mode": "plan" });
        json!({ "kind": "thread", "thread": { "id": id, "settings": settings } })
    };
    codex.up(again(T));
    codex.kr.pass(Duration::from_millis(300));
    let (id, _) = codex.call("thread/settings/update");
    codex.up(again("th-2"));
    codex.reply(&id, json!({}));
    codex.kr.pass(Duration::from_secs(1));
    let told = codex.told();
    assert!(told.iter().all(|down| down["message"]["method"] != "turn/start"), "{told:?}");
}

#[test]
fn a_long_history_of_many_files_comes_in_as_far_as_it_fits() {
    let mut codex = Codex::new();
    codex.hello(json!([]));
    let change = |file: usize| {
        json!({ "path": format!("/w/{file}.txt"), "kind": { "type": "add" },
        "diff": "hello\n" })
    };
    let changes: Vec<Value> = (0..30).map(change).collect();
    let entry = |id: usize| {
        let item = json!({ "type": "fileChange", "id": format!("f{id}"), "status": "completed",
            "changes": changes });
        json!({ "turnId": "t1", "startedAtMs": id, "item": item })
    };
    codex.history((0..100).map(entry).collect());
    codex.kr.until("the history is in", |kr| kr.items.iter().any(|(id, _)| id == "f99/29"));
    let rows = codex.kr.items.iter().filter(|(id, _)| id.starts_with('f')).count();
    assert_eq!(rows, 26 * 30, "`kr` takes no more than 1,024 things at once");
    assert!(codex.said().iter().any(|text| text.starts_with("Older messages")));
}

/// Lines with their numbers, more than a row carries.
fn long(what: &str) -> String {
    (0..200).map(|number| format!("{what} {number}\n")).collect()
}

/// An item of each kind that has an output, each with a long one, and the row that shows it.
fn with_long_outputs(end: &str) -> [(Value, String, String); 4] {
    let (ran, gone) = (long("ran"), long("gone"));
    let deletes = |number: usize| {
        json!({ "path": format!("/w/{number}.txt"), "kind": { "type": "delete" },
            "diff": if number == 1 { &gone } else { "short\n" } })
    };
    let (command, files) = (format!("c{end}"), format!("f{end}"));
    let (tool, bad) = (format!("m{end}"), format!("n{end}"));
    let given = [long("first"), long("second")];
    let parts = given.each_ref().map(|text| json!({ "type": "text", "text": text }));
    [
        (
            json!({ "type": "commandExecution", "id": command, "command": "make", "cwd": "/w",
                "status": "completed", "exitCode": 0, "aggregatedOutput": ran }),
            command,
            ran,
        ),
        (
            json!({ "type": "fileChange", "id": files, "status": "completed",
                "changes": [deletes(0), deletes(1)] }),
            format!("{files}/1"),
            gone,
        ),
        (
            json!({ "type": "mcpToolCall", "id": tool, "server": "docs", "tool": "search",
                "status": "completed", "result": { "content": parts } }),
            tool,
            given.join("\n"),
        ),
        (
            json!({ "type": "mcpToolCall", "id": bad, "server": "docs", "tool": "search",
                "status": "failed", "error": { "message": long("wrong") } }),
            bad,
            long("wrong"),
        ),
    ]
}

/// What "Show all" of this row gives.
fn all_of(kr: &mut Kr, row: &str) -> Option<String> {
    let more = matches!(kr.item(row), Some(What::Ran(ran)) if ran.more);
    assert!(more, "{row}: {:?}", kr.item(row));
    let wish = kr.wish(Wish::Output { item: row.to_owned() });
    kr.pass(Duration::from_millis(50));
    match kr.did(wish) {
        Some(Did::Text { text }) => Some(text.clone()),
        Some(Did::No { .. }) => None,
        other => panic!("{row}: {other:?}"),
    }
}

#[test]
fn every_row_that_shows_only_the_end_gives_all_of_it() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    for (item, row, whole) in with_long_outputs("") {
        codex.item("item/completed", "t1", item);
        assert_eq!(all_of(&mut codex.kr, &row).as_ref(), Some(&whole), "{row}");
    }
    // A file can have any size.
    let huge = "0123456789abcdef\n".repeat(100_000);
    let change = json!({ "path": "/w/huge", "kind": { "type": "delete" }, "diff": huge });
    let item = json!({ "type": "fileChange", "id": "h", "status": "completed",
        "changes": [change] });
    codex.item("item/completed", "t1", item);
    let all = all_of(&mut codex.kr, "h/0").expect("its end");
    assert_eq!(all.len(), 256 * 1024);
    assert!(huge.ends_with(&all));
}

#[test]
fn a_conversation_read_back_gives_the_newest_outputs_whole() {
    let mut codex = Codex::new();
    codex.hello(json!([]));
    let all: Vec<_> = (0..25).flat_map(|turn| with_long_outputs(&turn.to_string())).collect();
    let more = with_long_outputs("-new");
    let entry = |(item, ..): &(Value, String, String)| json!({ "turnId": "t1", "item": item });
    codex.history(all.iter().chain(&more).map(entry).collect());
    codex.kr.until("the history is in", |kr| kr.item("n-new").is_some());
    for (_, row, whole) in all.iter().chain(&more).skip(more.len()) {
        assert_eq!(all_of(&mut codex.kr, row).as_ref(), Some(whole), "{row}: a hundred are kept");
    }
    // The server is asked for one from before those, and for more until it is there.
    for (_, row, whole) in &all[..more.len()] {
        let wish = codex.kr.wish(Wish::Output { item: row.clone() });
        codex.kr.pass(Duration::from_millis(50));
        let (id, _) = codex.call("thread/items/list");
        let newer: Vec<_> = more.iter().map(entry).collect();
        codex.reply(&id, json!({ "data": newer, "nextCursor": "older" }));
        codex.kr.pass(Duration::from_millis(50));
        let (id, asks) = codex.call("thread/items/list");
        assert_eq!(asks["cursor"], "older");
        let older: Vec<_> = all.iter().rev().map(entry).collect();
        codex.reply(&id, json!({ "data": older, "nextCursor": null }));
        codex.kr.pass(Duration::from_millis(50));
        let did = codex.kr.did(wish);
        assert!(matches!(did, Some(Did::Text { text }) if text == whole), "{row}: {did:?}");
    }
    // An older conversation keeps its items another way.
    let (item, row, whole) = &all[0];
    let wish = codex.kr.wish(Wish::Output { item: row.clone() });
    codex.kr.pass(Duration::from_millis(50));
    let (id, _) = codex.call("thread/items/list");
    codex.reply(&id, json!({ "data": [], "nextCursor": null }));
    for thread in
        [json!({ "historyMode": "legacy" }), json!({ "turns": [{ "id": "t1", "items": [item] }] })]
    {
        codex.kr.pass(Duration::from_millis(50));
        let (id, _) = codex.call("thread/read");
        codex.reply(&id, json!({ "thread": thread }));
    }
    codex.kr.pass(Duration::from_millis(50));
    let did = codex.kr.did(wish);
    assert!(matches!(did, Some(Did::Text { text }) if text == whole), "{did:?}");
    let wish = codex.kr.wish(Wish::Output { item: "none".into() });
    codex.kr.pass(Duration::from_millis(50));
    let (id, _) = codex.call("thread/items/list");
    codex.reply(&id, json!({ "data": [entry(&all[0])], "nextCursor": null }));
    codex.kr.pass(Duration::from_millis(50));
    assert!(matches!(codex.kr.did(wish), Some(Did::No { .. })));
}

#[test]
fn the_line_of_a_session_says_when_files_are_only_deleted() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let mut line = |kinds: &[&str]| {
        let change = |kind| json!({ "path": "/w/a", "kind": { "type": kind }, "diff": "" });
        let changes: Vec<Value> = kinds.iter().map(change).collect();
        let item = json!({ "type": "fileChange", "id": "f1", "status": "inProgress",
            "changes": changes });
        codex.item("item/started", "t1", item);
        codex.kr.shows.line.clone().unwrap_or_default()
    };
    assert_eq!(line(&["delete", "delete"]), "Deleting files");
    assert_eq!(line(&["delete", "add"]), "Editing files");
    assert_eq!(line(&[]), "Editing files");
}

#[test]
fn a_history_that_never_comes_is_no_new_conversation() {
    let mut codex = Codex::opened();
    codex.up(json!({ "kind": "thread", "thread": { "id": "th-2", "settings": settings() } }));
    codex.kr.pass(Duration::from_secs(12));
    let said = codex.said();
    let has = |start: &str| said.iter().any(|text| text.starts_with(start));
    assert!(has("Another conversation") && has("Codex didn't send its messages"), "{said:?}");
    assert!(!has("New conversation"), "{said:?}");
    // One that nothing was said in yet is refused by the server.
    codex.up(json!({ "kind": "thread", "thread": { "id": "th-3", "settings": settings() } }));
    codex.kr.pass(Duration::from_millis(200));
    for method in ["thread/items/list", "thread/read"] {
        let calls = codex.calls(method);
        for (id, _) in calls {
            codex.refuse(&id, "nothing there");
        }
        codex.kr.pass(Duration::from_millis(200));
    }
    let new = codex.said().into_iter().filter(|text| *text == "New conversation").count();
    assert_eq!(new, 1);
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
fn several_questions_show_each_with_its_answer() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let question = |id: &str, text: &str| json!({ "id": id, "question": text, "options": [{ "label": "Yes" }, { "label": "No" }] });
    // Their ids sort another way than they were asked.
    let asked = [question("z", "Tea?"), question("m", "Milk?"), question("a", "Sugar?")];
    let params = json!({ "threadId": T, "turnId": "t1", "itemId": "q", "questions": asked });
    let method = "item/tool/requestUserInput";
    let rows = |codex: &Codex| {
        let rows = codex.kr.items.iter().filter_map(|(_, what)| match what {
            What::Asked { title, reply, .. } => Some((title.clone(), reply.clone())),
            _ => None,
        });
        rows.collect::<Vec<_>>()
    };
    let row = |title: &str, reply: &str| (title.to_owned(), Some(reply.to_owned()));
    codex.request(7, method, params.clone());
    assert_eq!(rows(&codex), [("Tea?".to_owned(), None)]);
    codex.told();
    let reply = |question: &str, choice: &str| QuestionReply {
        question: question.to_owned(),
        choices: vec![choice.to_owned()],
        text: None,
    };
    let replies = vec![reply("a", "No"), reply("z", "Yes")];
    codex.kr.answer("codex-i1-7", Answer::Replies { replies });
    let result = codex.told().remove(0)["result"].take();
    codex.up(json!({ "kind": "answered", "id": 7, "here": false, "result": result }));
    let first = [row("Tea?", "Yes"), row("Milk?", "Not answered"), row("Sugar?", "No")];
    assert_eq!(rows(&codex), first);
    // The same at the desk.
    codex.request(8, method, params);
    let result = json!({ "answers": { "a": { "answers": ["Yes"] }, "m": { "answers": ["No"] },
        "z": { "answers": ["user_note: Green"] } } });
    codex.up(json!({ "kind": "answered", "id": 8, "here": true, "result": result }));
    let second = [row("Tea?", "Green"), row("Milk?", "No"), row("Sugar?", "Yes")];
    assert_eq!(rows(&codex)[3..], second);
    assert!(matches!(&codex.kr.unasked[0], (_, Over::Here { reply }) if reply == "Green; No; Yes"));
}

#[test]
fn a_plan_is_asked_about_whole_and_shows_once() {
    let codex = Codex::planned();
    let AskWhat::Permission { detail, detail_is, .. } = &codex.kr.asks[0].what else { panic!() };
    assert_eq!((detail.as_str(), *detail_is), (PLAN, DetailIs::Text));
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
    assert!(card.rows.contains(&4) && card.rows.contains(&7), "its empty rows are compared too");
    assert!(card.says.iter().all(|row| !row.trim().is_empty()), "and aren't shown");
    codex.kr.draw("› Ask Codex to do anything\n\n  gpt high · /w");
    codex.kr.change(|screen| screen.cursor_shown = true);
    assert!(codex.kr.card.is_none());
}

#[test]
fn a_page_is_read_also_while_codex_works() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let page = "  >_ Session status             v0.180.0\n\n   Overview   Configuration   \
                Session\n\n  Model:   GPT-6 Astra\n\n  ←/→ tabs · esc close";
    codex.kr.draw(page);
    codex.kr.change(|screen| screen.cursor_shown = false);
    let card = codex.kr.card.clone().expect("a page");
    assert_eq!(card.page.as_deref(), Some("Status"));
    assert_eq!(card.says, ["Model: GPT-6 Astra"]);
    codex.kr.draw("• Working (3s • esc to interrupt)\n\n› Ask Codex to do anything");
    codex.kr.change(|screen| screen.cursor_shown = true);
    assert!(codex.kr.card.is_none(), "it is closed");
}

#[test]
fn a_dev_server_s_first_address_is_told_whole_and_at_each_mention() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    codex.item("item/started", "t1", runs("c1"));
    let output = "item/commandExecution/outputDelta";
    codex.server(output, json!({ "itemId": "c1", "delta": "Local: http://localhost:51" }));
    codex.kr.pass(Duration::from_millis(200));
    assert!(codex.kr.links.is_empty(), "more of it may come");
    codex.server(output, json!({ "itemId": "c1", "delta": "73/\n" }));
    codex.kr.pass(Duration::from_millis(200));
    codex.server(output, json!({ "itemId": "c1", "delta": "http://localhost:5173/health\n" }));
    codex.kr.pass(Duration::from_millis(200));
    let first = |links: &[String]| links.iter().all(|link| link == "http://localhost:5173/");
    assert!(!codex.kr.links.is_empty() && first(&codex.kr.links), "{:?}", codex.kr.links);
    // The server may be there only now, and `kr` gave up long ago.
    codex.kr.pass(Duration::from_secs(60));
    codex.kr.links.clear();
    let says = json!({ "type": "agentMessage", "id": "m1", "text": "Open http://localhost:5173/app or \
        http://localhost:5173/health." });
    codex.item("item/completed", "t1", says);
    assert_eq!(codex.kr.links, ["http://localhost:5173/"], "once for one text");
    codex.ends("t1", "completed");
    assert!(codex.kr.shows.commands.as_ref().unwrap().iter().any(|b| b.id == "stop-background"));
}

/// What the one choice of "New conversation" says, or nothing where a tap starts one.
fn new_asks(kr: &Kr) -> Option<&str> {
    let new = kr.shows.commands.iter().flatten().find(|button| button.id == "new");
    match &new.expect("the button").does {
        Does::Pick { choices, .. } => Some(&choices[0].detail),
        _ => None,
    }
}

#[test]
fn a_new_conversation_asks_first_where_something_was_said() {
    let mut codex = Codex::new();
    codex.hello(json!([]));
    assert!(new_asks(&codex.kr).is_some(), "nobody knows yet");
    codex.history(json!([]));
    assert_eq!(new_asks(&codex.kr), None);
    codex.starts("t1");
    codex.takes("t1", "u1", "fix it");
    codex.item("item/started", "t1", runs("c1"));
    codex.ends("t1", "completed");
    codex.lists(json!([{ "id": T, "preview": "fix it", "updatedAt": 0 }]));
    let goes_on = "Resume brings this one back. Its background commands go on.";
    assert_eq!(new_asks(&codex.kr), Some(goes_on));
    codex.item(
        "item/completed",
        "t1",
        json!({ "type": "commandExecution", "id": "c1",
        "command": "npm run dev", "status": "completed" }),
    );
    codex.starts("t2");
    codex.ends("t2", "completed");
    codex.lists(json!([]));
    assert_eq!(new_asks(&codex.kr), Some("Resume doesn't list this one."));
    // A phone that still has the button of before.
    let old = codex.kr.run("new", None);
    let Some(Did::No { text, .. }) = codex.kr.did(old) else { panic!() };
    assert_eq!(text, "Tap New conversation again.");
    let restarts = |codex: &mut Codex| codex.told().iter().any(|down| down["kind"] == "restart");
    assert!(!restarts(&mut codex));
    let old = codex.kr.run("compact", None);
    let Some(Did::No { text, .. }) = codex.kr.did(old) else { panic!() };
    assert_eq!(text, "Tap Summarise again.");
    codex.kr.run("compact", Some(START));
    let (compacts, _) = codex.call("thread/compact/start");
    codex.reply(&compacts, json!({}));
    codex.kr.run("new", Some(START));
    assert!(restarts(&mut codex));
    // Words that somebody has typed say it well enough.
    let mut codex = Codex::opened();
    codex.starts("t1");
    codex.takes("t1", "u1", "fix it");
    codex.ends("t1", "completed");
    codex.kr.say("/new");
    assert!(restarts(&mut codex));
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

#[test]
fn what_is_read_back_has_the_time_when_it_was_over() {
    let mut codex = Codex::new();
    codex.kr.made_files = vec!["/w/chart.png".to_owned()];
    let thread = json!({ "id": T, "settings": settings(), "turn": "t2" });
    codex.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
        "pending": [] }));
    let listed = |at: u64, till: Option<u64>, item: Value| {
        let turn = if till.is_some() { "t1" } else { "t2" };
        json!({ "turnId": turn, "startedAtMs": at, "completedAtMs": till, "item": item })
    };
    let ran = |id: &str, status: &str| json!({ "type": "commandExecution", "id": id, "command": "ls", "status": status });
    let said = json!({ "type": "userMessage", "id": "u1",
        "content": [{ "type": "text", "text": "go" }] });
    let wrote = json!({ "type": "agentMessage", "id": "m1", "text": "chart.png" });
    codex.history(json!([
        listed(1000, Some(1000), said),
        listed(2000, Some(9000), ran("c1", "completed")),
        listed(9100, Some(9900), wrote),
        listed(12_000, None, ran("c2", "inProgress")),
    ]));
    codex.kr.until("the history is in", |kr| kr.items.len() > 4);
    let at = |id: &str| {
        codex.kr.wants.iter().find_map(|want| match want {
            Want::Put { item, at, .. } if item == id => *at,
            _ => None,
        })
    };
    let times = ["u1", "c1", "m1", "made-t1-0", "c2"].map(at);
    assert_eq!(times, [1000, 9000, 9900, 9900, 12_000].map(Some));
}

/// The notes that a phone shows as something wrong.
fn wrong(kr: &Kr) -> Vec<&str> {
    let of = |(_, what): &'_ (String, What)| matches!(what, What::Note { bad: true, .. });
    let notes = kr.items.iter().filter(|item| of(item));
    notes
        .filter_map(
            |(_, what)| if let What::Note { text, .. } = what { Some(&**text) } else { None },
        )
        .collect()
}

#[test]
fn a_phone_hears_that_plain_codex_goes_on_after_a_fault_of_ours() {
    let mut codex = Codex::opened();
    codex.starts("t1");
    let running = json!({ "type": "commandExecution", "id": "c1", "command": "sleep 60",
        "status": "inProgress", "aggregatedOutput": null });
    codex.item("item/started", "t1", running);
    assert!(matches!(codex.kr.shows.state, Some(SessionState::Working { .. })));
    codex.kr.plain_takes_over();
    codex.kr.pass(Duration::from_secs(3));
    let words = "KalaReach can't show this conversation any more. Codex keeps running: go on in \
        Terminal.";
    assert_eq!(wrong(&codex.kr), [words]);
    // Nothing looks as if it still ran, and the screen comes up in its place.
    let state = codex.kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
    assert!(matches!(codex.kr.item("c1"), Some(What::Ran(ran)) if ran.state == RunState::Stopped));
    assert_eq!(codex.kr.shows.line.as_deref(), Some(words), "the push says it");
    let below = codex.kr.shows.screen.as_ref();
    assert!(matches!(below, Some(Shown::Rows { status, .. }) if status == words));
}

#[test]
fn a_codex_that_was_quit_leaves_no_word_of_a_fault() {
    let mut codex = Codex::opened();
    codex.kr.stand_in_leaves();
    codex.kr.pass(Duration::from_secs(3));
    assert!(wrong(&codex.kr).is_empty());
    // Before there was a conversation, nothing is lost.
    let mut codex = Codex::new();
    codex.kr.plain_takes_over();
    codex.kr.pass(Duration::from_secs(3));
    assert!(wrong(&codex.kr).is_empty());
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
    let mut codex = Codex::new();
    let settings = json!({ "cwd": "/w", "model": "gpt-6.3-astra", "effort": "medium",
        "approvalPolicy": "on-request", "sandbox": { "type": "workspaceWrite" },
        "collaborationMode": { "mode": "default" } });
    let thread = json!({ "id": T, "settings": settings });
    codex.up(json!({ "kind": "hello", "instance": "i1", "thread": thread, "quits": true,
        "pending": [] }));
    let effort = |id: &str, about: &str| json!({ "reasoningEffort": id, "description": about });
    let model = |id: &str, name: &str, about: &str| {
        json!({ "model": id, "displayName": name, "description": about, "supportedReasoningEfforts": [
            effort("low", "Fast responses with lighter reasoning"),
            effort("medium", "Balances speed and reasoning depth for everyday tasks"),
            effort("high", "Greater reasoning depth for complex problems"),
        ] })
    };
    // What it asks the server for comes one after the other.
    for _ in 0..9 {
        for down in codex.told().into_iter().filter(|down| down["kind"] == "call") {
            let call = &down["message"];
            let result = match call["method"].as_str().unwrap() {
                "model/list" => json!({ "data": [
                    model("gpt-6.3-astra", "GPT-6.3-Astra", "Our most capable and intuitive model."),
                    model("gpt-6.2-sol", "GPT-6.2-Sol", "Fast, go-to model for coding and everyday work."),
                ] }),
                "thread/list" => json!({ "data": [
                    { "id": T, "preview": "Make retries back off", "updatedAt": now() / 1000 },
                    { "id": "th-0", "preview": "Why do the uploads time out?",
                      "updatedAt": now() / 1000 - 3 * 3600 },
                ] }),
                "thread/read" => json!({ "thread": { "historyMode": "paginated" } }),
                _ => json!({ "data": [] }),
            };
            codex.reply(&call["id"], result);
        }
        codex.kr.pass(Duration::from_millis(200));
    }
    row(&mut text, "new", &codex.kr);
    codex.starts("t0");
    codex.takes("t0", "u0", "Make retries back off");
    codex.ends("t0", "completed");
    row(&mut text, "rests", &codex.kr);
    codex.starts("t1");
    row(&mut text, "works", &codex.kr);
    codex.item("item/started", "t1", runs("c1"));
    let params = json!({ "threadId": T, "turnId": "t1", "itemId": "c1", "command": "npm run dev",
        "cwd": "/w" });
    codex.request(7, "item/commandExecution/requestApproval", params);
    assert_eq!(codex.kr.asks.len(), 1);
    row(&mut text, "asks", &codex.kr);

    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rows.txt");
    if std::env::var_os("KR_BLESS").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(file).unwrap_or_default());
}

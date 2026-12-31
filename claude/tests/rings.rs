// SPDX-License-Identifier: Apache-2.0

//! When the phones ring while subagents or commands work in the background: for a reply to the person, for what Claude itself
//! notifies of, and once when all is done.

use kr_plugin::api::Want;
use kr_plugin::api::talk::{SessionState, What};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};
use std::cell::Cell;
use std::ops::Range;

const PID: u32 = 4242;
const TRANSCRIPT: &str = "/home/me/.claude/projects/shop/4242.jsonl";
const PROMPT: &str = "────────\n❯\n────────\n  ⏸ manual mode on";

/// A Claude Code whose hooks and transcript the test writes.
struct Shop {
    kr: Kr,
    count: usize,
    /// The subagents that work, and what for.
    agents: Vec<(&'static str, &'static str)>,
    /// The commands that run in the background.
    commands: Vec<&'static str>,
    /// Where somebody sat down at the desk to type, and where they left, in what the module has
    /// asked for.
    desk: Vec<usize>,
    /// Where `kr` started again and didn't look after the phones yet, in what the module has asked
    /// for.
    starts: Vec<Range<usize>>,
    /// How many rings the test knows of.
    heard: Cell<usize>,
}

impl Shop {
    fn open() -> Shop {
        let kr = Kr::new(kr_claude::plugin(), program("claude"));
        let kr = kr.on_run(|_, _| (b"{}".to_vec(), 0)).start();
        let mut shop = Shop {
            kr,
            count: 0,
            agents: Vec::new(),
            commands: Vec::new(),
            desk: Vec::new(),
            starts: Vec::new(),
            heard: Cell::new(0),
        };
        shop.kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
        shop.kr.draw(PROMPT);
        shop.is("idle");
        shop.hook("SessionStart", json!({ "source": "startup" }));
        shop
    }

    /// What Claude Code writes down about itself: "busy" also while only a subagent works.
    fn is(&mut self, status: &str) {
        let about = json!({ "name": "Shop", "status": status });
        let path = format!("/home/me/.claude/sessions/{PID}.json");
        self.kr.files.insert(path, about.to_string().into_bytes());
    }

    fn hook(&mut self, name: &str, mut event: Value) {
        event["cwd"] = "/home/me/shop".into();
        event["transcript_path"] = TRANSCRIPT.into();
        self.kr.hook_of(PID, name, &event);
        self.kr.pass(Duration::from_millis(500));
    }

    fn writes(&mut self, record: Value) {
        self.writes_unseen(record);
        self.kr.pass(Duration::from_millis(300));
    }

    /// Until something else happens the module doesn't look.
    fn writes_unseen(&mut self, mut record: Value) {
        self.count += 1;
        let (minutes, seconds) = (self.count / 60, self.count % 60);
        record["uuid"] = format!("u{}", self.count).into();
        record["timestamp"] = format!("2026-01-01T00:{minutes:02}:{seconds:02}.500Z").into();
        let transcript = self.kr.files.get_mut(TRANSCRIPT).expect("a transcript");
        transcript.extend(format!("{record}\n").as_bytes());
    }

    fn says(&mut self, words: &str) {
        self.is("busy");
        self.hook("UserPromptSubmit", json!({ "prompt": words }));
        self.writes(json!({ "type": "user", "message": { "role": "user", "content": words } }));
    }

    /// Two subagents begin to work, and Claude has said so.
    fn with_two_at_work() -> Shop {
        let mut shop = Shop::open();
        shop.says("Look at the till and at the door.");
        shop.agents = vec![("a1", "Look at the till"), ("a2", "Look at the door")];
        shop.replies("Two of them look.");
        assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
        shop.rings("Two of them look.");
        shop
    }

    /// Claude has heard from the first, and the second still works.
    fn with_one_left() -> Shop {
        let mut shop = Shop::with_two_at_work();
        shop.ends("a1");
        shop.hears("a1", "The till is right.", true);
        shop.replies("The till is right.");
        shop.works("An agent still works: Look at the door");
        shop
    }

    /// The lines that phones rang with, as `kr` makes that of the states: an end counts only after it
    /// has seen the work, and not after a short turn while somebody types at the desk. After a start
    /// it has seen nothing but the state of that moment.
    fn rang(&self) -> Vec<String> {
        let (mut rang, mut since, mut line) = (Vec::new(), None, String::new());
        for (at, want) in self.kr.wants.iter().enumerate() {
            if self.starts.iter().any(|start| start.start == at) {
                since = None;
            }
            let starts = self.starts.iter().any(|start| start.contains(&at));
            let at_the_desk = self.desk.iter().filter(|from| **from <= at).count() % 2 == 1;
            if let Want::Notify { text, at, .. } = want {
                let new = at.is_none_or(|at| self.kr.notified.contains(text) && at > 0);
                rang.extend(new.then(|| text.clone()));
            }
            let Want::Show(show) = want else { continue };
            line = show.line.clone().unwrap_or(line);
            match show.state {
                Some(SessionState::Working { since: begun }) => since = since.or(Some(begun)),
                Some(SessionState::Finished { at, .. }) => {
                    let long = |since: u64| at.saturating_sub(since) > 30_000;
                    let saw = since.take().filter(|_| !starts);
                    if saw.is_some_and(|since| long(since) || !at_the_desk) {
                        rang.push(line.clone());
                    }
                }
                Some(SessionState::Idle) => since = None,
                _ => {}
            }
        }
        rang
    }

    /// No phone has rung since the last look.
    #[track_caller]
    fn is_quiet(&self) {
        assert_eq!(self.rang().get(self.heard.get()..), Some(&[][..]));
    }

    /// `kr` looks after the phones only once its sessions run again.
    fn restarts(&mut self) {
        self.starts_again(Kr::restart);
    }

    fn starts_again(&mut self, restart: fn(&mut Kr)) {
        let from = self.kr.wants.len();
        restart(&mut self.kr);
        self.kr.pass(Duration::from_secs(1));
        self.starts.push(from..self.kr.wants.len());
    }

    /// The session works, as before this turn, so no phone rings.
    #[track_caller]
    fn works(&self, line: &str) {
        self.is_quiet();
        assert!(matches!(self.state(), SessionState::Working { .. }), "{:?}", self.state());
        assert_eq!(self.kr.shows.line.as_deref(), Some(line));
    }

    /// The turn is over, and no phone rings.
    #[track_caller]
    fn rests(&self) {
        self.is_quiet();
        assert_eq!(self.state(), SessionState::Idle);
    }

    /// Phones ring for that, once.
    #[track_caller]
    fn rings(&self, line: &str) {
        let rang = self.rang();
        assert_eq!(rang.get(self.heard.get()..), Some(&[line.to_owned()][..]));
        self.heard.set(rang.len());
    }

    /// Another agent has something to say, and Claude begins a turn for that.
    fn hears(&mut self, from: &str, words: &str, handback: bool) {
        self.is("busy");
        let told = format!("<agent-message from=\"{from}\">\n{words}\n</agent-message>");
        self.hook("UserPromptSubmit", json!({ "prompt": told }));
        let mut origin = json!({ "kind": "peer", "from": from, "name": "general-purpose" });
        if handback {
            origin["handback"] = true.into();
            origin["handbackReportText"] = words.into();
        }
        let content = format!("Another Claude session sent a message:\n{told}");
        self.writes(json!({ "type": "user", "isMeta": true, "origin": origin,
                            "message": { "role": "user", "content": content } }));
    }

    /// Something waits in Claude Code's queue, or leaves it. What begins a turn leaves it without its
    /// words.
    fn queue(&mut self, operation: &str, words: &str) {
        let mut record = json!({ "type": "queue-operation", "operation": operation });
        if !words.is_empty() {
            record["content"] = words.into();
        }
        self.writes(record);
    }

    /// The same in the middle of a turn.
    fn gets(&mut self, words: &str) {
        let gets = json!({ "type": "queued_command", "prompt": words });
        self.writes(json!({ "type": "attachment", "attachment": gets }));
    }

    /// A command in the background has said something, or is over. That begins a turn.
    fn hears_of(&mut self, command: &str, status: &str) {
        self.begins(&note_of(command, status));
    }

    fn begins(&mut self, note: &str) {
        self.is("busy");
        self.hook("UserPromptSubmit", json!({ "prompt": note }));
        self.writes(json!({ "type": "user", "message": { "role": "user", "content": note } }));
    }

    /// The turn ends with this reply.
    fn replies(&mut self, words: &str) {
        self.stops(words);
        self.writes(reply(words));
        self.over();
    }

    /// The same where something waits in the queue. Claude Code takes that out of there before it
    /// writes down that this turn is over.
    fn replies_and_goes_on(&mut self, words: &str) {
        self.stops(words);
        self.writes(reply(words));
        self.queue("dequeue", "");
        self.over();
    }

    /// What is kept is as the module before this one wrote it: it knew of less.
    fn older(&mut self) {
        let (_, state) = self.kr.saved.as_mut().expect("a state");
        let mut kept: Value = serde_json::from_slice(state).expect("JSON");
        kept.as_object_mut().expect("fields").remove("helped");
        for task in kept["background"].as_array_mut().expect("a list") {
            task.as_object_mut().expect("a task").remove("task");
        }
        *state = kept.to_string().into_bytes();
    }

    fn stops(&mut self, words: &str) {
        let runs = |(id, task): &(&str, &str)| json!({ "id": id, "type": "subagent", "status": "running", "description": task });
        let commands = self.commands.iter();
        let commands = commands.map(|id| json!({ "id": id, "type": "shell", "status": "running" }));
        let runs: Vec<Value> = self.agents.iter().map(runs).chain(commands).collect();
        self.hook("Stop", json!({ "last_assistant_message": words, "background_tasks": runs }));
    }

    fn over(&mut self) {
        self.writes(json!({ "type": "system", "subtype": "stop_hook_summary" }));
        self.writes(json!({ "type": "system", "subtype": "turn_duration" }));
        self.kr.pass(Duration::from_secs(1));
    }

    fn ends(&mut self, agent: &str) {
        self.agents.retain(|(id, _)| *id != agent);
        self.hook("SubagentStop", json!({ "agent_id": agent }));
    }

    fn state(&self) -> SessionState {
        self.kr.shows.state.expect("a state")
    }
}

fn reply(words: &str) -> Value {
    let text = json!([{ "type": "text", "text": words }]);
    json!({ "type": "assistant", "message": {
        "role": "assistant", "stop_reason": "end_turn", "content": text } })
}

fn note_of(command: &str, status: &str) -> String {
    let says = match status {
        "" => "<summary>Monitor event: \"log\"</summary>\n<event>One more line</event>".to_owned(),
        _ => format!(
            "<status>{status}</status>\n<summary>Background command \"log\" {status}</summary>"
        ),
    };
    format!("<task-notification>\n<task-id>{command}</task-id>\n{says}\n</task-notification>")
}

/// It waits for the person, whatever still works.
#[test]
fn a_question_at_the_end_of_such_a_turn_rings() {
    let mut shop = Shop::with_two_at_work();
    shop.ends("a1");
    shop.hears("a1", "The till is wrong.", true);
    shop.replies("The till is 3 short. Shall I look for them?");
    assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
    assert_eq!(shop.kr.shows.line.as_deref(), Some("Shall I look for them?"));
    // What comes after it is quiet again.
    shop.hears("a2", "The door is hard to move.", false);
    shop.replies("Noted.");
    assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
    assert_eq!(shop.kr.notified, ["Two of them look."]);
}

/// Claude Code takes it out of its queue first, and gives it to Claude after the next tool call.
#[test]
fn a_message_in_the_middle_of_a_turn_that_an_agent_began_has_its_ring() {
    for handback in [true, false] {
        let mut shop = Shop::with_two_at_work();
        shop.ends("a1");
        shop.hears("a1", "The till is right.", handback);
        let words = "And the window?";
        shop.hook("UserPromptSubmit", json!({ "prompt": words }));
        let queue = |operation: &str| json!({ "type": "queue-operation", "operation": operation, "content": words });
        shop.writes(queue("enqueue"));
        shop.writes(queue("remove"));
        let gets = json!({ "type": "queued_command", "prompt": words });
        shop.writes(json!({ "type": "attachment", "attachment": gets }));
        shop.replies("The window is shut.");
        assert_eq!(shop.kr.notified, ["Two of them look.", "The window is shut."]);
        assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
    }
}

/// Another Claude Code says something, and that is no news for the person. Their own next words are,
/// also where they are a command.
#[test]
fn only_the_words_of_another_session_end_without_a_ring() {
    let mut shop = Shop::open();
    shop.says("Hello.");
    shop.replies("Hello!");
    shop.rings("Hello!");
    shop.hears("shop-2", "I use the till now.", false);
    shop.replies("Noted.");
    shop.is("idle");
    shop.rests();
    // Unless Claude then asks the person something.
    shop.hears("shop-2", "The till is empty.", false);
    shop.replies("Shall I fill it?");
    shop.is("idle");
    shop.rings("Shall I fill it?");
    shop.is("busy");
    shop.hook("UserPromptSubmit", json!({ "prompt": "/magic" }));
    let command = "<command-message>magic</command-message>\n<command-name>/magic</command-name>";
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": command } }));
    shop.writes(json!({ "type": "api-request" }));
    shop.replies("Abracadabra.");
    assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
}

/// The second waits in the queue when Claude has answered to the first.
#[test]
fn two_messages_of_another_session_end_without_a_ring_too() {
    // Unless something is over with the first turn, and nothing else tells of that.
    for ends in [false, true] {
        let mut shop = Shop::open();
        shop.says("Build it.");
        shop.commands = vec!["b1"];
        shop.replies("It builds.");
        shop.rings("It builds.");
        match ends {
            true => shop.hears_of("b1", "completed"),
            false => shop.hears("shop-2", "I use the till now.", false),
        }
        let second = "<agent-message from=\"shop-2\">\nAnd the door.\n</agent-message>";
        shop.queue("enqueue", second);
        shop.replies_and_goes_on("Noted.");
        shop.works("");
        shop.hears("shop-2", "And the door.", false);
        shop.replies("That too.");
        match ends {
            true => shop.rings("That too."),
            false => shop.rests(),
        }
    }
}

/// What it kept says only that it waited, and it did so for nothing but subagents.
#[test]
fn the_last_subagent_rings_also_after_a_module_that_kept_less() {
    let mut shop = Shop::with_one_left();
    let (_, state) = shop.kr.saved.as_mut().expect("a state");
    let mut kept: Value = serde_json::from_slice(state).expect("JSON");
    kept.as_object_mut().expect("fields").remove("had_agents").expect("a newer one");
    *state = kept.to_string().into_bytes();
    shop.restarts();
    shop.ends("a2");
    shop.hears("a2", "The door is shut.", false);
    shop.replies("The door is shut.");
    shop.rings("The door is shut.");
}

/// Claude has had the report by then, and the note about it begins no turn.
#[test]
fn a_note_about_what_claude_has_heard_already_begins_no_turn() {
    let mut shop = Shop::with_two_at_work();
    shop.ends("a1");
    shop.ends("a2");
    shop.hears("a1", "The till is right.", true);
    shop.is("idle");
    shop.replies("All is right.");
    assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
    let note = "<task-notification>\n<task-id>a1</task-id>\n<status>completed</status>\n\
                <summary>Agent \"Look at the till\" finished</summary>\n</task-notification>";
    shop.writes(json!({ "type": "user", "queueTranscriptOnly": true,
                        "message": { "role": "user", "content": note } }));
    shop.hears("shop-2", "I use the till now.", false);
    shop.replies("Noted.");
    assert_eq!(shop.state(), SessionState::Idle);
}

#[test]
fn an_update_at_the_end_of_a_turn_does_not_say_that_all_is_done() {
    let mut shop = Shop::with_two_at_work();
    shop.says("What is 2 + 2?");
    shop.stops("Four.");
    shop.kr.restart();
    let text = json!([{ "type": "text", "text": "Four." }]);
    shop.writes(json!({ "type": "assistant", "message": {
        "role": "assistant", "stop_reason": "end_turn", "content": text } }));
    shop.over();
    shop.kr.pass(Duration::from_secs(5));
    assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());

    // The same where the turn has ended before the new one looks.
    let mut shop = Shop::with_two_at_work();
    shop.says("What is 2 + 2?");
    shop.stops("Four.");
    let over = json!({ "type": "system", "subtype": "stop_hook_summary", "uuid": "o",
                       "timestamp": "2026-01-01T00:01:00.500Z" });
    let transcript = shop.kr.files.get_mut(TRANSCRIPT).unwrap();
    transcript.extend(format!("{over}\n").as_bytes());
    shop.kr.restart();
    shop.kr.pass(Duration::from_secs(5));
    assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
}

/// The last one was stopped at the desk, so no turn follows and no hook tells.
#[test]
fn that_all_is_done_is_said_once_also_over_an_update() {
    for updates in [false, true] {
        let mut shop = Shop::with_one_left();
        if updates {
            shop.restarts();
            shop.kr.pass(Duration::from_secs(5));
            shop.works("An agent still works: Look at the door");
        }
        shop.ends("a2");
        shop.is("idle");
        shop.kr.pass(Duration::from_secs(60));
        shop.rings("The till is right.");
        let done = shop.state();
        shop.restarts();
        shop.kr.pass(Duration::from_secs(60));
        assert_eq!(shop.state(), done);
    }
}

/// Such as one that tells Claude each time that a log has a new line.
#[test]
fn a_command_that_runs_on_rings_only_for_a_question_and_at_its_end() {
    let mut shop = Shop::open();
    shop.says("Watch the log and the build.");
    shop.commands = vec!["m1", "b1"];
    shop.replies("I watch them.");
    shop.rings("I watch them.");
    for _ in 0..2 {
        shop.hears_of("m1", "");
        shop.replies("Nothing new.");
        shop.rests();
    }
    shop.hears_of("m1", "");
    shop.replies("The log is full. Shall I empty it?");
    shop.rings("Shall I empty it?");
    shop.commands = vec!["m1"];
    shop.hears_of("b1", "completed");
    shop.replies("The build is through.");
    shop.rings("The build is through.");
    // The end of one comes in the middle of a turn that the other began.
    shop.commands = vec!["m1", "b2"];
    shop.hears_of("m1", "");
    shop.commands = vec!["m1"];
    let gets = json!({ "type": "queued_command", "prompt": note_of("b2", "failed") });
    shop.writes(json!({ "type": "attachment", "attachment": gets }));
    shop.replies("The second build has failed.");
    shop.rings("The second build has failed.");
    shop.hears_of("m1", "");
    let words = json!({ "type": "queued_command", "prompt": "And the first?" });
    shop.writes(json!({ "type": "attachment", "attachment": words }));
    shop.replies("It is through.");
    shop.rings("It is through.");
}

/// The last subagent ends while Claude answers to a line of the log, and nothing else tells of it.
#[test]
fn a_command_that_runs_on_does_not_hide_that_the_last_subagent_is_done() {
    let mut shop = Shop::with_one_left();
    shop.commands = vec!["m1"];
    shop.hears_of("m1", "");
    shop.replies("Nothing new.");
    shop.works("An agent still works: Look at the door");
    shop.hears_of("m1", "");
    shop.ends("a2");
    shop.replies("The door is shut.");
    shop.rings("The door is shut.");
    shop.hears_of("m1", "");
    shop.replies("Nothing new.");
    shop.rests();
}

/// It has ended a turn, and will go on once its own command is over.
#[test]
fn a_subagent_that_waits_for_its_own_command_is_not_done() {
    let mut shop = Shop::with_one_left();
    shop.ends("a2");
    shop.commands = vec!["b1"];
    let note = "<task-notification>\n<task-id>a2</task-id>\n<status>completed</status>\n\
                <summary>Agent \"Look at the door\" is waiting on its own background work</summary>\n\
                </task-notification>";
    shop.begins(note);
    shop.replies("It waits.");
    shop.rests();
    shop.commands.clear();
    shop.hears("a2", "The door is shut.", true);
    shop.replies("The door is shut.");
    shop.rings("The door is shut.");
}

/// `kr` stops in the middle of a turn, and the module that goes on is a newer one.
#[test]
fn a_new_module_goes_on_in_the_middle_of_a_turn_that_an_agent_began() {
    for (words, asks) in
        [("The till is right.", false), ("The till is wrong. Shall I count?", true)]
    {
        for ends_meanwhile in [false, true] {
            let mut shop = Shop::with_two_at_work();
            shop.ends("a1");
            shop.hears("a1", "The till is right.", true);
            shop.older();
            if ends_meanwhile {
                shop.writes_unseen(reply(words));
                shop.writes_unseen(json!({ "type": "system", "subtype": "turn_duration" }));
                shop.starts_again(Kr::restart_without_hooks);
            } else {
                shop.kr.draw(&format!("{PROMPT} · esc to interrupt"));
                shop.restarts();
                shop.kr.pass(Duration::from_secs(5));
                shop.works("");
                shop.kr.draw(PROMPT);
                shop.replies(words);
            }
            shop.kr.pass(Duration::from_secs(5));
            match asks {
                true => shop.rings("Shall I count?"),
                // The older one didn't keep what for.
                false if ends_meanwhile => shop.works("One agent still works"),
                false => shop.works("An agent still works: Look at the door"),
            }
        }
    }
}

/// The new one reads only the end of a long conversation.
#[test]
fn a_turn_that_began_too_far_back_for_a_new_module_rings() {
    let mut shop = Shop::with_two_at_work();
    shop.says("Look at all the shelves too.");
    let long =
        json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "x".repeat(5 << 20) }]);
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": long } }));
    shop.restarts();
    shop.kr.pass(Duration::from_secs(5));
    shop.replies("They are full.");
    assert_eq!(shop.kr.notified, ["Two of them look.", "They are full."]);
}

#[test]
fn a_summary_does_not_hide_that_subagents_work() {
    let mut shop = Shop::with_two_at_work();
    shop.kr.draw(&format!("✻ Compacting conversation… (3s)\n{PROMPT}"));
    shop.kr.pass(Duration::from_secs(2));
    assert_eq!(shop.kr.shows.line.as_deref(), Some("Summarising the conversation"));
    shop.kr.draw(PROMPT);
    shop.kr.pass(Duration::from_secs(2));
    assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
    assert_eq!(shop.kr.shows.line.as_deref(), Some("2 agents still work"));
}

/// While it is written the reply has the same words, and it is not what Claude notified of.
#[test]
fn a_notification_and_a_reply_with_the_same_words_are_two() {
    let mut shop = Shop::open();
    shop.says("Look at the till.");
    let done = "The till is right.";
    let piece = json!({ "message_id": "m1", "index": 0, "delta": done, "final": true });
    shop.hook("MessageDisplay", piece);
    let input = json!({ "message": done, "status": "proactive" });
    let uses =
        json!({ "type": "tool_use", "id": "t1", "name": "PushNotification", "input": input });
    shop.writes(json!({ "type": "assistant", "message": { "content": [uses] } }));
    shop.replies(done);
    let wrote = shop
        .kr
        .items
        .iter()
        .filter(|(_, what)| matches!(what, What::Wrote { text, .. } if text == done));
    assert_eq!(wrote.count(), 2, "{:?}", shop.kr.items);
    assert_eq!(shop.kr.notified, [done]);
}

#[test]
fn what_an_old_conversation_was_notified_of_rings_no_more() {
    let mut shop = Shop::open();
    let input = json!({ "message": "The build is done.", "status": "proactive" });
    let uses =
        json!({ "type": "tool_use", "id": "t1", "name": "PushNotification", "input": input });
    let old = json!({ "type": "assistant", "uuid": "a", "timestamp": "2026-01-01T00:00:00.500Z",
                      "message": { "content": [uses] } });
    let path = "/home/me/.claude/projects/shop/old.jsonl";
    shop.kr.files.insert(path.to_owned(), format!("{old}\n").into_bytes());
    let begins = json!({ "source": "resume", "cwd": "/home/me/shop", "transcript_path": path });
    shop.kr.hook_of(PID, "SessionStart", &begins);
    shop.kr.pass(Duration::from_secs(2));
    let there = |what: &What| matches!(what, What::Wrote { text, .. } if text.contains("build"));
    assert!(shop.kr.items.iter().any(|(_, what)| there(what)), "{:?}", shop.kr.items);
    assert!(shop.kr.notified.is_empty(), "{:?}", shop.kr.notified);
}

/// Then Claude reads of what they did with the person's next message.
#[test]
fn a_stop_while_only_subagents_work_keeps_their_reports_from_beginning_a_turn() {
    let mut shop = Shop::with_two_at_work();
    shop.kr.stop();
    shop.kr.pass(Duration::from_secs(2));
    let before = shop.kr.typed.len();
    shop.kr.draw(&format!("{PROMPT} · esc to interrupt"));
    shop.hears("a1", "The till is right.", true);
    shop.kr.pass(Duration::from_secs(2));
    assert!(shop.kr.typed.len() > before, "no Esc: {:?}", shop.kr.typed);
}

/// Somebody at the desk stops Claude before it answers, and writes on in what comes back into the
/// box. A subagent's report begins a turn meanwhile. What stands there is still theirs.
#[test]
fn a_draft_at_the_desk_is_still_one_after_a_subagent_has_reported() {
    let mut shop = Shop::with_two_at_work();
    let words = "Look at the window too.";
    shop.says(words);
    let stopped = json!([{ "type": "text", "text": "[Request interrupted by user]" }]);
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": stopped } }));
    shop.hook("Interrupt", json!({ "source": "user" }));
    shop.kr.draw(&PROMPT.replace('❯', &format!("❯\u{a0}{words}")));
    shop.kr.typed_at_the_desk();
    shop.kr.pass(Duration::from_secs(1));
    shop.ends("a1");
    shop.hears("a1", "The till is right.", true);
    shop.replies("The till is right.");
    let before = shop.kr.typed.len();
    shop.kr.say("Say hello.");
    shop.kr.pass(Duration::from_millis(100));
    // Ctrl+S puts it aside, and Claude Code brings it back.
    let typed: Vec<u8> = shop.kr.typed[before..].iter().flat_map(|one| one.bytes.clone()).collect();
    assert_eq!(typed, b"\x13");
}

/// Claude hasn't answered yet, so no word in the transcript says that this turn is over.
#[test]
fn what_claude_hears_after_an_esc_at_the_desk_is_not_what_the_person_asked() {
    for what in ["subagent", "session", "log"] {
        let mut shop = Shop::with_two_at_work();
        shop.commands = vec!["m1"];
        shop.says("And the window?");
        shop.writes(json!({ "type": "api-request" }));
        shop.hook("Interrupt", json!({ "source": "user" }));
        match what {
            "subagent" => {
                shop.ends("a1");
                shop.hears("a1", "The till is right.", true);
            }
            "session" => shop.hears("shop-2", "We open.", false),
            _ => shop.hears_of("m1", ""),
        }
        shop.replies("Noted.");
        assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
        shop.is_quiet();
    }
}

/// Claude Code begins the next turn before the hook of the interruption has come.
#[test]
fn a_message_that_waited_behind_an_esc_at_the_desk_goes_on() {
    let mut shop = Shop::open();
    let said = |words: &str, prompt: &str| {
        json!({ "type": "user", "promptId": prompt,
                "message": { "role": "user", "content": words } })
    };
    shop.is("busy");
    shop.hook("UserPromptSubmit", json!({ "prompt": "Look at the till.", "prompt_id": "p1" }));
    shop.writes(said("Look at the till.", "p1"));
    shop.queue("enqueue", "And the window?");
    shop.queue("dequeue", "");
    shop.writes(said("[Request interrupted by user]", "p1"));
    shop.writes(said("And the window?", "p2"));
    // Somebody writes in the prompt, so its footer doesn't say that a turn runs.
    shop.kr.draw(&PROMPT.replace('❯', "❯\u{a0}A half line"));
    shop.hook("Interrupt", json!({ "source": "user", "prompt_id": "p1" }));
    shop.kr.pass(Duration::from_secs(3));
    assert!(matches!(shop.state(), SessionState::Working { .. }), "{:?}", shop.state());
    shop.replies("It is shut.");
    shop.rings("It is shut.");
}

/// It is taken once the turn is over, and then no hook tells of it.
#[test]
fn a_message_that_waits_for_the_end_of_such_a_turn_has_its_ring() {
    let mut shop = Shop::open();
    shop.says("Watch the log.");
    shop.commands = vec!["m1"];
    shop.replies("I watch it.");
    shop.rings("I watch it.");
    shop.hears_of("m1", "");
    let words = "And the window?";
    shop.hook("UserPromptSubmit", json!({ "prompt": words }));
    shop.queue("enqueue", words);
    shop.replies_and_goes_on("Nothing new.");
    shop.works("");
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": words } }));
    shop.replies("It is shut.");
    shop.rings("It is shut.");
    shop.hears_of("m1", "");
    shop.replies("Nothing new.");
    shop.rests();
}

/// The answer to the first rings, and Claude goes on with the second at once.
#[test]
fn the_answer_to_the_first_of_two_messages_isnt_the_end() {
    let mut shop = Shop::open();
    shop.says("Look at the till.");
    let words = "And the window?";
    shop.hook("UserPromptSubmit", json!({ "prompt": words }));
    shop.queue("enqueue", words);
    shop.replies_and_goes_on("The till is right.");
    shop.rings("The till is right.");
    shop.works("");
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": words } }));
    shop.replies("It is shut.");
    shop.rings("It is shut.");
    assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
}

/// It has rung with the last subagent's report in it, so nothing is left to ring for.
#[test]
fn what_waits_behind_an_answer_that_rang_is_quiet() {
    for log in [false, true] {
        let mut shop = Shop::with_one_left();
        shop.commands = vec!["m1"];
        shop.says("And the window?");
        shop.ends("a2");
        shop.gets("<agent-message from=\"a2\">\nThe door is shut.\n</agent-message>");
        shop.queue("enqueue", "<agent-message from=\"shop-2\">\nWe open.\n</agent-message>");
        shop.replies_and_goes_on("All is shut.");
        shop.rings("All is shut.");
        shop.works("");
        match log {
            true => shop.hears_of("m1", ""),
            false => shop.hears("shop-2", "We open.", false),
        }
        shop.replies("Noted.");
        shop.rests();
    }
}

/// Somebody takes it back at the desk, or it is lost: the answer before it was the last then, and
/// has rung.
#[test]
fn a_message_that_never_comes_ends_without_another_ring() {
    for taken_back in [true, false] {
        let mut shop = Shop::open();
        shop.says("Look at the till.");
        let words = "And the window?";
        shop.hook("UserPromptSubmit", json!({ "prompt": words }));
        shop.queue("enqueue", words);
        shop.replies("The till is right.");
        shop.rings("The till is right.");
        shop.works("");
        shop.is("idle");
        if taken_back {
            shop.queue("popAll", words);
        }
        shop.kr.pass(Duration::from_secs(5));
        shop.is_quiet();
        assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
        assert_eq!(shop.kr.shows.line.as_deref(), Some("The till is right."));
        // The next one has its own ring.
        shop.says("And the door?");
        shop.replies("It is shut.");
        shop.rings("It is shut.");
    }
}

/// The report of the second waits in the queue when Claude has answered to the first.
#[test]
fn two_subagents_that_end_close_to_each_other_ring_once() {
    for (watches, begins) in [(false, true), (true, true), (false, false)] {
        let mut shop = if watches { Shop::with_one_left() } else { Shop::with_two_at_work() };
        if watches {
            shop.commands = vec!["m1"];
            shop.hears_of("m1", "");
        } else {
            shop.ends("a1");
            shop.hears("a1", "The till is right.", true);
        }
        shop.ends("a2");
        let report = "<agent-message from=\"a2\">\nThe door is shut.\n</agent-message>";
        shop.queue("enqueue", report);
        shop.replies_and_goes_on("The till is right.");
        shop.works("");
        if begins {
            shop.hears("a2", "The door is shut.", true);
            shop.replies("All is right.");
            shop.rings("All is right.");
        }
        // Nothing may come of it, such as when somebody stops it at once.
        shop.is("idle");
        shop.kr.pass(Duration::from_secs(60));
        match begins {
            true => shop.is_quiet(),
            false => shop.rings("The till is right."),
        }
    }
}

/// After a report Claude Code queues a note about the same subagent, for the transcript alone.
#[test]
fn a_note_that_begins_no_turn_holds_no_ring_back() {
    let mut shop = Shop::with_one_left();
    shop.ends("a2");
    shop.hears("a2", "The door is shut.", true);
    let note = "<task-notification>\n<task-id>a2</task-id>\n<status>completed</status>\n\
                <summary>Agent \"Look at the door\" finished</summary>\n</task-notification>";
    shop.queue("enqueue", note);
    shop.replies_and_goes_on("The door is shut.");
    shop.works("");
    shop.writes(json!({ "type": "user", "queueTranscriptOnly": true,
                        "message": { "role": "user", "content": note } }));
    shop.rings("The door is shut.");
}

/// The person has asked for something, and the answer came while `kr` was off. A subagent still
/// works, so Claude Code calls itself busy.
#[test]
fn an_answer_beside_a_subagent_rings_also_after_a_start() {
    for told in [false, true] {
        let mut shop = Shop::with_one_left();
        shop.says("What is 2 + 2?");
        if told {
            // Its Stop hook still came.
            shop.stops("Four.");
        }
        shop.writes_unseen(reply("Four."));
        shop.writes_unseen(json!({ "type": "system", "subtype": "turn_duration" }));
        shop.starts_again(Kr::restart_without_hooks);
        shop.kr.pass(Duration::from_secs(10));
        shop.rings("Four.");
    }
}

/// Another Claude Code has said something, and that alone is no news for the person. The end of the
/// last subagent, which comes into the same turn, is.
#[test]
fn the_last_subagent_rings_also_from_a_turn_that_another_session_began() {
    let report = "<agent-message from=\"a2\">\nThe door is shut.\n</agent-message>";
    let end = "<task-notification>\n<task-id>a2</task-id>\n<status>completed</status>\n\
               <summary>Agent \"Look at the door\" finished</summary>\n</task-notification>";
    for handback in [true, false] {
        let mut shop = Shop::with_one_left();
        // After a question to the person nothing waits for the subagents any more.
        shop.ends("a2");
        shop.agents = vec![("a2", "Look at the door")];
        shop.says("Go on.");
        shop.replies("Shall I look at the window too?");
        shop.rings("Shall I look at the window too?");
        shop.hears("shop-2", "I use the till now.", false);
        shop.agents.clear();
        match handback {
            true => {
                let origin = json!({ "kind": "peer", "from": "a2", "handback": true });
                let content = format!("Another Claude session sent a message:\n{report}");
                shop.writes(json!({ "type": "user", "isMeta": true, "origin": origin,
                                    "message": { "role": "user", "content": content } }));
            }
            false => shop.gets(end),
        }
        shop.is("idle");
        shop.replies("All is right.");
        shop.rings("All is right.");
    }
}

/// Each new line of the log finds the next one in the queue.
#[test]
fn a_command_that_says_much_rings_for_none_of_it() {
    let mut shop = Shop::open();
    shop.says("Watch the log.");
    shop.commands = vec!["m1"];
    shop.replies("I watch it.");
    shop.rings("I watch it.");
    for _ in 0..3 {
        shop.hears_of("m1", "");
        shop.queue("enqueue", &note_of("m1", ""));
        shop.replies_and_goes_on("Nothing new.");
        shop.works("");
    }
    shop.hears_of("m1", "");
    shop.replies("Nothing new.");
    shop.rests();
}

/// They have the answer in front of them, however long the subagents have worked before.
#[test]
fn a_short_turn_at_the_desk_rings_nowhere() {
    for in_a_turn in [false, true] {
        let mut shop = Shop::with_one_left();
        shop.kr.pass(Duration::from_secs(600));
        shop.desk.push(shop.kr.wants.len());
        shop.kr.typed_at_the_desk();
        if in_a_turn {
            shop.hears("a2", "The door is hard to move.", false);
            shop.hook("UserPromptSubmit", json!({ "prompt": "What is 2 + 2?" }));
            shop.gets("What is 2 + 2?");
        } else {
            shop.says("What is 2 + 2?");
        }
        shop.replies("Four.");
        shop.is_quiet();
        // The last one still rings.
        shop.desk.push(shop.kr.wants.len());
        shop.ends("a2");
        shop.hears("a2", "The door is shut.", true);
        shop.replies("All is right.");
        shop.rings("All is right.");
    }
}

/// Whoever asked for something hears of its end.
#[test]
fn where_it_is_not_clear_who_asked_it_rings() {
    let watches = || {
        let mut shop = Shop::open();
        shop.says("Watch the log.");
        shop.commands = vec!["m1"];
        shop.replies("I watch it.");
        shop.rings("I watch it.");
        shop.hears_of("m1", "");
        shop
    };
    // Claude Code's word doesn't say what it is about.
    let mut shop = watches();
    shop.replies("Nothing new.");
    shop.rests();
    shop.begins("<task-notification>\n<status>completed</status>\n</task-notification>");
    shop.replies("Something is over.");
    shop.rings("Something is over.");

    // A person's words look like Claude Code's own.
    let mut shop = watches();
    shop.replies("Nothing new.");
    shop.rests();
    let words = "<task-notification> What does this tag mean?";
    shop.hook("UserPromptSubmit", json!({ "prompt": words }));
    shop.writes(json!({ "type": "user", "origin": { "kind": "human" },
                        "message": { "role": "user", "content": words } }));
    shop.replies("That something has ended.");
    shop.rings("That something has ended.");

    // The transcript doesn't have their words yet when the turn ends.
    let mut shop = watches();
    shop.replies("Nothing new.");
    shop.rests();
    shop.hook("UserPromptSubmit", json!({ "prompt": "What is 2 + 2?" }));
    shop.stops("Four.");
    shop.kr.pass(Duration::from_secs(1));
    shop.rings("Four.");

    // The word that a command is over comes together with a line of what runs on.
    let mut shop = watches();
    shop.writes(json!({ "type": "user", "message": { "role": "user", "content": note_of("b1", "failed") } }));
    shop.writes(
        json!({ "type": "user", "message": { "role": "user", "content": note_of("m1", "") } }),
    );
    shop.replies("The build has failed.");
    shop.rings("The build has failed.");
}

/// On a busy computer it comes after the next turn has begun.
#[test]
fn an_answer_whose_stop_hook_is_late_still_rings() {
    let mut shop = Shop::with_one_left();
    shop.says("What is 2 + 2?");
    shop.writes_unseen(reply("Four."));
    shop.writes_unseen(json!({ "type": "system", "subtype": "turn_duration" }));
    shop.hears("a2", "The door is hard to move.", false);
    shop.stops("Four.");
    shop.replies("Noted.");
    shop.rings("Noted.");
}

/// Claude Code goes on by itself with what the person has asked for.
#[test]
fn the_rest_of_a_turn_after_a_limit_rings() {
    let mut shop = Shop::with_one_left();
    shop.says("Count the shelves.");
    shop.over();
    shop.is_quiet();
    shop.kr.pass(Duration::from_secs(1));
    shop.begins(
        "Your claude.ai usage limit has reset. Continue the task you were working on when the limit was \
         reached; do not repeat work that is already complete.",
    );
    shop.replies("There are nine.");
    shop.rings("There are nine.");
}

/// Its report comes in the middle of a turn that a line of the log began, and no turn follows.
#[test]
fn the_last_subagent_rings_also_in_the_turn_of_a_command_that_runs_on() {
    let mut shop = Shop::open();
    shop.says("Look at the door, and watch the log.");
    (shop.agents, shop.commands) = (vec![("a1", "Look at the door")], vec!["m1"]);
    shop.replies("Both run.");
    shop.rings("Both run.");
    shop.hears_of("m1", "");
    shop.ends("a1");
    shop.gets("<agent-message from=\"a1\">\nThe door is shut.\n</agent-message>");
    shop.replies("The door is shut.");
    shop.rings("The door is shut.");
}

/// Both run on: the command, and the subagent that waits for one of its own.
#[test]
fn a_subagent_that_waits_does_not_ring_in_the_turn_of_a_command_that_runs_on() {
    let mut shop = Shop::with_one_left();
    shop.commands = vec!["m1", "b1"];
    shop.hears_of("m1", "");
    shop.ends("a2");
    shop.gets(
        "<task-notification>\n<task-id>a2</task-id>\n<status>completed</status>\n\
         <summary>Agent \"Look at the door\" is waiting on its own background work</summary>\n\
         </task-notification>",
    );
    shop.replies("Both go on.");
    shop.rests();
}

/// Nothing else would tell of its end.
#[test]
fn the_last_subagent_rings_also_when_it_ends_during_a_summary() {
    let mut shop = Shop::with_one_left();
    shop.kr.draw(&format!("✻ Compacting conversation… (3s)\n{PROMPT}"));
    shop.kr.pass(Duration::from_secs(2));
    shop.ends("a2");
    shop.is("idle");
    shop.kr.draw(PROMPT);
    shop.kr.pass(Duration::from_secs(10));
    shop.rings("The till is right.");
}

/// `kr` was off while Claude heard of the last subagent, or while the person asked something at the
/// desk and another turn came after that.
#[test]
fn what_ended_while_no_module_was_there_rings_once() {
    let user =
        |words: &str| json!({ "type": "user", "message": { "role": "user", "content": words } });
    let over = || json!({ "type": "system", "subtype": "turn_duration" });
    let done = "<task-notification>\n<task-id>a2</task-id>\n<status>completed</status>\n\
                <summary>Agent \"Look at the door\" finished</summary>\n</task-notification>";
    for (turns, line, rings) in [
        (vec![(done, "The door is shut.")], "The door is shut.", true),
        (
            vec![("What is 2 + 2?", "Four."), (&*note_of("m1", ""), "Nothing new.")],
            "Nothing new.",
            true,
        ),
        (vec![(&*note_of("m1", ""), "Nothing new.")], "Nothing new.", false),
    ] {
        let mut shop = Shop::open();
        shop.says("Look at the door, and watch the log.");
        shop.commands = vec!["m1"];
        if rings {
            shop.agents = vec![("a2", "Look at the door")];
        }
        shop.replies("Both run.");
        shop.rings("Both run.");
        shop.is("idle");
        for (words, answer) in turns {
            shop.writes_unseen(user(words));
            shop.writes_unseen(reply(answer));
            shop.writes_unseen(over());
        }
        shop.starts_again(Kr::restart_without_hooks);
        shop.kr.pass(Duration::from_secs(10));
        match rings {
            true => shop.rings(line),
            false => shop.is_quiet(),
        }
        shop.restarts();
        shop.kr.pass(Duration::from_secs(10));
        shop.is_quiet();
    }
}

/// The transcript has its end. What stands below the prompt can be older than that.
#[test]
fn an_end_that_no_module_saw_counts_more_than_what_the_screen_says() {
    let mut shop = Shop::open();
    shop.says("Make it.");
    shop.kr.draw(&format!("{PROMPT} · esc to interrupt"));
    shop.stops("It is made.");
    shop.works("");
    shop.writes_unseen(json!({ "type": "system", "subtype": "stop_hook_summary" }));
    shop.starts_again(Kr::restart);
    shop.kr.pass(Duration::from_secs(4));
    assert!(matches!(shop.state(), SessionState::Finished { .. }), "{:?}", shop.state());
}

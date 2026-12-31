// SPDX-License-Identifier: Apache-2.0

//! When the phones ring while subagents or commands work in the background: for a reply to the
//! person, for a question to them, and once when all is done.

use kr_plugin::api::talk::SessionState;
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};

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
    /// It writes nothing down about itself.
    quiet: bool,
}

impl Shop {
    fn open() -> Shop {
        let kr = Kr::new(kr_claude::plugin(), program("claude"));
        let kr = kr.on_run(|_, _| (b"{}".to_vec(), 0)).start();
        let mut shop =
            Shop { kr, count: 0, agents: Vec::new(), commands: Vec::new(), quiet: false };
        shop.kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
        shop.kr.draw(PROMPT);
        shop.is("idle");
        shop.hook("SessionStart", json!({ "source": "startup" }));
        shop
    }

    /// What Claude Code writes down about itself: "busy" also while only a subagent works.
    fn is(&mut self, status: &str) {
        if self.quiet {
            return;
        }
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

    /// Two subagents begin to work, and Claude has said so. The person asked for that.
    fn with_two_at_work() -> Shop {
        let mut shop = Shop::open();
        shop.says("Look at the till and at the door.");
        shop.agents = vec![("a1", "Look at the till"), ("a2", "Look at the door")];
        shop.replies("Two of them look.");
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

    /// The session works, as before this turn, so no phone rings.
    #[track_caller]
    fn works(&self, line: &str) {
        assert!(matches!(self.state(), SessionState::Working { .. }), "{:?}", self.state());
        assert_eq!(self.kr.shows.line.as_deref(), Some(line));
    }

    /// The turn is over, and no phone rings.
    #[track_caller]
    fn rests(&self) {
        assert_eq!(self.state(), SessionState::Idle);
    }

    /// Phones ring for that.
    #[track_caller]
    fn rings(&self, line: &str) {
        let state = self.state();
        assert!(matches!(state, SessionState::Finished { failed: false, .. }), "{state:?}");
        assert_eq!(self.kr.shows.line.as_deref(), Some(line));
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

/// Two subagents end one after the other, and Claude Code begins a turn for each.
#[test]
fn the_phones_ring_once_when_the_last_subagent_is_done_and_not_for_each() {
    for handback in [true, false] {
        let mut shop = Shop::with_two_at_work();
        shop.ends("a1");
        shop.hears("a1", "The till is right.", handback);
        shop.replies("The till is right. The door comes next.");
        shop.works("An agent still works: Look at the door");
        shop.ends("a2");
        shop.hears("a2", "The door is shut.", handback);
        shop.replies("All is right.");
        shop.rings("All is right.");
    }
}

/// It waits for the person, whatever still works.
#[test]
fn a_question_at_the_end_of_such_a_turn_rings() {
    let mut shop = Shop::with_two_at_work();
    shop.ends("a1");
    shop.hears("a1", "The till is wrong.", true);
    shop.replies("The till is 3 short. Shall I look for them?");
    shop.rings("Shall I look for them?");
    // What comes after it is quiet again.
    shop.hears("a2", "The door is hard to move.", false);
    shop.replies("Noted.");
    shop.works("An agent still works: Look at the door");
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
        shop.rings("The window is shut.");
    }
}

/// Claude has had the report by then, and the note about it comes into a turn of the person's.
#[test]
fn a_note_about_what_claude_has_heard_already_takes_no_ring() {
    let mut shop = Shop::with_two_at_work();
    shop.ends("a1");
    shop.says("What is 2 + 2?");
    let note = "<task-notification>\n<task-id>a1</task-id>\n<status>completed</status>\n\
                <summary>Agent \"Look at the till\" finished</summary>\n</task-notification>";
    shop.writes(json!({ "type": "user", "queueTranscriptOnly": true,
                        "message": { "role": "user", "content": note } }));
    shop.replies("Four.");
    shop.rings("Four.");
}

/// The last one was stopped at the desk, so no turn follows and no hook tells.
#[test]
fn that_all_is_done_is_said_once_also_over_an_update() {
    for updates in [false, true] {
        let mut shop = Shop::with_one_left();
        if updates {
            shop.kr.restart();
            shop.kr.pass(Duration::from_secs(5));
            shop.works("An agent still works: Look at the door");
        }
        shop.ends("a2");
        shop.is("idle");
        shop.kr.pass(Duration::from_secs(60));
        shop.rings("The till is right.");
        let done = shop.state();
        shop.kr.restart();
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
                shop.kr.restart_without_hooks();
            } else {
                shop.kr.draw(&format!("{PROMPT} · esc to interrupt"));
                shop.kr.restart();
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
    shop.kr.restart();
    shop.kr.pass(Duration::from_secs(5));
    shop.replies("They are full.");
    shop.rings("They are full.");
}

/// Nothing would tell then that the last one is done.
#[test]
fn a_claude_code_that_does_not_say_whether_it_is_busy_rings_each_time() {
    let mut shop = Shop::with_two_at_work();
    shop.kr.files.remove(&format!("/home/me/.claude/sessions/{PID}.json"));
    shop.ends("a1");
    shop.quiet = true;
    shop.hears("a1", "The till is right.", true);
    shop.replies("The till is right.");
    shop.rings("The till is right.");
}

#[test]
fn a_summary_does_not_hide_that_subagents_work() {
    let mut shop = Shop::with_one_left();
    shop.kr.draw(&format!("✻ Compacting conversation… (3s)\n{PROMPT}"));
    shop.kr.pass(Duration::from_secs(2));
    assert_eq!(shop.kr.shows.line.as_deref(), Some("Summarising the conversation"));
    shop.kr.draw(PROMPT);
    shop.kr.pass(Duration::from_secs(2));
    shop.works("An agent still works: Look at the door");
}

/// Then Claude reads of what they did with the person's next message.
#[test]
fn a_stop_while_only_subagents_work_keeps_their_reports_from_beginning_a_turn() {
    let mut shop = Shop::with_one_left();
    shop.kr.stop();
    shop.kr.pass(Duration::from_secs(2));
    let before = shop.kr.typed.len();
    shop.kr.draw(&format!("{PROMPT} · esc to interrupt"));
    shop.hears("a2", "The door is shut.", true);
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

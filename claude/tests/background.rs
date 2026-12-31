// SPDX-License-Identifier: Apache-2.0

//! Conversations in Claude Code's background service: what they ask reaches a phone, whether a
//! Claude Code in front shows them or nobody does.

use kr_plugin::api::Program;
use kr_plugin::api::talk::{Answer, Ask, AskWhat, What};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};

const FRONT: u32 = 4242;
const HERE: &str = "/home/me/shop";

fn kr(about: impl FnOnce(&mut Program)) -> Kr {
    let mut claude = program("claude");
    about(&mut claude);
    let kr = Kr::new(kr_claude::plugin(), claude);
    kr.on_run(|_, _| (b"{}".to_vec(), 0)).start()
}

/// What this process writes down about itself.
fn writes_down(kr: &mut Kr, pid: u32, about: &Value) {
    let path = format!("/home/me/.claude/sessions/{pid}.json");
    kr.files.insert(path, about.to_string().into_bytes());
}

/// A process of the background service, with its conversation.
fn in_background(kr: &mut Kr, pid: u32, job: &str, name: &str) {
    let mut process = program("claude").process;
    (process.pid, process.elsewhere) = (pid, true);
    kr.processes.insert(pid, process);
    kr.files.insert(transcript(pid), Vec::new());
    writes_down(kr, pid, &json!({ "jobId": job, "name": name, "cwd": HERE }));
}

fn transcript(pid: u32) -> String {
    format!("/home/me/.claude/projects/shop/{pid}.jsonl")
}

fn hook(kr: &mut Kr, pid: u32, name: &str, mut event: Value) -> String {
    event["cwd"] = HERE.into();
    event["transcript_path"] = transcript(pid).into();
    let id = kr.hook_of(pid, name, &event);
    kr.pass(Duration::from_secs(1));
    id
}

fn asks_for(kr: &mut Kr, pid: u32, command: &str) -> String {
    let event = json!({ "tool_name": "Bash", "tool_input": { "command": command } });
    hook(kr, pid, "PermissionRequest", event)
}

fn only(kr: &Kr) -> Ask {
    assert_eq!(kr.asks.len(), 1, "{:?}", kr.asks);
    kr.asks[0].clone()
}

fn allow(kr: &mut Kr, ask: &Ask) {
    kr.answer(&ask.id, Answer::Allow { always: None });
    kr.pass(Duration::from_secs(1));
}

/// The screen with this conversation, which asks something or not.
fn shows(kr: &mut Kr, name: &str, asks: bool) {
    let rule = "─".repeat(40);
    let named = format!("{rule} {name} ─");
    kr.draw(&match asks {
        true => format!("{rule}\n Bash command\n ❯ 1. Yes\n   2. No\n\n esc to cancel\n{named}"),
        false => format!("{named}\n❯ \n{rule}\n  ⏸ manual mode on · ? for shortcuts"),
    });
    kr.pass(Duration::from_secs(3));
}

fn shows_the_list(kr: &mut Kr) {
    let rule = "─".repeat(40);
    kr.draw(&format!("{rule}\n❯ describe a task for a new session\n{rule}\n space to reply"));
    kr.pass(Duration::from_secs(3));
}

#[test]
fn one_that_nobody_shows_asks_the_phones_itself() {
    let mut kr = kr(|claude| {
        claude.front = None;
        claude.process.elsewhere = true;
    });
    in_background(&mut kr, FRONT, "job", "Tests");
    // It began as a spare, which nobody has started, so there is nothing to say about it.
    hook(&mut kr, FRONT, "SessionStart", json!({ "source": "startup" }));
    assert!(kr.items.is_empty(), "{:?}", kr.items);

    let asked = asks_for(&mut kr, FRONT, "make");
    let ask = only(&kr);
    assert_eq!(ask.name.as_deref(), Some("Claude Code in shop"));
    allow(&mut kr, &ask);
    let printed = String::from_utf8_lossy(kr.print_of(&asked).unwrap());
    assert!(printed.contains(r#""behavior":"allow""#), "{printed}");
}

/// The conversation goes on without the Claude Code that showed it, and so does its question.
#[test]
fn a_question_outlives_the_claude_code_that_showed_it() {
    let mut kr = kr(|_| {});
    writes_down(&mut kr, FRONT, &json!({ "name": "Tests" }));
    hook(&mut kr, FRONT, "SessionStart", json!({ "source": "startup" }));
    shows(&mut kr, "Tests", false);
    in_background(&mut kr, 900, "job", "Tests");
    writes_down(&mut kr, FRONT, &json!({ "name": "Tests", "parkedJobId": "job" }));

    let (first, second) = (asks_for(&mut kr, 900, "make"), asks_for(&mut kr, 900, "make docs"));
    assert_eq!(kr.asks.len(), 2);
    assert!(kr.asks.iter().all(|ask| ask.name.is_none()));
    kr.end();
    assert!(kr.asks.is_empty());
    kr.passed_on.sort();
    assert_eq!(kr.passed_on, [first.clone(), second.clone()]);
    // Not a word to them: whoever has them now answers.
    assert!(kr.print_of(&first).is_none() && kr.print_of(&second).is_none(), "{:?}", kr.printed);
    let said = kr.items.iter().filter_map(|(_, what)| match what {
        What::Asked { reply, .. } => reply.as_deref(),
        _ => None,
    });
    assert_eq!(said.collect::<Vec<_>>(), ["Asked again"; 2]);
}

/// `claude agents` and `claude attach` write nothing down about what they show.
#[test]
fn a_new_claude_code_that_opens_one_of_the_background_has_its_questions() {
    let mut kr = kr(|_| {});
    shows_the_list(&mut kr);
    in_background(&mut kr, 900, "one", "Tests");
    in_background(&mut kr, 901, "two", "Tests of the shop");
    // Nobody shows it, so it asks by itself.
    let first = asks_for(&mut kr, 900, "make");
    assert_eq!(kr.passed_on, [first]);

    shows(&mut kr, "Tests", true);
    let second = asks_for(&mut kr, 900, "make docs");
    let ask = only(&kr);
    assert_eq!(ask.name, None);
    // Another one of the list has its own.
    let other = asks_for(&mut kr, 901, "make all");
    assert_eq!(kr.passed_on[1..], [other]);
    allow(&mut kr, &ask);
    assert!(kr.print_of(&second).is_some());

    // The person opens the other one, and the first asks behind it.
    let third = asks_for(&mut kr, 900, "make clean");
    assert_eq!(kr.asks.len(), 1);
    shows(&mut kr, "Tests of the shop", true);
    asks_for(&mut kr, 901, "make install");
    assert!(kr.print_of(&third).is_none());
    assert_eq!(kr.passed_on[2..], [third]);
    let ask = only(&kr);
    let AskWhat::Permission { detail, .. } = &ask.what else { panic!("{ask:?}") };
    assert!(detail.starts_with("make install"), "{detail}");
}

/// Nothing says whose draft that is, and it may be another one's: the person goes from one to the
/// next in the list.
#[test]
fn nothing_is_typed_where_a_tall_draft_hides_which_one_is_open() {
    for hidden in [false, true] {
        let mut kr = kr(|_| {});
        shows_the_list(&mut kr);
        in_background(&mut kr, 900, "one", "Tests");
        shows(&mut kr, "Tests", true);
        let asked = asks_for(&mut kr, 900, "make");
        let ask = only(&kr);
        allow(&mut kr, &ask);
        assert!(kr.print_of(&asked).is_some());
        shows(&mut kr, "Tests", false);
        if hidden {
            let rows = "  a line of mine\n".repeat(20);
            kr.draw(&format!("{rows}{}\n  ⏸ manual mode on", "─".repeat(40)));
            kr.pass(Duration::from_secs(3));
        }
        let before = kr.typed.len();
        kr.say("Say hello.");
        kr.pass(Duration::from_secs(3));
        assert_eq!(kr.typed.len() == before, hidden, "{:?}", kr.typed);
    }
}

/// A conversation of the background that is called the same is another one.
#[test]
fn one_with_a_conversation_of_its_own_takes_no_other() {
    let mut kr = kr(|_| {});
    writes_down(&mut kr, FRONT, &json!({ "name": "Tests" }));
    hook(&mut kr, FRONT, "SessionStart", json!({ "source": "startup" }));
    shows(&mut kr, "Tests", false);
    in_background(&mut kr, 900, "job", "Tests");
    let other = asks_for(&mut kr, 900, "make");
    assert_eq!(kr.passed_on, [other]);
    assert!(kr.asks.is_empty());
}

/// With twenty of them at work, their steps would say nothing about what Claude does.
#[test]
fn the_line_below_the_name_is_what_claude_does_and_not_its_subagents() {
    let mut kr = kr(|_| {});
    writes_down(&mut kr, FRONT, &json!({ "name": "Tests", "status": "busy" }));
    hook(&mut kr, FRONT, "SessionStart", json!({ "source": "startup" }));
    hook(&mut kr, FRONT, "UserPromptSubmit", json!({ "prompt": "Make it" }));
    let runs = |what: &str| json!({ "tool_name": "Bash", "tool_input": { "description": what } });
    hook(&mut kr, FRONT, "PreToolUse", runs("Make the shop"));
    let mut step = runs("Look at the till");
    step["agent_id"] = "a1".into();
    hook(&mut kr, FRONT, "PreToolUse", step);
    assert_eq!(kr.shows.line.as_deref(), Some("Make the shop"));
}

/// The same whoever says it. What Claude says is in its transcript, a subagent's words aren't.
#[test]
fn what_claude_has_to_say_to_the_person_rings_and_stands_in_the_conversation() {
    let mut kr = kr(|_| {});
    kr.files.insert(transcript(FRONT), Vec::new());
    writes_down(&mut kr, FRONT, &json!({ "name": "Tests", "status": "busy" }));
    hook(&mut kr, FRONT, "SessionStart", json!({ "source": "startup" }));
    hook(&mut kr, FRONT, "UserPromptSubmit", json!({ "prompt": "Make it" }));
    let call = |id: &str, words: &str| {
        json!({ "tool_name": "PushNotification", "tool_use_id": id,
            "tool_input": { "message": words, "status": "proactive" } })
    };
    hook(&mut kr, FRONT, "PreToolUse", call("t1", "The build is done."));
    let input = json!({ "message": "The build is done.", "status": "proactive" });
    let uses =
        json!({ "type": "tool_use", "id": "t1", "name": "PushNotification", "input": input });
    let gives = json!({ "type": "tool_result", "tool_use_id": "t1", "content": "Sent." });
    let lines = [
        json!({ "type": "assistant", "uuid": "a", "message": { "content": [uses] } }),
        json!({ "type": "user", "uuid": "b", "message": { "content": [gives] } }),
    ];
    kr.append(&transcript(FRONT), lines.map(|line| format!("{line}\n")).concat());
    kr.pass(Duration::from_secs(2));
    let mut other = call("t2", "The till is empty.");
    other["agent_id"] = "a1".into();
    hook(&mut kr, FRONT, "PreToolUse", other);
    let words = ["The build is done.", "The till is empty."];
    assert_eq!(kr.notified, words);
    let wrote = kr.items.iter().filter_map(|(_, what)| match what {
        What::Wrote { text, .. } => Some(text.as_str()),
        What::Ran(ran) => panic!("{ran:?}"),
        _ => None,
    });
    assert_eq!(wrote.collect::<Vec<_>>(), words);
}

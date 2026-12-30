// SPDX-License-Identifier: Apache-2.0
#![cfg(unix)]

//! The test Claude Code as a hook, a reader of its transcript and a person at the desk meet it.

mod desk;

use desk::Desk;
use std::time::Duration;

const ALLOW: &str = r#"{"behavior":"allow"}"#;

#[test]
fn does_what_a_hook_allowed_and_writes_it_down() {
    let mut desk = Desk::open("allowed", "", ALLOW);
    desk.say("do ask touch a.txt\ndo say Made it.");
    desk.wait("the end", |desk| desk.events().contains(&"Stop".into()));
    assert!(desk.exists("a.txt"));
    let events = desk.events();
    let order = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PermissionRequest",
        "PostToolUse",
        "MessageDisplay",
        "Stop",
    ];
    assert_eq!(events, order);
    desk.wait("the records", |desk| {
        desk.records().iter().any(|one| one["subtype"] == "turn_duration")
    });
    let records = desk.records();
    let result = records.iter().find(|one| one["toolUseResult"].is_object()).unwrap();
    assert_eq!(result["permissionDecision"]["source"], "hook");
    let call = records.iter().find(|one| one["message"]["content"][0]["type"] == "tool_use");
    let call = &call.unwrap()["message"]["content"][0];
    assert_eq!(call["input"]["command"], "touch a.txt");
    assert_eq!(call["id"], result["message"]["content"][0]["tool_use_id"]);
    // Each record names the one before it.
    let chain: Vec<_> = records.iter().filter(|one| one["uuid"].is_string()).collect();
    assert!(chain.windows(2).all(|two| two[1]["parentUuid"] == two[0]["uuid"]));
}

#[test]
fn asks_at_the_desk_when_the_hook_never_comes() {
    let mut desk = Desk::open("silent", "hook/PermissionRequest=silent", ALLOW);
    desk.say("do ask touch a.txt");
    desk.wait("the dialog", |desk| desk.status() == "waiting");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!desk.exists("a.txt"));
    desk.keys("\r");
    desk.wait("the file", |desk| desk.exists("a.txt"));
    assert!(!desk.events().contains(&"PermissionRequest".into()));
}

#[test]
fn keeps_asking_when_the_hook_has_no_answer_to_a_question() {
    // A yes alone doesn't say which one.
    let mut desk = Desk::open("no-answer", "", ALLOW);
    desk.say("do question Which pet? Cat | Dog");
    desk.wait("the hook", |desk| desk.events().contains(&"PermissionRequest".into()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(desk.status(), "waiting");
    desk.keys("\x1b[B");
    desk.keys("\r");
    desk.wait("the answer", |desk| desk.written().contains("You chose: Dog."));
}

#[test]
fn stops_at_the_desk() {
    let mut desk = Desk::open("stop", "", ALLOW);
    desk.say("do run sleep 60");
    desk.wait("the command", |desk| desk.written().contains("call-started"));
    desk.keys("\x1b");
    desk.wait("the rest", |desk| desk.status() == "idle");
    desk.wait("the records", |desk| desk.written().contains("[Request interrupted by user for"));
    let events = desk.events();
    assert_eq!(events.last().unwrap(), "Interrupt");
    assert!(!events.contains(&"Stop".into()));
}

#[test]
fn gives_the_words_back_when_it_is_stopped_at_once() {
    let mut desk = Desk::open("at-once", "", ALLOW);
    desk.say("do wait 1000");
    desk.wait("the message", |desk| desk.written().contains("do wait 1000"));
    desk.keys("\x1b");
    desk.wait("the rest", |desk| desk.events().contains(&"Interrupt".into()));
    assert_eq!(desk.status(), "idle");
    assert!(!desk.written().contains("[Request interrupted"));
    // They stand in the prompt again, so this alone sends them.
    desk.keys("\r");
    desk.wait("the end", |desk| desk.events().contains(&"Stop".into()));
    assert_eq!(desk.written().matches("\"content\":\"do wait 1000\"").count(), 2);
}

#[test]
fn writes_half_a_record_and_later_the_rest() {
    let mut desk = Desk::open("half", "record/text=half:1500", ALLOW);
    desk.say("do say One whole sentence.");
    desk.wait("half a line", |desk| {
        let written = desk.written();
        !written.is_empty() && !written.ends_with('\n')
    });
    assert!(!desk.written().contains("turn_duration"));
    desk.wait("the rest", |desk| desk.written().contains("turn_duration"));
    assert_eq!(desk.records().len(), desk.written().lines().count());
}

#[test]
fn takes_in_what_waits_as_one_turn() {
    let mut desk = Desk::open("queue", "", ALLOW);
    desk.say("do wait 1500\ndo say First.");
    desk.wait("the turn", |desk| desk.status() == "busy");
    desk.say("do say Second.");
    desk.say("do say Third.");
    desk.wait("all three", |desk| desk.written().contains("\"Third.\""));
    desk.wait("the end", |desk| desk.status() == "idle");
    let stops = desk.events().iter().filter(|event| *event == "Stop").count();
    assert_eq!(stops, 2);
    let written = desk.written();
    let count = |word: &str| written.matches(&format!("\"operation\":\"{word}\"")).count();
    assert_eq!((count("enqueue"), count("dequeue")), (2, 2));
}

// SPDX-License-Identifier: Apache-2.0

//! What a real server never does when a test needs it.

use crate::server::Server;
use serde_json::json;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(5);

#[test]
fn stays_silent_once_and_answers_the_next_time() {
    let mut server = Server::start("model/list=silent*1");
    server.open();
    let id = server.ask("model/list", json!({}));
    let silence = Duration::from_millis(500);
    assert!(server.until(silence, |server| server.answers.remove(&id)).is_none());
    assert!(server.call("model/list", json!({}))["result"]["data"].is_array());
}

#[test]
fn answers_late_while_others_go_on() {
    let mut server = Server::start("model/list=late:700");
    server.open();
    let began = Instant::now();
    let late = server.ask("model/list", json!({}));
    server.call("account/read", json!({}));
    assert!(began.elapsed() < Duration::from_millis(600));
    server.until(SOON, |server| server.answers.remove(&late)).unwrap();
    assert!(began.elapsed() >= Duration::from_millis(700));
}

#[test]
fn says_and_answers_twice() {
    let mut server = Server::start("");
    let thread = server.open();
    server.say(&thread, "do next turn/completed twice\ndo say Hello");
    let first = server.hears("turn/completed");
    assert_eq!(server.hears("turn/completed"), first);
}

#[test]
fn refuses() {
    let mut server = Server::start("thread/start=error*1");
    server.call("initialize", json!({}));
    assert!(server.call("thread/start", json!({}))["error"]["message"].is_string());
    assert!(server.call("thread/start", json!({}))["result"]["thread"]["id"].is_string());
}

/// The other messages wait behind the half one.
#[test]
fn stops_in_the_middle_of_a_message() {
    let mut server = Server::start("account/read=half:700");
    server.open();
    let began = Instant::now();
    server.ask("account/read", json!({}));
    server.call("model/list", json!({}));
    assert!(began.elapsed() >= Duration::from_millis(700));
}

#[test]
fn ends_in_the_middle_of_a_message() {
    let mut server = Server::start("account/read=break");
    server.open();
    server.ask("account/read", json!({}));
    let half = server.line(SOON).unwrap();
    assert!(half.starts_with('{') && !half.ends_with('\n'), "{half}");
    assert_eq!(server.line(SOON), Err(RecvTimeoutError::Disconnected));
    assert_eq!(server.ends(), Some(1));
}

#[test]
fn sends_fifty_megabytes() {
    let mut server = Server::start("account/read=big:50*1");
    let thread = server.open();
    server.ask("account/read", json!({}));
    assert!(server.line(SOON).unwrap().len() > 50 << 20);
    // The same from a command, and in the history after it.
    server.say(&thread, "do big 50");
    let over = loop {
        let over = server.hears("item/completed");
        if over["params"]["item"]["type"] == "commandExecution" {
            break over;
        }
    };
    assert!(over["params"]["item"]["aggregatedOutput"].as_str().unwrap().len() > 49 << 20);
    server.hears("turn/completed");
    let history = server.call("thread/items/list", json!({ "threadId": thread }));
    assert!(history.to_string().len() > 49 << 20);
}

/// Dead in the middle of a turn. The next server knows the conversation, and it goes on.
#[test]
fn dies_and_knows_the_conversation_afterwards() {
    let mut server = Server::start("");
    let thread = server.open();
    server.say(&thread, "do say Before");
    server.hears("turn/completed");
    server.say(&thread, "do die");
    assert_eq!(server.ends(), Some(1));
    let mut server = server.again();
    server.call("initialize", json!({}));
    let opened = server.call("thread/resume", json!({ "threadId": thread }));
    let turns = opened["result"]["thread"]["turns"].as_array().unwrap();
    assert_eq!(turns[0]["items"][1]["text"], "Before");
    server.say(&thread, "do say After");
    assert_eq!(server.hears("turn/completed")["params"]["turn"]["items"][0]["text"], "After");
}

/// A command that writes really writes, and one that was denied doesn't.
#[test]
fn does_what_was_allowed() {
    let mut server = Server::start("");
    let thread = server.open();
    for (decision, there) in [("decline", false), ("accept", true)] {
        server.say(&thread, "do ask echo yes > there.txt");
        let asked = server.hears("item/commandExecution/requestApproval");
        assert!(!server.home.join("work/there.txt").exists());
        let answer = json!({ "id": asked["id"], "result": { "decision": decision } });
        server.send(&answer.to_string());
        server.hears("turn/completed");
        assert_eq!(server.home.join("work/there.txt").exists(), there);
    }
}

#[test]
fn ends_with_its_input() {
    let server = Server::start("");
    let mut server = server.again();
    server.open();
    server.close();
    assert_eq!(server.ends(), Some(0));
}

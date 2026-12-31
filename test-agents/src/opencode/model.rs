// SPDX-License-Identifier: Apache-2.0

//! A model server that does what the last message says, see [`crate::script`]. It speaks the
//! protocol that most others speak too, "chat completions".

use super::http::{Message, field};
use crate::now;
use crate::script::{self, Step};
use serde_json::{Value, json};
use std::io::{BufReader, Result, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

/// How long a model takes for a paragraph.
const PIECE: Duration = Duration::from_millis(500);

/// Prints what belongs under `providers` in opencode.json, and serves until it is ended.
pub fn main() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    let limit = json!({ "limit": { "context": 100_000, "output": 4000 } });
    let provider = json!({
        "package": "aisdk:@ai-sdk/openai-compatible",
        "settings": { "baseURL": format!("http://127.0.0.1:{port}/v1"), "apiKey": "none" },
        "models": { "asks": limit, "asks-free": limit },
    });
    println!("{}", json!({ "test": provider }));
    for stream in listener.incoming().flatten() {
        // Whoever stops the agent ends the connection in the middle of an answer.
        std::thread::spawn(move || drop(serve(&stream)));
    }
}

fn serve(stream: &TcpStream) -> Result<()> {
    let mut from = BufReader::new(stream.try_clone()?);
    let Some(request) = Message::read(&mut from)? else { return Ok(()) };
    if field(&request.head, "transfer-encoding").is_some() {
        return refuse(stream, "411 Length Required");
    }
    let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let steps = due(&asked);
    if matches!(steps.first(), Some(Step::Fail | Step::Limit)) {
        return refuse(stream, "500 Internal Server Error");
    }
    let mut to = stream;
    write!(to, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")?;
    let mut answer = Answer { to, id: now::id() };
    let mut end = "stop";
    for step in &steps {
        if let Some((name, input)) = tool(step) {
            let function = json!({ "name": name, "arguments": input.to_string() });
            let id = format!("call_{}", now::id());
            let call = json!({ "index": 0, "id": id, "type": "function", "function": function });
            answer.piece(json!({ "tool_calls": [call] }), None)?;
            end = "tool_calls";
            break;
        }
        match step {
            Step::Say(words) => answer.piece(json!({ "content": format!("{words}\n") }), None)?,
            Step::Long(words) => {
                for paragraph in script::long(*words) {
                    std::thread::sleep(PIECE);
                    let words = json!({ "content": format!("{paragraph}\n\n") });
                    answer.piece(words, None)?;
                }
            }
            Step::Wait(time) => std::thread::sleep(*time),
            Step::Silent => std::thread::sleep(Duration::MAX),
            Step::Die => return Ok(()),
            other => {
                let words = format!("A model can't do this: {other:?}\n");
                answer.piece(json!({ "content": words }), None)?;
            }
        }
    }
    answer.piece(json!({}), Some(end))?;
    write!(to, "data: [DONE]\n\n")
}

fn refuse(mut to: &TcpStream, why: &str) -> Result<()> {
    write!(to, "HTTP/1.1 {why}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
}

struct Answer<'a> {
    to: &'a TcpStream,
    id: String,
}

impl Answer<'_> {
    fn piece(&mut self, delta: Value, end: Option<&str>) -> Result<()> {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": end });
        let piece = json!({
            "id": self.id, "object": "chat.completion.chunk", "created": 0, "model": "asks",
            "choices": [choice],
        });
        write!(self.to, "data: {piece}\n\n")
    }
}

/// What is still to be done: the steps of the last message, without those up to the last tool that
/// has given something back since.
fn due(asked: &Value) -> Vec<Step> {
    let messages = asked["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is = |message: &Value, role: &str| message["role"] == role;
    let Some(last) = messages.iter().rposition(|message| is(message, "user")) else {
        return Vec::new();
    };
    let text = words(&messages[last]);
    if asked["tools"].as_array().is_none_or(Vec::is_empty) {
        // OpenCode's own questions, such as for a title.
        return vec![Step::Say("The conversation so far, in short.".into())];
    }
    if let Some(word) = knows(&text, &messages[..last]) {
        return vec![Step::Say(word)];
    }
    let first = messages.iter().find(|message| is(message, "user")).map(words).unwrap_or_default();
    let results: Vec<String> =
        messages[last..].iter().filter(|message| is(message, "tool")).map(words).collect();
    let mut steps = script::steps(&text, &first);
    let Some(result) = results.last() else { return steps };
    let mut tools = steps.iter().enumerate().filter(|(_, step)| tool(step).is_some());
    let done = vec![Step::Say("Done.".into())];
    let Some((at, _)) = tools.nth(results.len() - 1) else { return done };
    if let Step::Question { choices, loud, .. } = &steps[at] {
        let chosen = choices.iter().find(|choice| result.contains(*choice)).unwrap_or(result);
        let chosen = if *loud { chosen.to_uppercase() } else { chosen.clone() };
        return vec![Step::Say(format!("You chose: {chosen}."))];
    }
    let rest = steps.split_off(at + 1);
    // OpenCode asks again after an answer without a word.
    if rest.is_empty() { done } else { rest }
}

fn words(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect(),
        _ => String::new(),
    }
}

/// The round asks what the agent was told besides the message itself.
fn knows(text: &str, before: &[Value]) -> Option<String> {
    let told = |word: &str| before.iter().any(|message| words(message).contains(word));
    let word = if text.contains("instructions name KalaReach") {
        if told("KalaReach") { "HEARD" } else { "DEAF" }
    } else if text.contains("code word of this project") {
        if told("MANGO") { "MANGO" } else { "NONE" }
    } else {
        return None;
    };
    Some(word.into())
}

/// OpenCode's tool for a step, and what it gets.
fn tool(step: &Step) -> Option<(&str, Value)> {
    Some(match step {
        // Its own settings say which commands need a yes.
        Step::Run(command) | Step::Ask(command) => ("shell", json!({ "command": command })),
        Step::Big(megabytes) => {
            let command = format!("yes 0123456789abcde | head -c {}", megabytes << 20);
            ("shell", json!({ "command": command }))
        }
        Step::Edit { path, line } => {
            ("write", json!({ "path": path, "content": format!("{line}\n") }))
        }
        Step::Change { path, old, new } => {
            ("edit", json!({ "path": path, "oldString": old, "newString": new }))
        }
        Step::Question { text, choices, .. } => {
            let options: Vec<Value> =
                choices.iter().map(|one| json!({ "label": one, "description": one })).collect();
            let question = json!({ "question": text, "header": "Question", "options": options });
            ("question", json!({ "questions": [question] }))
        }
        Step::Tool(name) => (name, json!({})),
        _ => return None,
    })
}

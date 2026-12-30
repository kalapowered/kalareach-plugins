// SPDX-License-Identifier: Apache-2.0

//! `codex app-server`: one JSON message on each line of its input and output.

use super::requests;
use super::shapes::Shapes;
use super::thread::Thread;
use super::turn::Nudge;
use crate::faults::Faults;
use crate::now;
use crate::out::Out;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Server {
    pub shapes: Shapes,
    pub out: Out,
    /// Those that were opened since it began.
    threads: Mutex<HashMap<String, Thread>>,
    asked: Mutex<Asked>,
}

/// The questions to the person that wait for an answer.
#[derive(Default)]
struct Asked {
    next: u64,
    open: HashMap<u64, Sender<Nudge>>,
}

/// Until the input ends.
pub fn serve() {
    let server = Arc::new(Server {
        shapes: Shapes::new(),
        out: Out::new(std::io::stdout(), Arc::new(Faults::from_env())),
        threads: Mutex::default(),
        asked: Mutex::default(),
    });
    let mut ready = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            eprintln!("not JSON: {line}");
            continue;
        };
        let id = &message["id"];
        match message["method"].as_str() {
            Some(name) if !id.is_null() => {
                let first = name == "initialize";
                if first == ready {
                    let why = if ready { "Already initialized" } else { "Not initialized" };
                    server.answer(name, id, Err(refused(why)));
                    continue;
                }
                ready = true;
                requests::handle(&server, name, id, &message["params"]);
            }
            Some(_) => {}
            None => server.answered(id, &message),
        }
    }
    // The real one takes its commands with it.
    for thread in lock(&server.threads).values() {
        thread.commands.iter().for_each(|command| command.stop());
    }
}

pub fn refused(why: &str) -> Value {
    json!({ "code": -32600, "message": why })
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    /// Tells something.
    pub fn say(&self, name: &str, params: Value) {
        self.send(name, json!({ "method": name, "params": params, "emittedAtMs": now::ms() }), "");
    }

    /// Asks the person something, and gives the id of the question.
    pub fn ask(&self, name: &str, params: Value, answer: Sender<Nudge>) -> u64 {
        let id = {
            let mut asked = lock(&self.asked);
            let id = asked.next;
            asked.next += 1;
            asked.open.insert(id, answer);
            id
        };
        self.send(name, json!({ "method": name, "id": id, "params": params }), "");
        id
    }

    pub fn forget(&self, id: u64) {
        lock(&self.asked).open.remove(&id);
    }

    /// The second answer to a question is for nobody, and the real one says nothing about it.
    fn answered(&self, id: &Value, message: &Value) {
        let waiting = id.as_u64().and_then(|id| lock(&self.asked).open.remove(&id));
        if let Some(waiting) = waiting {
            let _ = waiting.send(Nudge::Answer(message.clone()));
        }
    }

    /// Answers a request.
    pub fn answer(&self, name: &str, id: &Value, answer: Result<Value, Value>) {
        let (field, value) = match answer {
            Ok(value) => ("result", value),
            Err(value) => ("error", value),
        };
        let wrong =
            json!({ "id": id, "error": { "code": -32603, "message": "A test wants this." } });
        self.send(name, json!({ "id": id, field: value }), &format!("{wrong}\n"));
    }

    fn send(&self, name: &str, message: Value, error: &str) {
        let grown = |bytes| {
            let mut message = message.clone();
            message["padding"] = "x".repeat(bytes).into();
            format!("{message}\n")
        };
        self.out.send(name, &format!("{message}\n"), grown, error);
    }

    /// Does something with a conversation that is open.
    pub fn with<T>(&self, id: &str, what: impl FnOnce(&mut Thread) -> T) -> T {
        what(lock(&self.threads).get_mut(id).expect("a conversation that is open"))
    }

    pub fn is_open(&self, id: &str) -> bool {
        lock(&self.threads).contains_key(id)
    }

    pub fn open(&self, thread: Thread) {
        lock(&self.threads).insert(thread.id.clone(), thread);
    }

    /// Opens one that an earlier server kept, if it isn't open.
    pub fn find(&self, id: &str) -> bool {
        self.is_open(id) || Thread::load(&self.shapes, id).map(|thread| self.open(thread)).is_some()
    }

    pub fn opened(&self) -> Vec<Thread> {
        lock(&self.threads).values().cloned().collect()
    }
}

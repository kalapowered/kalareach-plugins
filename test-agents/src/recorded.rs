// SPDX-License-Identifier: Apache-2.0

//! What the real agent said, as the scripts in `record/` wrote it down.

use serde_json::Value;
use std::collections::HashMap;

pub struct Recorded(Vec<Said>);

struct Said {
    /// The method, and for an answer that of its request.
    name: String,
    kind: Kind,
    body: Value,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// By the screen or the main process.
    Asked,
    /// By the server.
    Said,
    /// By the server.
    Answered,
}

impl Recorded {
    /// From whole recordings, and for a message that is in several of them the first counts.
    pub fn read(scenes: &[&str]) -> Recorded {
        let mut said = Vec::new();
        for scene in scenes {
            let mut asked = HashMap::new();
            for line in scene.lines() {
                let mut line: Value = serde_json::from_str(line).expect("a recording is JSON");
                let mut message = line["message"].take();
                let (id, method) = (message["id"].to_string(), message["method"].as_str());
                match method.map(str::to_owned) {
                    Some(name) if line["from"] == "server" => {
                        let body = message["params"].take();
                        said.push(Said { name, kind: Kind::Said, body });
                    }
                    Some(name) => {
                        asked.insert(id, name.clone());
                        let body = message["params"].take();
                        said.push(Said { name, kind: Kind::Asked, body });
                    }
                    None if line["from"] == "server" => {
                        let Some(name) = asked.remove(&id) else { continue };
                        said.push(Said { name, kind: Kind::Answered, body: message });
                    }
                    None => {}
                }
            }
        }
        Recorded(said)
    }

    /// What a message of the server's carries.
    pub fn says(&self, name: &str) -> Value {
        self.find(name, |said| said.kind == Kind::Said)
            .unwrap_or_else(|| panic!("never recorded: {name}"))
    }

    /// What a request to the server carries.
    pub fn asks(&self, name: &str) -> Value {
        self.find(name, |said| said.kind == Kind::Asked)
            .unwrap_or_else(|| panic!("never recorded: {name}"))
    }

    /// The same, for the message about an item of this type.
    pub fn item(&self, name: &str, kind: &str) -> Value {
        self.find(name, |said| said.body["item"]["type"] == kind)
            .unwrap_or_else(|| panic!("never recorded: {name} of {kind}"))
    }

    /// The answer to a request: the result, or where the real server only ever refused, the error.
    pub fn answer(&self, name: &str) -> Option<Result<Value, Value>> {
        let of = |field: &str| {
            let mut body = self
                .find(name, |said| said.kind == Kind::Answered && said.body.get(field).is_some())?;
            Some(body[field].take())
        };
        of("result").map(Ok).or_else(|| of("error").map(Err))
    }

    fn find(&self, name: &str, fits: impl Fn(&Said) -> bool) -> Option<Value> {
        let found = self.0.iter().find(|said| said.name == name && fits(said))?;
        Some(found.body.clone())
    }
}

/// Puts other values into a recorded message. It can't add a field: what the real server never
/// said, a test server doesn't say either.
pub fn with<const N: usize>(mut message: Value, values: [(&str, Value); N]) -> Value {
    for (path, value) in values {
        let place = path.split('.').try_fold(&mut message, |at, field| match at {
            Value::Array(list) => list.get_mut(field.parse::<usize>().ok()?),
            _ => at.get_mut(field),
        });
        *place.unwrap_or_else(|| panic!("the real one has no {path}")) = value;
    }
    message
}

/// Changes every text in a message.
pub fn reword(message: &mut Value, change: &impl Fn(&str) -> Option<String>) {
    match message {
        Value::String(text) => {
            if let Some(new) = change(text) {
                *text = new;
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|one| reword(one, change)),
        Value::Object(fields) => fields.values_mut().for_each(|one| reword(one, change)),
        _ => {}
    }
}

// SPDX-License-Identifier: Apache-2.0

//! The test server gets the requests that the real one was recorded with, in the same order, and
//! must say the same.

use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// All in one conversation, in the order in which they were recorded.
const SCENES: [&str; 23] = [
    "open",
    "talk",
    "run",
    "command-allowed",
    "command-declined",
    "command-cancelled",
    "interrupt-asked",
    "edit",
    "question",
    "plan",
    "steer",
    "steer-late",
    "steer-command",
    "interrupt",
    "queue",
    "main",
    "compact",
    "again",
    "errors",
    "overlap",
    "review",
    "failed",
    "screen-quit",
];

/// What each of them says more or less often, as the time and the computer have it.
const NOW_AND_THEN: [&str; 2] = ["item/commandExecution/outputDelta", "thread/queue/changed"];

#[test]
fn says_what_the_real_one_said() {
    let mut replay = Replay::new();
    let mut wrong = Vec::new();
    for scene in SCENES.iter().filter(|scene| !scene.starts_with("screen")) {
        for difference in replay.scene(scene) {
            wrong.push(format!("{scene}: {difference}"));
        }
    }
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
}

struct Replay {
    server: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    /// Answers by the id of their request, and all else in the order in which it came.
    answers: HashMap<String, Value>,
    said: VecDeque<Value>,
    /// The recorded ids, and the ones that this server gave to the same things.
    ids: HashMap<String, String>,
    /// The same for the places in a list, as they stand in a message.
    cursors: HashMap<String, String>,
    home: PathBuf,
}

impl Replay {
    fn new() -> Replay {
        let home = std::env::temp_dir().join(format!("kr-replay-{}", std::process::id()));
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_codex"))
            .arg("app-server")
            .current_dir(&work)
            .env("HOME", &home)
            .env("CODEX_HOME", home.join(".codex"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (send, lines) = channel();
        let output = BufReader::new(server.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = send.send(serde_json::from_str(&line).unwrap());
            }
        });
        let input = server.stdin.take().unwrap();
        let (answers, said, ids, cursors) = Default::default();
        Replay { server, input, lines, answers, said, ids, cursors, home }
    }

    /// Plays one scene, and gives every difference in what the server says.
    fn scene(&mut self, name: &str) -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("recordings/codex")
            .join(format!("{name}.jsonl"));
        let mut wrong = Vec::new();
        let mut asked = HashMap::new();
        let mut last = 0;
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let line: Value = serde_json::from_str(line).unwrap();
            let real = &line["message"];
            let id = real["id"].to_string();
            let method = real["method"].as_str().unwrap_or_default().to_owned();
            if NOW_AND_THEN.contains(&method.as_str()) {
                continue;
            }
            let at = line["at"].as_u64().unwrap();
            let gap = at - std::mem::replace(&mut last, at);
            if line["from"] != "server" {
                // It waited here for something to go on for a while.
                if gap > 500 {
                    std::thread::sleep(Duration::from_millis(gap));
                }
                asked.insert(id, method);
                let text = self.ours(&real.to_string()) + "\n";
                self.input.write_all(text.as_bytes()).unwrap();
                continue;
            }
            let (what, ours) = if method.is_empty() {
                let what = format!("the answer to {}", asked[&id]);
                (what, self.until(|replay| replay.answers.remove(&id)))
            } else {
                (method, self.until(|replay| replay.said.pop_front()))
            };
            let Some(ours) = ours else {
                wrong.push(format!("{what} never came"));
                return wrong;
            };
            self.learn(real, &ours);
            let real = serde_json::from_str(&self.ours(&real.to_string())).unwrap();
            compare(&what, &real, &ours, &mut wrong);
        }
        wrong
    }

    /// A recorded message with the ids and the folders of this server.
    fn ours(&self, text: &str) -> String {
        let mut text = text.replace("/home/riley", &self.home.to_string_lossy());
        for (real, ours) in self.cursors.iter().chain(&self.ids) {
            text = text.replace(real, ours);
        }
        text
    }

    fn until<T>(&mut self, found: impl Fn(&mut Replay) -> Option<T>) -> Option<T> {
        loop {
            if let Some(found) = found(self) {
                return Some(found);
            }
            let message = self.lines.recv_timeout(Duration::from_secs(8)).ok()?;
            if message["method"].is_null() {
                self.answers.insert(message["id"].to_string(), message);
            } else if NOW_AND_THEN.iter().all(|name| message["method"] != *name) {
                self.said.push_back(message);
            }
        }
    }

    /// Ids are in the same places, so one message is enough to know which belong together.
    fn learn(&mut self, real: &Value, ours: &Value) {
        match (real, ours) {
            (Value::String(real), Value::String(ours)) if real != ours && real.len() > 15 => {
                let id = |text: &str| {
                    text.chars().all(|one| one.is_ascii_alphanumeric() || "-_".contains(one))
                };
                if id(real) && id(ours) {
                    self.ids.entry(real.clone()).or_insert_with(|| ours.clone());
                }
                if real.starts_with("{\"requestedThreadId") {
                    let inside =
                        |text: &str| Value::from(text).to_string().trim_matches('"').to_owned();
                    self.cursors.insert(inside(real), inside(ours));
                }
            }
            (Value::Array(real), Value::Array(ours)) => {
                real.iter().zip(ours).for_each(|(real, ours)| self.learn(real, ours));
            }
            (Value::Object(real), Value::Object(ours)) => {
                for (name, real) in real {
                    self.learn(real, ours.get(name).unwrap_or(&Value::Null));
                }
            }
            _ => {}
        }
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The same fields with the same values. Times, counts and made-up names only have the same type.
fn compare(at: &str, real: &Value, ours: &Value, wrong: &mut Vec<String>) {
    match (real, ours) {
        (Value::Object(real), Value::Object(ours)) => {
            let names: HashSet<&String> = real.keys().chain(ours.keys()).collect();
            for name in names {
                let at = format!("{at}.{name}");
                match (real.get(name), ours.get(name)) {
                    (Some(real), Some(ours)) => compare(&at, real, ours, wrong),
                    (Some(real), None) => wrong.push(format!("{at} is missing, it was {real}")),
                    (_, ours) => wrong.push(format!("{at} is new: {}", ours.unwrap())),
                }
            }
        }
        (Value::Array(real), Value::Array(ours)) if real.len() == ours.len() => {
            for (number, (real, ours)) in real.iter().zip(ours).enumerate() {
                compare(&format!("{at}.{number}"), real, ours, wrong);
            }
        }
        (Value::Number(_), Value::Number(_)) if !at.ends_with("exitCode") => {}
        (Value::String(_), Value::String(_))
            if [
                "Cursor",
                "Revision",
                "revision",
                "processId",
                "path",
                "turn/diff/updated.params.diff",
            ]
            .iter()
            .any(|made_up| at.ends_with(made_up)) => {}
        // The time of the oldest one. Nobody goes that way.
        (Value::String(_), Value::Null) if at.ends_with("thread/list.result.backwardsCursor") => {}
        _ if real == ours => {}
        _ => wrong.push(format!("{at} was {real}, is {ours}")),
    }
}

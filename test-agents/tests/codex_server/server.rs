// SPDX-License-Identifier: Apache-2.0

//! A test server, started as KalaReach starts it, with a home of its own.

use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// For what has to come. It is long because all tests run at once, and maybe on a busy computer.
pub const SOON: Duration = Duration::from_secs(60);

pub struct Server {
    child: Child,
    /// None once it is closed.
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    /// Answers by the id of their request, and all else in the order in which it came.
    pub answers: HashMap<String, Value>,
    pub said: VecDeque<Value>,
    pub home: PathBuf,
    asked: u32,
}

impl Server {
    pub fn start(faults: &str) -> Server {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("kr-codex-{}-{number}", std::process::id()));
        std::fs::create_dir_all(home.join("work")).unwrap();
        Server::start_in(home, faults)
    }

    pub fn start_in(home: PathBuf, faults: &str) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_codex"))
            .arg("app-server")
            .current_dir(home.join("work"))
            .env("HOME", &home)
            .env("CODEX_HOME", home.join(".codex"))
            .env("KR_TEST_AGENT_FAULTS", faults)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (send, lines) = channel();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            let mut line = String::new();
            while output.read_line(&mut line).is_ok_and(|length| length > 0) {
                let _ = send.send(std::mem::take(&mut line));
            }
        });
        let input = child.stdin.take();
        let (answers, said) = Default::default();
        Server { child, input, lines, answers, said, home, asked: 0 }
    }

    /// The same as it was, after its end.
    pub fn again(mut self) -> Server {
        self.end();
        let home = std::mem::take(&mut self.home);
        Server::start_in(home, "")
    }

    pub fn send(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(format!("{text}\n").as_bytes()).unwrap();
    }

    pub fn close(&mut self) {
        self.input = None;
    }

    /// Waits until this finds what it looks for among all that has come.
    pub fn until<T>(
        &mut self,
        wait: Duration,
        found: impl Fn(&mut Server) -> Option<T>,
    ) -> Option<T> {
        let until = Instant::now() + wait;
        loop {
            if let Some(found) = found(self) {
                return Some(found);
            }
            let line = match self.line(until.saturating_duration_since(Instant::now())) {
                Ok(line) => line,
                Err(_) => return None,
            };
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["method"].is_null() {
                self.answers.insert(message["id"].to_string(), message);
            } else {
                self.said.push_back(message);
            }
        }
    }

    /// The next line as it came, with its end if it has one.
    pub fn line(&mut self, wait: Duration) -> Result<String, RecvTimeoutError> {
        self.lines.recv_timeout(wait)
    }

    pub fn ask(&mut self, method: &str, params: Value) -> String {
        self.asked += 1;
        self.send(&json!({ "id": self.asked, "method": method, "params": params }).to_string());
        self.asked.to_string()
    }

    /// Asks, and gives the answer.
    pub fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params);
        let answer = self.until(SOON, |server| server.answers.remove(&id));
        answer.unwrap_or_else(|| panic!("no answer to {method}"))
    }

    /// Opens a conversation, and gives its id.
    pub fn open(&mut self) -> String {
        self.call("initialize", json!({ "clientInfo": { "name": "test", "version": "1" } }));
        let opened = self.call("thread/start", json!({ "cwd": self.home.join("work") }));
        // The last of what comes with it.
        self.hears("thread/started");
        opened["result"]["thread"]["id"].as_str().unwrap().to_owned()
    }

    pub fn say(&mut self, thread: &str, text: &str) -> String {
        let input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
        self.ask("turn/start", json!({ "threadId": thread, "input": input }))
    }

    /// The next message with this name. Those before it are forgotten.
    pub fn hears(&mut self, name: &str) -> Value {
        let found = self.until(SOON, |server| {
            while let Some(message) = server.said.pop_front() {
                if message["method"] == name {
                    return Some(message);
                }
            }
            None
        });
        found.unwrap_or_else(|| panic!("{name} never came"))
    }

    /// Waits for its end, and gives its exit code.
    pub fn ends(&mut self) -> Option<i32> {
        let until = Instant::now() + SOON;
        while Instant::now() < until {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("it goes on");
    }

    fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.end();
        if !self.home.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }
}

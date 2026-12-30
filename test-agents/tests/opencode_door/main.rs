// SPDX-License-Identifier: Apache-2.0
#![cfg(unix)]

//! The door before OpenCode's server: what it hands on, and how it goes wrong.

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Door {
    process: Child,
    address: String,
    folder: PathBuf,
}

impl Door {
    fn open(name: &str, faults: &str) -> Door {
        let folder = std::env::temp_dir().join(format!("kr-door-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut process = Command::new(env!("CARGO_BIN_EXE_opencode"))
            .args(["serve", "--stdio", "--port", "0"])
            .current_dir(&folder)
            .env(
                "KR_TEST_OPENCODE",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/opencode_door/server.py"),
            )
            .env("KR_TEST_AGENT_FAULTS", faults)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let said: Value = serde_json::from_str(&line).unwrap();
        let address = said["url"].as_str().unwrap().strip_prefix("http://").unwrap().to_owned();
        Door { process, address, folder }
    }

    fn ask(&self, method: &str, path: &str) -> TcpStream {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nhost: here\r\ncontent-length: 2\r\n\r\n{{}}")
            .unwrap();
        stream
    }

    /// The body of an answer, once it is over.
    fn body(&self, method: &str, path: &str) -> String {
        let mut answer = String::new();
        self.ask(method, path).read_to_string(&mut answer).unwrap();
        answer.split_once("\r\n\r\n").map_or(answer.clone(), |(_, body)| body.to_owned())
    }

    /// What the server says by itself, up to `last`, or up to the end of the connection.
    fn events(&self, last: &str) -> String {
        let mut stream = self.ask("GET", "/api/event");
        let mut said = Vec::new();
        let mut buffer = [0; 1024];
        while !String::from_utf8_lossy(&said).ends_with(last) {
            match stream.read(&mut buffer).unwrap() {
                0 => break,
                length => said.extend_from_slice(&buffer[..length]),
            }
        }
        let said = String::from_utf8(said).unwrap();
        said.split_once("\r\n\r\n").unwrap().1.to_owned()
    }

    /// What reached the server.
    fn requests(&self) -> String {
        std::fs::read_to_string(self.folder.join("requests")).unwrap()
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

const ONE: &str = "data: {\"type\":\"one\",\"data\":\"one\"}\n\n";
const TWO: &str = "data: {\"type\":\"two\",\"data\":\"two\"}\n\n";
const THREE: &str = "data: {\"type\":\"three\",\"data\":\"three\"}\n\n";

#[test]
fn hands_on_what_has_no_fault() {
    let door = Door::open("plain", "");
    assert_eq!(door.body("GET", "/api/info"), "{\"version\": \"2.7.0\"}");
    assert_eq!(door.events("\"three\"}\n\n"), format!("{ONE}{TWO}{THREE}"));
}

#[test]
fn says_nothing_though_the_server_took_it() {
    let door = Door::open("silent", "session/prompt=silent*1");
    let mut stream = door.ask("POST", "/api/session/ses_1/prompt");
    let began = Instant::now();
    while door.requests().is_empty() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(door.requests(), "POST /api/session/ses_1/prompt\n");
    stream.set_read_timeout(Some(Duration::from_millis(700))).unwrap();
    assert!(stream.read(&mut [0]).is_err());
    assert!(!door.body("POST", "/api/session/ses_1/prompt").is_empty());
}

#[test]
fn ends_the_connection_before_the_server_knows() {
    let door = Door::open("cut", "session/prompt=cut*1");
    assert_eq!(door.body("POST", "/api/session/ses_1/prompt"), "");
    door.body("GET", "/api/info");
    assert_eq!(door.requests(), "GET /api/info\n");
}

#[test]
fn says_an_event_twice_and_ends_in_the_middle_of_one() {
    let door = Door::open("events", "event/one=twice event/three=cut");
    let half = &THREE[..THREE.len() / 2];
    assert_eq!(door.events("nothing"), format!("{ONE}{ONE}{TWO}{half}"));
}

#[test]
fn answers_late_large_or_with_an_error() {
    let door = Door::open("late", "info=late:800 session/message=big:17 session/inbox=error");
    let began = Instant::now();
    assert_eq!(door.body("GET", "/api/info"), "{\"version\": \"2.7.0\"}");
    assert!(began.elapsed() >= Duration::from_millis(800));
    let large = door.body("GET", "/api/session/ses_1/message?limit=200");
    assert!(large.len() > 17 << 20);
    assert!(serde_json::from_str::<Value>(&large).is_ok());
    let mut answer = String::new();
    door.ask("GET", "/api/session/ses_1/inbox").read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 500 "));
}

#[test]
fn dies_when_a_question_comes() {
    let mut door = Door::open("dies", "event/two=die");
    assert_eq!(door.events("nothing"), ONE);
    assert_eq!(door.process.wait().unwrap().code(), Some(1));
}

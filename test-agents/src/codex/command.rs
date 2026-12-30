// SPDX-License-Identifier: Apache-2.0

//! The commands that the agent runs. They really run, because a test looks at what they did.

use super::server::Server;
use super::turn::{Item, Nudge};
use crate::now;
use crate::recorded::with;
use serde_json::{Value, json};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What comes sooner than this is only in the whole output at the end, as with the real one.
const FIRST: Duration = Duration::from_millis(200);

pub struct Running {
    child: Mutex<Child>,
}

impl Running {
    /// Ends it and all that it started.
    pub fn stop(&self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if cfg!(unix) {
            let group = format!("-{}", child.id());
            let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
        } else {
            let _ = child.kill();
        }
    }
}

/// The command as the real one writes it down, with the shell around it.
pub fn shown(command: &str) -> String {
    let quoted = if command.contains('\'') {
        let mut quoted = String::from("\"");
        for letter in command.chars() {
            if matches!(letter, '"' | '\\' | '$' | '`') {
                quoted.push('\\');
            }
            quoted.push(letter);
        }
        quoted + "\""
    } else {
        format!("'{command}'")
    };
    if cfg!(windows) {
        format!("powershell.exe -Command {quoted}")
    } else {
        format!("/bin/bash -lc {quoted}")
    }
}

fn shell(command: &str) -> Command {
    if cfg!(windows) {
        let mut shell = Command::new("powershell.exe");
        shell.args(["-NoProfile", "-Command", command]);
        return shell;
    }
    let mut shell = Command::new("sh");
    shell.args(["-c", command]);
    // A group of its own, so that all of it can be ended.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    shell
}

/// Starts it. The item is over when the command is, also when the turn was stopped before.
pub fn start(server: &Arc<Server>, item: Item, command: &str, over: Sender<Nudge>) {
    let cwd = server.with(&item.thread, |thread| thread.settings["cwd"].clone());
    let (mut reader, writer) = std::io::pipe().expect("a pipe");
    let mut shell = shell(command);
    shell
        .current_dir(cwd.as_str().unwrap_or("."))
        .stdin(Stdio::null())
        .stdout(writer.try_clone().expect("a second end of the pipe"))
        .stderr(writer);
    let child = shell.spawn().unwrap_or_else(|why| panic!("{command}: {why}"));
    // Otherwise this holds the pipe open too, and it never ends.
    drop(shell);
    let running = Arc::new(Running { child: Mutex::new(child) });
    server.with(&item.thread, |thread| thread.commands.push(running.clone()));
    let server = server.clone();
    std::thread::spawn(move || {
        let began = Instant::now();
        let mut output = Vec::new();
        let mut piece = vec![0; 64 << 10];
        while let Ok(length @ 1..) = reader.read(&mut piece) {
            output.extend_from_slice(&piece[..length]);
            if began.elapsed() > FIRST {
                item.output(&server, &String::from_utf8_lossy(&piece[..length]));
            }
        }
        let code = loop {
            let ended = running.child.lock().unwrap_or_else(PoisonError::into_inner).try_wait();
            if let Some(status) = ended.expect("a child of this process") {
                break status.code().unwrap_or(143);
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        server.with(&item.thread, |thread| {
            thread.commands.retain(|other| !Arc::ptr_eq(other, &running));
        });
        let output = String::from_utf8_lossy(&output).into_owned();
        item.over(&server, &output, code);
        // The turn may be long gone.
        let _ = over.send(Nudge::Over);
    });
}

impl Item {
    pub fn output(&self, server: &Server, piece: &str) {
        let name = "item/commandExecution/outputDelta";
        let said = with(
            server.shapes.says(name),
            [
                ("threadId", json!(self.thread)),
                ("turnId", json!(self.turn)),
                ("itemId", self.value["id"].clone()),
                ("delta", json!(piece)),
            ],
        );
        server.say(name, said);
    }

    pub fn over(self, server: &Server, output: &str, code: i32) {
        let took = now::ms() - self.value["startedAtMs"].as_u64().unwrap_or_default();
        let output = if output.is_empty() { Value::Null } else { json!(output) };
        self.complete(
            server,
            [
                ("status", json!(if code == 0 { "completed" } else { "failed" })),
                ("aggregatedOutput", output),
                ("exitCode", json!(code)),
                ("durationMs", json!(took)),
            ],
        );
    }
}

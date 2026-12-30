// SPDX-License-Identifier: Apache-2.0

//! The commands that the agent runs, and what it says about them.

use super::server::Server;
use super::turn::{Item, Nudge};
use crate::now;
use crate::recorded::with;
use crate::run::{self, Running};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// What comes sooner than this is only in the whole output at the end, as with the real one.
const FIRST: Duration = Duration::from_millis(200);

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

/// Starts it. The item is over when the command is, also when the turn was stopped before.
pub fn start(server: &Arc<Server>, item: Item, command: &str, over: Sender<Nudge>) {
    let cwd = server.with(&item.thread, |thread| thread.settings["cwd"].clone());
    let folder = Path::new(cwd.as_str().unwrap_or("."));
    let began = Instant::now();
    let (says, to) = (item.clone(), server.clone());
    let piece = move |piece: &[u8]| {
        if began.elapsed() > FIRST {
            says.output(&to, &String::from_utf8_lossy(piece));
        }
    };
    let (thread, to) = (item.thread.clone(), server.clone());
    let over = move |running: &Arc<Running>, output: &str, code| {
        to.with(&item.thread, |thread| {
            thread.commands.retain(|other| !Arc::ptr_eq(other, running));
        });
        item.over(&to, output, code);
        // The turn may be long gone.
        let _ = over.send(Nudge::Over);
    };
    // In one go, or a command that ends at once would be gone before it is in the list.
    server.with(&thread, |thread| thread.commands.push(run::start(command, folder, piece, over)));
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

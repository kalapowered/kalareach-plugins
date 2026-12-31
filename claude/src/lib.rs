// SPDX-License-Identifier: Apache-2.0

//! Claude Code, through its own hooks and transcript.
//!
//! A session's environment names a plugin folder of ours (see `claude.toml`), so every Claude Code
//! that is started there runs `kr hook claude`. An instance per Claude Code process turns those
//! hooks and the transcript into the conversation, the state and the questions. What a phone writes
//! is typed into the terminal.

mod args;
mod ask;
mod asking;
mod behind;
mod catalog;
mod dialog;
mod drive;
mod fields;
mod first_start;
mod follow;
mod held;
mod limit;
mod live;
mod moved;
mod page;
mod palette;
mod pane;
mod past;
mod say;
mod screen;
mod sessions;
mod shown;
mod signin;
mod text;
mod tools;
mod transcript;
mod version;
mod watch;
mod whole;
mod yes_no;

use follow::{Follow, KEPT, KEPT_BEFORE};
use kr_plugin::api::Role;
use kr_plugin::api::call::{Answer, Call};
use kr_plugin::sync::mpsc;
use kr_plugin::{Event, Events, Hook, Started};

kr_plugin::plugin!(
    manifest: "../claude.toml",
    files: ["files/plugin.json", "files/hooks.json"],
    start: start,
    call: call,
);

async fn start(started: Started) {
    let Started { cx, mut events, start, saved, .. } = started;
    let Role::Program(program) = start.role else { return };
    let (mail, mut inbox) = mpsc::unbounded_channel();
    let new = || Follow::new(cx.clone(), mail.downgrade(), &start.host);
    let mut follow = new();
    let mut behind = false;
    let mut first = None;
    if !saved.is_empty() && matches!(program.saved, Some(KEPT | KEPT_BEFORE)) {
        follow.restore(&saved, program.saved == Some(KEPT_BEFORE)).await;
        // One in a pane goes on there.
        behind = follow.behind.is_some();
    } else if program.front.is_none() {
        let Some(begun) = begins(&mut events).await else { return };
        first = begun;
        behind = first.is_some() && follow.is_behind().await;
    }
    if behind && cx.front().is_none() {
        if !follow.run_behind(first.take(), &mut inbox, &mut events).await {
            return;
        }
        // Its whole conversation is followed from here on.
        follow = new();
    }
    follow.run(first, inbox, events).await;
}

/// Waits for the first sign of a Claude Code that isn't in front: its hook, or none if it comes to
/// the front before that. None: it has ended.
async fn begins(events: &mut Events) -> Option<Option<Hook>> {
    loop {
        match events.next().await? {
            Event::Hook(hook) => return Some(Some(hook)),
            Event::Front => return Some(None),
            Event::Ended => return None,
            _ => {}
        }
    }
}

fn call(call: Call) -> Answer {
    match call {
        Call::Opens { words } => Answer::Yes { yes: !args::prints_only(&words) },
        Call::OnlySets { words, wrapped } => {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            Answer::Yes { yes: args::only_settings(&words, wrapped) }
        }
        _ => Answer::Unknown,
    }
}

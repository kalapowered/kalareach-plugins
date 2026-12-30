// SPDX-License-Identifier: Apache-2.0

//! Codex, through a private app server.
//!
//! `codex` in a session starts this plugin in the terminal (`stand_in`). It has an app server of its
//! own started and Codex's screen, and stands between them (`relay`). The same plugin in the main
//! process joins it (`link`), may come and go, and turns what the server says into the session's
//! conversation (`follow`). What a person does on a phone goes the same way back (`act`).

mod act;
mod args;
mod asks;
mod events;
mod files;
mod follow;
mod history;
mod items;
mod link;
mod menus;
mod output;
mod palette;
mod plain;
mod queue;
mod relay;
mod requests;
mod sandbox;
mod settings;
mod shared;
mod stand_in;
mod waiting;
mod words;

use kr_plugin::Started;
use kr_plugin::api::Role;
use kr_plugin::api::call::{Answer, Call};

kr_plugin::plugin!(manifest: "../codex.toml", start: start, call: call);

async fn start(started: Started) {
    match started.start.role.clone() {
        Role::Program(program) => follow::run(started, &program).await,
        Role::StandIn(about) => {
            let Started { events, start, .. } = started;
            let home = start.host.config.get("CODEX_HOME").map(String::as_str);
            stand_in::run(about, home, events).await;
        }
    }
}

fn call(call: Call) -> Answer {
    match call {
        Call::Opens { words } => Answer::Yes { yes: args::opens(&words) },
        Call::OnlySets { words, wrapped } => {
            Answer::Yes { yes: args::only_settings(&words, wrapped) }
        }
        _ => Answer::Unknown,
    }
}

/// Paths are read by the rules of the computer that a plugin has begun on, so a test of one needs
/// an instance that has.
#[cfg(test)]
fn begun() -> kr_plugin::testing::Kr {
    let idle = kr_plugin::Plugin { start: |_| {}, call: kr_plugin::no_calls };
    kr_plugin::testing::Kr::new(idle, kr_plugin::testing::program("codex")).start()
}

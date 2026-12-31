// SPDX-License-Identifier: Apache-2.0

//! OpenCode, through a private server of its own.
//!
//! `opencode` in a session starts this plugin in the terminal (`run`). It has OpenCode's server
//! started (`server`) and its screen, and hears what the screen asks the server for (`requests`).
//! The same plugin in the main process joins it (`link`), may come and go, talks to the same server
//! and turns what it says into the session's conversation (`follow`). What a person does on a phone
//! goes to the server's API (`act`), and the screen at the computer follows.

mod act;
mod api;
mod args;
mod asks;
mod calls;
mod events;
mod follow;

mod history;
mod items;
mod link;
mod lists;
mod palette;
mod plain;
mod prepare;
mod queue;
mod reports;
mod requests;
mod run;
mod runs;
mod screen;
mod server;
mod shared;
mod turns;
mod version;
mod waiting;

use kr_plugin::Started;
use kr_plugin::api::Role;
use kr_plugin::api::call::{Answer, Call};

kr_plugin::plugin!(manifest: "../opencode.toml", start: start, call: call);

async fn start(started: Started) {
    match started.start.role.clone() {
        Role::Program(program) => follow::run(started, &program).await,
        Role::StandIn(stand_in) => run::run(started, stand_in).await,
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
    let idle = kr_plugin::Plugin { start: |_| {}, ..plugin() };
    kr_plugin::testing::Kr::new(idle, kr_plugin::testing::program("opencode")).start()
}

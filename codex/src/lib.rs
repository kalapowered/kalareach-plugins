// SPDX-License-Identifier: Apache-2.0

//! Codex, through an app server of its own: `kr codex` stands between that and Codex's screen, and
//! passes on to the main process what both say.

mod args;
mod link;
mod relay;
mod settings;
mod stand_in;

use kr_plugin::Started;
use kr_plugin::api::Role;

kr_plugin::plugin!(manifest: "../codex.toml", start: start);

async fn start(started: Started) {
    let Started { events, start, .. } = started;
    match start.role {
        Role::StandIn(about) => stand_in::run(about, &start.host.home, events).await,
        // `kr` follows Codex in the main process by itself until that has moved here too.
        Role::Program(_) => {}
    }
}

// SPDX-License-Identifier: Apache-2.0

//! Codex 0.180.0: `codex app-server`, which works, and `codex --remote`, the screen in front of it.

mod command;
mod requests;
mod server;
mod shapes;
mod thread;
mod turn;

use std::process::ExitCode;

pub fn main(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => println!("codex-cli 0.180.0"),
        Some("app-server") => server::serve(),
        // Without KalaReach between them there is nothing to test.
        _ => println!("This is plain codex: {}", args.join(" ")),
    }
    ExitCode::SUCCESS
}

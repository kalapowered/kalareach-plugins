// SPDX-License-Identifier: Apache-2.0

//! Claude Code 2.1.358: the program at the desk, with its hooks, its transcript and its dialogs.
//!
//! A fault (see [`crate::faults`]) has the name `hook/PermissionRequest` or `record/text`: the
//! names behind the slash are those in `recordings/claude.json`.

mod app;
mod commands;
mod dialog;
mod hooks;
mod keys;
mod options;
mod page;
mod print;
mod session;
mod shapes;
mod tools;
mod turn;

use options::Options;
use std::process::ExitCode;

pub const VERSION: &str = "2.1.358";

pub fn main(args: &[String]) -> ExitCode {
    let options = Options::read(args);
    if options.version {
        println!("{VERSION} (Claude Code)");
        ExitCode::SUCCESS
    } else if options.print {
        print::run(&options)
    } else {
        app::run(options)
    }
}

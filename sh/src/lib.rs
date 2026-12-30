// SPDX-License-Identifier: Apache-2.0

//! The plain shells: sh, dash, ash, ksh. Without marks of ours, so their screen shows.

mod start;

use kr_plugin::api::call::{Answer, Call};
use kr_shell::start::Here;
use kr_shell::{posix, text};

kr_plugin::plugin!(manifest: "../sh.toml", files: ["scripts/start.sh"], call: call);

fn call(call: Call) -> Answer {
    match call {
        Call::StartFiles { shell, os, folders, env } => {
            Here::new(folders, env).map_or(Answer::Unknown, |here| start::files(&shell, os, &here))
        }
        Call::ReadAgain { file, .. } => text(format!(". {file}")),
        other => posix::answer(other, posix::quote),
    }
}

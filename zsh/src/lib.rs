// SPDX-License-Identifier: Apache-2.0

//! zsh.

use kr_plugin::api::call::{Answer, Call};
use kr_shell::printed::{self, Case};
use kr_shell::{posix, words};

kr_plugin::plugin!(manifest: "../zsh.toml", call: call);

fn call(call: Call) -> Answer {
    match call {
        Call::Aliases { printed, history, .. } => aliases(&printed, &history),
        other => posix::answer(other),
    }
}

/// Each name and each meaning is ended by a zero byte.
fn aliases(printed: &str, history: &str) -> Answer {
    // Two that zsh has before anyone defines one.
    let own = |name: &str| matches!(name, "run-help" | "which-command");
    let defined = printed::pairs(printed).filter(|(name, _)| !own(name));
    // `: 1700000000:0;git status` when it keeps the times.
    let lines = history.lines().map(|line| match line.split_once(';') {
        Some((time, ran)) if time.starts_with(": ") => ran,
        _ => line,
    });
    printed::aliases(|line| words::split(line, &words::POSIX), Case::Exact, defined, lines)
}

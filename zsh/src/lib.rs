// SPDX-License-Identifier: Apache-2.0

//! zsh.

mod start;

use kr_plugin::api::call::{Answer, Call};
use kr_shell::printed::{self, Case};
use kr_shell::start::Here;
use kr_shell::{posix, words};

kr_plugin::plugin!(
    manifest: "../zsh.toml",
    files: ["scripts/join.zsh", "scripts/marks.zsh", "scripts/start.zsh"],
    call: call,
);

fn call(call: Call) -> Answer {
    match call {
        Call::Aliases { printed, history, .. } => aliases(&printed, &history),
        Call::StartFiles { os, folders, env, .. } => {
            Here::new(folders, env).map_or(Answer::Unknown, |here| start::files(os, &here))
        }
        other => posix::answer(other, quote),
    }
}

/// A line end in the name of a folder would run the line in two parts.
fn quote(text: &str) -> String {
    posix::quote_as_numbers(text, |c| !c.is_control())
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

// SPDX-License-Identifier: Apache-2.0

//! bash, also the one that comes with Git for Windows.

mod start;

use kr_plugin::api::call::{Answer, Call};
use kr_shell::printed::{self, Case};
use kr_shell::start::Here;
use kr_shell::{posix, text, words};

kr_plugin::plugin!(
    manifest: "../bash.toml",
    files: ["scripts/join.bash", "scripts/marks.bash", "scripts/start.bash"],
    call: call,
);

fn call(call: Call) -> Answer {
    match call {
        Call::Quote { word, .. } => text(quote(&word)),
        Call::ToRun { program, .. } => text(quote(&program)),
        Call::GoTo { folder, .. } => text(format!("cd {}", quote(&folder))),
        Call::Aliases { printed, history, .. } => aliases(&printed, &history),
        Call::StartFiles { shell, os, folders, env } => {
            Here::new(folders, env).map_or(Answer::Unknown, |here| start::files(&shell, os, &here))
        }
        other => posix::answer(other),
    }
}

/// Where the locale says nothing, as over some connections, the line editor of bash takes a byte
/// outside ASCII for a key held with Alt, and one of those ends the line. So such bytes go in as
/// their numbers.
fn quote(text: &str) -> String {
    let plain = |byte: &u8| matches!(byte, b' '..=b'~');
    if text.bytes().all(|byte| plain(&byte)) {
        return posix::quote(text);
    }
    let mut word = String::new();
    for run in text.as_bytes().chunk_by(|a, b| plain(a) == plain(b)) {
        if plain(&run[0]) {
            word.push_str(&posix::quote(&String::from_utf8_lossy(run)));
        } else {
            word.push_str("$'");
            word.extend(run.iter().map(|byte| format!("\\x{byte:02x}")));
            word.push('\'');
        }
    }
    word
}

/// `alias gs='git status'`, and `'it'\''s'` for a quote.
fn aliases(printed: &str, history: &str) -> Answer {
    let words = printed::words(printed, false).into_iter();
    let pair = |word: String| {
        let (name, means) = word.split_once('=')?;
        Some((name.to_owned(), means.to_owned()))
    };
    // The times stand on lines of their own.
    let lines = history.lines().filter(|line| !line.starts_with('#'));
    printed::aliases(
        |line| words::split(line, &words::POSIX),
        Case::Exact,
        words.filter_map(pair),
        lines,
    )
}

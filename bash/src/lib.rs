// SPDX-License-Identifier: Apache-2.0

//! bash, also the one that comes with Git for Windows.

mod start;

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call, Launch};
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
        Call::Aliases { printed, history, .. } => aliases(&printed, &history),
        Call::StartFiles { shell, os, folders, env } => {
            Here::new(folders, env).map_or(Answer::Unknown, |here| start::files(&shell, os, here))
        }
        Call::Launch { os: Os::Windows, login, .. } => Answer::Launch(git_bash(login)),
        other => posix::answer(other, quote),
    }
}

/// Its windows are login shells, and their profile would go to the home folder. Left alone, the title
/// of the window is the file of the shell.
fn git_bash(login: bool) -> Launch {
    let mut launch = Launch { titles: vec!["bash.exe".to_owned()], ..Launch::default() };
    if login {
        launch.args = vec!["--login".to_owned(), "-i".to_owned()];
        launch.env.insert("CHERE_INVOKING".to_owned(), "1".to_owned());
    }
    launch
}

/// Where the locale says nothing, as over some connections, the line editor of bash takes a byte
/// outside ASCII for a key held with Alt, and one of those ends the line. So such bytes go in as
/// their numbers.
fn quote(text: &str) -> String {
    posix::quote_as_numbers(text, |c| matches!(c, ' '..='~'))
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

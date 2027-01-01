// SPDX-License-Identifier: Apache-2.0

//! bash, also the one that comes with Git for Windows.

mod start;

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call, Launch};
use kr_shell::printed::{self, Case};
use kr_shell::start::Here;
use kr_shell::{posix, words};
use std::collections::BTreeMap;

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
        Call::Launch { os: Os::Windows, login, env, .. } => Answer::Launch(git_bash(login, &env)),
        Call::Shown { line, .. } => Answer::Text { text: shown(&line) },
        other => posix::answer(other, quote),
    }
}

/// Which variables Git Bash doesn't write anew for a program of Windows.
const AS_IT_IS: &str = "MSYS2_ENV_CONV_EXCL";

fn git_bash(login: bool, env: &BTreeMap<String, String>) -> Launch {
    let mut launch = Launch::default();
    // join.bash puts this in front of what the person has there, which the programs of the session get.
    if let Some(theirs) = env.get(AS_IT_IS).and_then(|all| all.strip_prefix("*;KR_;")) {
        launch.env.insert(AS_IT_IS.to_owned(), theirs.to_owned());
    }
    // Where somebody types `kr`, Git Bash gives it PWD as `C:/Users/me`, and bash would keep that: in
    // the prompt instead of `~`, and in a PATH made with $PWD, which breaks at the colon. Without a
    // folder in it, bash looks for itself where it is.
    launch.env.insert("PWD".to_owned(), String::new());
    if login {
        // Its windows are login shells, and their profile would go to the home folder.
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

/// `'J'$'\xc3\xb6''rg'` from above as `'Jörg'`. What isn't text stays as it is.
fn shown(line: &str) -> String {
    let mut shown = String::new();
    let mut rest = line;
    while let Some((before, numbers)) = rest.split_once("$'\\x") {
        shown.push_str(before);
        let Some((text, after)) = numbers.split_once('\'').and_then(|(numbers, after)| {
            let byte = |number| u8::from_str_radix(number, 16).ok();
            let bytes = numbers.split("\\x").map(byte).collect::<Option<Vec<u8>>>()?;
            // A line end would break the row in two, and a quote would end the word.
            let plain = |text: &String| !text.contains(|c: char| c.is_control() || c == '\'');
            Some((String::from_utf8(bytes).ok().filter(plain)?, after))
        }) else {
            shown.push_str("$'\\x");
            rest = numbers;
            continue;
        };
        // One pair of quotes around it all.
        if shown.ends_with('\'') {
            shown.pop();
        } else {
            shown.push('\'');
        }
        shown.push_str(&text);
        rest = after.strip_prefix('\'').unwrap_or_else(|| {
            shown.push('\'');
            after
        });
    }
    shown + rest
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

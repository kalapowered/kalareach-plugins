// SPDX-License-Identifier: Apache-2.0

//! How sh, zsh and bash read a line, and fish too as far as this goes.

use crate::{block, printed, text, words};
use kr_plugin_api::call::{Answer, Call, Launch};

/// What they all answer alike. `quote` writes a word as this shell reads it.
pub fn answer(call: Call, quote: fn(&str) -> String) -> Answer {
    match call {
        Call::Quote { word, .. } => text(quote(&word)),
        Call::ToRun { program, .. } => text(quote(&program)),
        Call::GoTo { folder, .. } => text(format!("cd {}", quote(&folder))),
        Call::Refused { shell, printed } => {
            Answer::Maybe { text: printed::refused(&shell, &printed) }
        }
        Call::Open { text, .. } => Answer::Yes { yes: block::open(&text) },
        Call::ReadAgain { file, .. } => text(format!("source {file}")),
        Call::Split { line, .. } => words::split(&line, &words::POSIX).into(),
        // As any program is started, and a login shell with a "-" before its name.
        Call::Launch { .. } => Answer::Launch(Launch::default()),
        _ => Answer::Unknown,
    }
}

/// A quote and a backslash stand outside the quotes. fish reads `\\` and `\'` between them and
/// the others don't, so this is what all of them read alike, also a shell that isn't the one we
/// take it for.
pub fn quote(text: &str) -> String {
    let mut word = String::from("'");
    for c in text.chars() {
        match c {
            '\'' | '\\' => word.extend(['\'', '\\', c, '\'']),
            c => word.push(c),
        }
    }
    word.push('\'');
    word
}

/// The same, with `$'\x0a'` for the characters that a line can't have in it as they are: the bytes of
/// each as numbers. sh has no such words, and fish has its own.
pub fn quote_as_numbers(text: &str, can_stay: fn(&char) -> bool) -> String {
    let mut word = String::new();
    let chars: Vec<char> = text.chars().collect();
    for run in chars.chunk_by(|a, b| can_stay(a) == can_stay(b)) {
        let run = String::from_iter(run);
        if run.starts_with(|c| can_stay(&c)) {
            word.push_str(&quote(&run));
        } else {
            let numbers: String = run.bytes().map(|byte| format!("\\x{byte:02x}")).collect();
            word.push_str(&format!("$'{numbers}'"));
        }
    }
    if word.is_empty() { quote("") } else { word }
}

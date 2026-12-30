// SPDX-License-Identifier: Apache-2.0

//! The check of a shell's quoting finds one that is right and one that is wrong.

#![cfg(unix)]

use kr_plugin::api::call::{Answer, Call};
use kr_plugin::testing::check_quoting;
use kr_plugin::{Plugin, begin};

fn answers(call: Call, quote: fn(&str) -> String) -> Answer {
    let text = match call {
        Call::Quote { word, .. } => quote(&word),
        Call::ToRun { program, .. } => quote(&program),
        Call::GoTo { folder, .. } => format!("cd -- {}", quote(&folder)),
        _ => return Answer::Unknown,
    };
    Answer::Text { text }
}

fn plugin(call: fn(Call) -> Answer) -> Plugin {
    Plugin { start: |_| begin(async {}), call }
}

#[test]
fn a_word_in_single_quotes_is_read_as_it_is() {
    let right = |call| answers(call, |word| format!("'{}'", word.replace('\'', r"'\''")));
    assert!(check_quoting(&plugin(right), "sh"));
}

#[test]
#[should_panic(expected = "sh read")]
fn a_quote_that_closes_too_early_is_found() {
    let wrong = |call| answers(call, |word| format!("'{word}'"));
    check_quoting(&plugin(wrong), "sh");
}

#[test]
#[should_panic(expected = "sh read")]
fn double_quotes_are_not_enough() {
    let wrong = |call| answers(call, |word| format!("\"{}\"", word.replace('"', "\\\"")));
    check_quoting(&plugin(wrong), "sh");
}

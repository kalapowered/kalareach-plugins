// SPDX-License-Identifier: Apache-2.0

use kr_plugin::api::call::{Answer, Call};
use kr_plugin::testing::check_quoting;

/// A folder or a program that somebody else named is only gone to or run: nothing in its name runs.
#[test]
fn a_nasty_name_is_only_a_name() {
    let here = check_quoting(&kr_bash::plugin(), "bash");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no bash on this computer");
}

/// The row of a command has the names that were written as numbers as people read them.
#[test]
fn a_row_shows_a_name_as_people_read_it() {
    let ask = kr_bash::plugin().call;
    let text = |call| match ask(call) {
        Answer::Text { text } => text,
        other => panic!("{other:?}"),
    };
    let shell = || "bash".to_owned();
    for (name, shows) in [
        ("/home/Jörg Müller", "'/home/Jörg Müller'"),
        ("Übersicht", "'Übersicht'"),
        ("it's a café", r"'it'\''s a café'"),
        // Neither is text for a row.
        ("a\nb", r"'a'$'\x0a''b'"),
        ("a\u{1b}ö", r"'a'$'\x1b\xc3\xb6'"),
    ] {
        let line = text(Call::Quote { shell: shell(), word: name.to_owned() });
        assert_eq!(text(Call::Shown { shell: shell(), line }), shows);
    }
    let by_hand = r"echo $'\x27' $'\xff' $'\x";
    assert_eq!(text(Call::Shown { shell: shell(), line: by_hand.to_owned() }), by_hand);
}

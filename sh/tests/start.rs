// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call, StartFile};
use kr_plugin::testing::check_start;

fn asked(shell: &str, os: Os, env: &[(&str, &str)]) -> (Vec<StartFile>, Vec<String>) {
    let pairs = |pairs: &[(&str, &str)]| {
        pairs.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect()
    };
    let folders = pairs(&[("home", "/home/lin"), ("root", "/home/lin/.kalareach")]);
    let call = Call::StartFiles { shell: shell.to_owned(), os, folders, env: pairs(env) };
    match (kr_sh::plugin().call)(call) {
        Answer::StartFiles { files, signs } => (files, signs),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_line_loads_our_script_and_is_quiet_without_it() {
    let here = check_start(&kr_sh::plugin(), "sh");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no sh on this computer");
}

#[test]
fn only_a_login_says_who_uses_it() {
    let (files, signs) = asked("dash", Os::Linux, &[]);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].paths, ["/home/lin/.profile"]);
    assert!(files[0].line.contains("start.sh"));
    assert_eq!(signs, [""; 0]);
    assert_eq!(asked("ksh", Os::Linux, &[]).0, []);
    assert_eq!(asked("sh", Os::Windows, &[]).0, []);
}

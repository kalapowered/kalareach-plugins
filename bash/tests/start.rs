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
    match (kr_bash::plugin().call)(call) {
        Answer::StartFiles { files, signs } => (files, signs),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_line_loads_our_script_and_is_quiet_without_it() {
    let here = check_start(&kr_bash::plugin(), "bash");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no bash on this computer");
}

#[test]
fn a_mac_has_a_file_for_logins_too() {
    let (linux, signs) = asked("bash", Os::Linux, &[]);
    assert_eq!(linux.len(), 1);
    assert_eq!(linux[0].paths, ["/home/lin/.bashrc"]);
    assert!(linux[0].line.contains("start.bash"));
    assert_eq!(signs, ["/home/lin/.bashrc", "/home/lin/.bash_profile"]);
    let (mac, _) = asked("bash", Os::Mac, &[]);
    assert_eq!(mac.len(), 2);
    assert_eq!((&mac[0].paths, &mac[0].line), (&linux[0].paths, &linux[0].line));
    let login = ["/home/lin/.bash_profile", "/home/lin/.bash_login", "/home/lin/.profile"];
    assert_eq!(mac[1].paths, login);
    // An earlier setup can have put the line there.
    assert_eq!(linux[0].before, login);
    // Plain sh reads the last of them too.
    assert!(mac[1].line.contains("start.sh"));
    assert_eq!(asked("rbash", Os::Mac, &[]).0, []);
}

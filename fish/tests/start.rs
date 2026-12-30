// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call, StartFile};
use kr_plugin::testing::check_start;

fn asked(os: Os, env: &[(&str, &str)]) -> (Vec<StartFile>, Vec<String>) {
    let pairs = |pairs: &[(&str, &str)]| {
        pairs.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect()
    };
    let folders = pairs(&[("home", "/home/lin"), ("root", "/home/lin/.kalareach")]);
    let call = Call::StartFiles { shell: "fish".to_owned(), os, folders, env: pairs(env) };
    match (kr_fish::plugin().call)(call) {
        Answer::StartFiles { files, signs } => (files, signs),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_line_loads_our_script_and_is_quiet_without_it() {
    let here = check_start(&kr_fish::plugin(), "fish");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no fish on this computer");
}

#[test]
fn it_is_a_file_of_its_own_and_the_settings_say_who_uses_fish() {
    let (files, signs) = asked(Os::Linux, &[]);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].paths, ["/home/lin/.config/fish/conf.d/kalareach.fish"]);
    assert_eq!(signs, ["/home/lin/.config/fish"]);
    let (files, signs) = asked(Os::Mac, &[("XDG_CONFIG_HOME", "/home/lin/set")]);
    assert_eq!(files[0].paths, ["/home/lin/set/fish/conf.d/kalareach.fish"]);
    assert_eq!(signs, ["/home/lin/set/fish"]);
    assert_eq!(asked(Os::Windows, &[]).0, []);
}

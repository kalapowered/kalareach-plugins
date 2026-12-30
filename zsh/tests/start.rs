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
    let call = Call::StartFiles { shell: "zsh".to_owned(), os, folders, env: pairs(env) };
    match (kr_zsh::plugin().call)(call) {
        Answer::StartFiles { files, signs } => (files, signs),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_line_loads_our_script_and_is_quiet_without_it() {
    let here = check_start(&kr_zsh::plugin(), "zsh");
    // Not every computer has it. Where the tests count it has to be there.
    assert!(here || std::env::var_os("CI").is_none(), "no zsh on this computer");
}

#[test]
fn it_goes_where_zsh_looks() {
    let (files, signs) = asked(Os::Linux, &[]);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].paths, ["/home/lin/.zshrc"]);
    let script = "\"$HOME/.kalareach/shell/start.zsh\"";
    assert_eq!(files[0].line, format!("[ -r {script} ] && . {script}"));
    assert_eq!(signs, files[0].paths);
    assert!(files[0].before.is_empty());
    assert_eq!(asked(Os::Mac, &[]).0, files);
    let (files, _) = asked(Os::Mac, &[("ZDOTDIR", "/home/lin/.config/zsh")]);
    assert_eq!(files[0].paths, ["/home/lin/.config/zsh/.zshrc"]);
    // An earlier setup can have put the line there.
    assert_eq!(files[0].before, ["/home/lin/.zshrc"]);
    let (files, _) = asked(Os::Mac, &[("ZDOTDIR", "zsh/")]);
    assert_eq!(files[0].paths, ["/home/lin/zsh/.zshrc"]);
    assert_eq!(asked(Os::Windows, &[]).0, []);
}

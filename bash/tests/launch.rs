// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, Call, Launch};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git_bash(login: bool, env: &[(&str, &str)]) -> Launch {
    let call = Call::Launch {
        os: Os::Windows,
        session: "abcdef".to_owned(),
        path: r"C:\Program Files\Git\bin\bash.exe".to_owned(),
        login,
        env: env.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect(),
    };
    match (kr_bash::plugin().call)(call) {
        Answer::Launch(launch) => launch,
        other => panic!("{other:?}"),
    }
}

/// What bash calls its folder, when it gets this name for it from outside.
fn called(folder: &Path, from_outside: &Path, launch: &Launch) -> PathBuf {
    let ran = Command::new("bash")
        .args(["--noprofile", "--norc", "-c", "printf %s \"$PWD\""])
        .current_dir(folder)
        .env("PWD", from_outside)
        .envs(&launch.env)
        .output()
        .unwrap();
    String::from_utf8(ran.stdout).unwrap().into()
}

/// A link stands for the second name that every folder has in Git Bash, `C:/Users/me` for `/c/Users/me`.
#[test]
fn git_bash_looks_for_itself_which_folder_it_is_in() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("folder of bash");
    let (folder, link) = (root.join("folder"), root.join("link"));
    std::fs::create_dir_all(&folder).unwrap();
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    let folder = folder.canonicalize().unwrap();
    assert_eq!(called(&folder, &link, &Launch::default()), link, "bash takes the name over");
    for login in [false, true] {
        assert_eq!(called(&folder, &link, &git_bash(login, &[])), folder);
    }
}

#[test]
fn the_programs_of_a_session_get_their_folders_as_the_person_has_it() {
    const NAME: &str = "MSYS2_ENV_CONV_EXCL";
    let then = |before| git_bash(true, &[(NAME, before)]).env.get(NAME).cloned();
    assert_eq!(then("*;KR_;--dir=;/opt").as_deref(), Some("--dir=;/opt"));
    assert_eq!(then("*;KR_;").as_deref(), Some(""), "marks.bash takes that one away");
    // `kr` was typed, and nothing was put in front.
    assert_eq!(then("*"), None);
}

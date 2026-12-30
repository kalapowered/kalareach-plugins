// SPDX-License-Identifier: Apache-2.0

//! zsh reads `.zshrc` in the folder that `ZDOTDIR` names, or else in the home folder.

use kr_plugin::api::Os;
use kr_plugin::api::call::{Answer, StartFile};
use kr_shell::start::{self, Here};

pub fn files(os: Os, here: &Here) -> Answer {
    if os == Os::Windows {
        return start::none();
    }
    let home = here.home(".zshrc");
    let file = match here.set("ZDOTDIR").map(|folder| folder.trim_end_matches('/')) {
        // It counts from where a new window begins.
        Some(folder) if !folder.starts_with('/') => here.home(&format!("{folder}/.zshrc")),
        Some(folder) => format!("{folder}/.zshrc"),
        None => home.clone(),
    };
    // The line of an installation from before 31 December 2026, which has no note of where it is. Goes
    // when nobody has one of those any more.
    let before = if file == home { vec![] } else { vec![home] };
    Answer::StartFiles {
        signs: vec![file.clone()],
        files: vec![StartFile { before, ..start::file(vec![file], here.loads("start.zsh")) }],
    }
}

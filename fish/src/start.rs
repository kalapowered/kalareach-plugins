// SPDX-License-Identifier: Apache-2.0

//! fish loads every file in the folder `conf.d` of its settings, so ours is a file of its own.

use kr_plugin::api::Os;
use kr_plugin::api::call::Answer;
use kr_shell::start::{self, Here};

pub fn files(os: Os, here: &Here) -> Answer {
    if os == Os::Windows {
        return start::none();
    }
    let settings = match here.set("XDG_CONFIG_HOME").filter(|folder| folder.starts_with('/')) {
        Some(folder) => format!("{}/fish", folder.trim_end_matches('/')),
        None => here.home(".config/fish"),
    };
    let script = here.script("start.fish");
    let line = format!("test -r {script}; and source {script}");
    Answer::StartFiles {
        files: vec![start::file(vec![format!("{settings}/conf.d/kalareach.fish")], line)],
        signs: vec![settings],
    }
}

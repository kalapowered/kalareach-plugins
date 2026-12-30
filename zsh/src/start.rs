// SPDX-License-Identifier: Apache-2.0

//! zsh reads `.zshrc` in the folder that `ZDOTDIR` names, or else in the home folder.

use kr_plugin::api::Os;
use kr_plugin::api::call::Answer;
use kr_shell::start::{self, Here};

pub fn files(os: Os, here: &Here) -> Answer {
    if os == Os::Windows {
        return start::none();
    }
    let file = match here.named_by("ZDOTDIR") {
        Some(folder) => format!("{}/.zshrc", folder.trim_end_matches('/')),
        None => here.home(".zshrc"),
    };
    Answer::StartFiles {
        signs: vec![file.clone()],
        files: vec![start::file(vec![file], here.loads("start.zsh"))],
    }
}

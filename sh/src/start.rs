// SPDX-License-Identifier: Apache-2.0

//! A plain shell reads `.profile` at a login. From there it only finds the `kr` command.

use kr_plugin::api::Os;
use kr_plugin::api::call::Answer;
use kr_shell::start::{self, Here};

pub fn files(shell: &str, os: Os, here: &Here) -> Answer {
    if os == Os::Windows || ["ksh", "mksh"].contains(&shell) {
        return start::none();
    }
    // Every system has these, so nothing but a login says that the person uses one.
    let files = vec![start::file(vec![here.home(".profile")], here.loads("start.sh"))];
    Answer::StartFiles { files, signs: vec![] }
}

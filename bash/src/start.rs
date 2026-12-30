// SPDX-License-Identifier: Apache-2.0

//! bash reads `.bashrc` in a window, and a login shell reads another file instead.

use kr_plugin::api::Os;
use kr_plugin::api::call::Answer;
use kr_shell::start::{self, Here};

/// A login shell reads only the first of these that is there, so a new one must not hide another.
const LOGIN: [&str; 3] = [".bash_profile", ".bash_login", ".profile"];

pub fn files(shell: &str, os: Os, here: &Here) -> Answer {
    // A restricted one may not load a file of another folder.
    if shell == "rbash" || os == Os::Windows {
        return start::none();
    }
    let mut files = vec![start::file(vec![here.home(".bashrc")], here.loads("start.bash"))];
    // Terminal windows on a Mac start login shells. Plain sh reads `.profile` too, so they load what
    // suits both, which comes with the plugin of sh and leads back to `start.bash`.
    if os == Os::Mac {
        let login = LOGIN.map(|name| here.home(name)).to_vec();
        files.push(start::file(login, here.loads("start.sh")));
    }
    Answer::StartFiles { files, signs: vec![here.home(".bashrc"), here.home(".bash_profile")] }
}

// SPDX-License-Identifier: Apache-2.0

//! The Command Prompt of Windows. It has no start file: its `PROMPT` marks where prompts are.

mod read;

use kr_plugin::api::call::{Answer, Call};
use kr_shell::text;
use read::read;

kr_plugin::plugin!(manifest: "../cmd.toml", call: call);

fn call(call: Call) -> Answer {
    match call {
        Call::Quote { word, .. } => text(quote(&word)),
        Call::ToRun { program, .. } => text(quote(&program)),
        // It can't be in a folder of a server.
        Call::GoTo { folder, .. } if folder.starts_with(r"\\") => Answer::Unknown,
        // Also to another drive.
        Call::GoTo { folder, .. } => text(format!("cd /d {}", quote(&folder))),
        // Nothing that it says tells such a line from one that ran.
        Call::Refused { .. } => Answer::Maybe { text: None },
        Call::Open { text, .. } => Answer::Yes { yes: read(&text).1 },
        Call::Split { line, .. } => read(&line).0.into(),
        _ => Answer::Unknown,
    }
}

/// It has no single quotes. Inside double quotes `%` still reads a variable, so it stands outside
/// them. No file name on Windows has a `"`.
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "").replace('%', "\"^%\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_to_another_drive_and_to_no_server() {
        let goes =
            |folder: &str| call(Call::GoTo { shell: "cmd".to_owned(), folder: folder.to_owned() });
        assert_eq!(goes(r"\\server\share"), Answer::Unknown);
        assert_eq!(goes(r"D:\a 5%"), text(r#"cd /d "D:\a 5"^%"""#.to_owned()));
    }
}

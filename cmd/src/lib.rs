// SPDX-License-Identifier: Apache-2.0

//! The Command Prompt of Windows. It has no start file: its `PROMPT` marks where prompts are.

mod read;

use kr_plugin::api::call::{Answer, Call, Launch};
use kr_shell::{start, text};
use read::read;
use std::collections::BTreeMap;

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
        // What it runs at its start stands in the registry, for every script too.
        Call::StartFiles { .. } => start::none(),
        Call::Launch { session, env, .. } => Answer::Launch(Launch {
            env: BTreeMap::from([("PROMPT".to_owned(), prompt(&session, &env))]),
            ..Launch::default()
        }),
        _ => Answer::Unknown,
    }
}

/// It has no single quotes. Inside double quotes `%` still reads a variable, so it stands outside
/// them. No file name on Windows has a `"`.
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "").replace('%', "\"^%\""))
}

/// It draws its prompt from this variable, so that says where a prompt starts and ends (OSC 133 A
/// and B) and which folder it is in (OSC 7), around what the person has there. It can't say when a
/// command starts.
fn prompt(session: &str, env: &BTreeMap<String, String>) -> String {
    const MARK: &str = "$E]133;A;aid=";
    const FOLDER: &str = r"$E]7;file:///$P$E\";
    const END: &str = "$E]133;B;aid=";
    let own = env.iter().find(|(name, _)| name.eq_ignore_ascii_case("PROMPT"));
    let own = own.map_or("$P$G", |(_, own)| own);
    // Inherited from a session, the marks of that one are around it.
    let marked = own.strip_prefix(MARK).and_then(|rest| rest.split_once(r"$E\"));
    let own = marked.map_or(own, |(_, rest)| rest.rsplit_once(END).map_or(rest, |(own, _)| own));
    let own = own.strip_prefix(FOLDER).unwrap_or(own);
    format!(r"{MARK}{session}$E\{FOLDER}{own}{END}{session};said=no$E\")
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
    #[test]
    fn the_marks_go_around_the_persons_own_prompt_once() {
        let env = |own: &str| BTreeMap::from([("Prompt".to_owned(), own.to_owned())]);
        let marked = concat!(
            r"$E]133;A;aid=abc234$E\$E]7;file:///$P$E\",
            r"$D $G$E]133;B;aid=abc234;said=no$E\"
        );
        assert_eq!(prompt("abc234", &env("$D $G")), marked);
        let inner = marked.replace("abc234", "xyz789");
        assert_eq!(prompt("xyz789", &env(marked)), inner);
        assert!(prompt("abc234", &BTreeMap::new()).contains(r"$E\$P$G$E]133;B"));
    }
}

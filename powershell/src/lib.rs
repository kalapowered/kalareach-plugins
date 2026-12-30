// SPDX-License-Identifier: Apache-2.0

//! The PowerShell that is part of Windows, 5.1, and PowerShell 7.

mod read;

use kr_plugin::api::call::{Answer, Call};
use kr_shell::printed::{self, Case};
use kr_shell::text;
use read::read;

kr_plugin::plugin!(manifest: "../powershell.toml", call: call);

fn call(call: Call) -> Answer {
    match call {
        Call::Quote { word, .. } => text(quote(&word)),
        // It would only print a quoted path.
        Call::ToRun { program, .. } => text(format!("& {}", quote(&program))),
        Call::GoTo { shell, folder } => {
            // A person's own `cd`, such as zoxide's, takes only the folder. Without the option,
            // brackets are wildcards. A shell that nobody knows has only `cd`.
            let own = matches!(shell.as_str(), "powershell" | "pwsh");
            let goes = if own { "Set-Location -LiteralPath" } else { "cd" };
            text(format!("{goes} {}", quote(&folder)))
        }
        Call::ReadAgain { .. } => text(". $PROFILE".to_owned()),
        Call::Split { line, .. } => words::split(&line, &words::POWERSHELL).into(),
        // Each name and each meaning is ended by a zero byte.
        Call::Aliases { printed, history, .. } => {
            let split = |line: &str| read(line).split;
            printed::aliases(split, Case::Any, printed::pairs(&printed), history.lines())
        }
        _ => Answer::Unknown,
    }
}

fn quote(text: &str) -> String {
    let mut word = String::from("'");
    for c in text.chars() {
        word.push(c);
        // It takes the curly ones for single quotes too.
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            word.push(c);
        }
    }
    word.push('\'');
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alias_is_counted_in_any_letter_case() {
        let aliases = call(Call::Aliases {
            shell: "pwsh".to_owned(),
            printed: "clc\0claude.exe --model opus @args\0gs\0\n  git status\n\0".to_owned(),
            history: "CLC\ncd C:\\shop\\; clc -c\ngs\necho clc\n".to_owned(),
        });
        let Answer::Aliases { mut aliases } = aliases else { panic!("{aliases:?}") };
        aliases.sort_by(|a, b| a.name.cmp(&b.name));
        let seen = aliases.iter().map(|alias| (alias.used, alias.starts.join(" ")));
        let expected = [(2, "claude.exe --model opus"), (1, "git status")];
        assert!(seen.eq(expected.map(|(used, starts)| (used, starts.to_owned()))), "{aliases:?}");
    }

    #[test]
    fn a_line_that_ends_in_and_is_a_mistake_in_5_1() {
        let open = |shell: &str, text: &str| {
            let open = Call::Open { shell: shell.to_owned(), text: text.to_owned() };
            call(open) == Answer::Yes { yes: true }
        };
        for text in ["ls &&\n", "ls ||\n"] {
            assert!(open("pwsh", text) && !open("powershell", text));
        }
        assert!(open("powershell", "ls |\n"));
    }
}

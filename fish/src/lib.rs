// SPDX-License-Identifier: Apache-2.0

//! fish.

use kr_plugin::api::call::{Answer, Call};
use kr_shell::printed::{self, Case};
use kr_shell::{posix, words};

kr_plugin::plugin!(manifest: "../fish.toml", call: call);

fn call(call: Call) -> Answer {
    match call {
        // At its prompt fish says something only of a line that it refuses.
        Call::Refused { shell, printed } => Answer::Maybe { text: printed::said(&shell, &printed) },
        Call::Split { line, .. } => words::split(&line, &words::FISH).into(),
        Call::Aliases { printed, history, .. } => aliases(&printed, &history),
        other => posix::answer(other),
    }
}

/// `abbr -a -- gco 'git checkout'`, and each alias as the function that it is. The bodies of
/// functions are indented.
fn aliases(printed: &str, history: &str) -> Answer {
    let lines = printed.lines().filter(|line| !line.starts_with(char::is_whitespace));
    let defined = lines.filter_map(|line| defined(&printed::words(line, true)));
    let ran = history.lines().filter_map(|line| line.strip_prefix("- cmd: "));
    printed::aliases(|line| words::split(line, &words::FISH), Case::Exact, defined, ran)
}

fn defined(line: &[String]) -> Option<(String, String)> {
    let (name, means) = match line.first()?.as_str() {
        // Ones that work anywhere in a line or compute what they stand for are no commands.
        "abbr"
            if line.iter().any(|word| {
                word == "anywhere"
                    || word == "--function"
                    || word == "--regex"
                    || word.starts_with("--set-cursor")
            }) =>
        {
            return None;
        }
        "abbr" => line.get(line.iter().position(|word| word == "--")? + 1..)?.split_first()?,
        // What older versions of fish print.
        "alias" => line.get(1..)?.split_first()?,
        "function" => {
            let name = line.get(1)?;
            let at = line.iter().position(|word| word == "--description")?;
            // `alias gs git\ status`, or with `=` when it was defined so.
            let means = line.get(at + 1)?.strip_prefix("alias ")?.strip_prefix(name.as_str())?;
            return Some((name.clone(), means.strip_prefix([' ', '='])?.to_owned()));
        }
        _ => return None,
    };
    Some((name.clone(), means.join(" ")))
}

// SPDX-License-Identifier: Apache-2.0

//! What an `opencode` command line means for us: whether it opens the screen, which we can stand
//! in front of, and what to say to it when it starts again.

use std::collections::BTreeMap;

/// With one of these first, OpenCode prints something and leaves. The manifest says the same, for
/// whoever has only that.
const OTHER: &[&str] = &[
    "upgrade",
    "update",
    "machine",
    "uninstall",
    "acp",
    "api",
    "debug",
    "auth",
    "mcp",
    "plugin",
    "models",
    "stats",
    "run",
    "session",
    "service",
    "reload",
    "pair",
    "serve",
    "--help",
    "-h",
    "--version",
    "-v",
];

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// The words for the screen.
    pub first: Vec<String>,
    /// The words for a start again on another conversation: without those that pick one or say
    /// something.
    pub again: Vec<String>,
    /// The folder that OpenCode was told to work in, in full.
    pub folder: Option<String>,
}

/// Whether these words behind the command open its screen.
pub fn opens(words: &[String]) -> bool {
    words.first().is_none_or(|word| !OTHER.contains(&word.as_str()))
}

/// Nothing when OpenCode has to run as it is: not the screen, or words that we don't know.
/// `folders`: those of the words that name one, with its full path.
pub fn plan(args: &[String], folders: &BTreeMap<String, String>) -> Option<Plan> {
    let mut plan = Plan::default();
    let mut words = args.iter().peekable();
    let mini = words.peek().is_some_and(|first| *first == "mini");
    if mini {
        let first = words.next()?;
        plan.first.push(first.clone());
        plan.again.push(first.clone());
    }
    while let Some(word) = words.next() {
        let (flag, joined) = match word.split_once('=') {
            Some((flag, _)) if flag.starts_with('-') => (flag, true),
            _ => (word.as_str(), false),
        };
        // Whether it takes a value, and whether it is said again.
        let (value, again) = match flag {
            // It asks for a server of its own, which ours is.
            "--standalone" => continue,
            "--session" | "-s" | "--prompt" | "-p" => (true, false),
            "--continue" | "-c" | "--fork" => (false, false),
            "--auto" | "--print-logs" | "--replay" | "--no-replay" => (false, true),
            "--log-level" | "--model" | "-m" | "--agent" | "--replay-limit" => (true, true),
            _ if flag.starts_with('-') || OTHER.contains(&flag) => return None,
            _ => {
                if mini || plan.folder.is_some() {
                    return None;
                }
                plan.folder = Some(folders.get(word)?.clone());
                (false, true)
            }
        };
        let mut said = vec![word.clone()];
        if value && !joined {
            said.push(words.next()?.clone());
        }
        if again {
            plan.again.extend(said.iter().cloned());
        }
        plan.first.extend(said);
    }
    Some(plan)
}

/// Whether these words only set something, so that `-s` and a conversation can follow them.
/// `wrapped`: they go to a program that starts OpenCode, and begin with words of its own.
pub fn only_settings(words: &[String], wrapped: bool) -> bool {
    let own = words.iter().take_while(|word| wrapped && !word.starts_with(['-', '/'])).count();
    let whole = |plan: Plan| {
        plan.first == plan.again && plan.first.first().is_none_or(|first| first != "mini")
    };
    plan(&words[own..], &BTreeMap::new()).is_some_and(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_command_is_told_by_its_first_word() {
        for command in ["auth login", "run hi", "models", "--version"] {
            assert!(!opens(&words(command)), "{command}");
        }
        for screen in ["", "run-it", "--prompt run", "mini"] {
            assert!(opens(&words(screen)), "{screen}");
        }
        // The host has only the manifest where it looks at a process.
        for word in OTHER {
            assert!(crate::MANIFEST.contains(&format!("    \"{word}\",\n")), "{word}");
        }
    }

    #[test]
    fn stands_in_front_of_the_screen_only() {
        let folders = BTreeMap::from([("sub".to_owned(), "/w/sub".to_owned())]);
        let plan = |line: &str| plan(&words(line), &folders);
        let screen = plan("--standalone -s ses_1 --prompt hi --auto").expect("the screen");
        assert_eq!(screen.first, words("-s ses_1 --prompt hi --auto"));
        assert_eq!(screen.again, words("--auto"));
        let mini = plan("mini --model=a/b -c").expect("the small screen");
        assert_eq!(mini.first, words("mini --model=a/b -c"));
        assert_eq!(mini.again, words("mini --model=a/b"));
        assert_eq!(plan("sub").expect("a folder").folder.as_deref(), Some("/w/sub"));
        for other in
            ["run hi", "serve", "--server http://x", "--help", "-v", "--new-flag", "nowhere"]
        {
            assert_eq!(plan(other), None, "{other}");
        }
    }

    #[test]
    fn a_conversation_can_follow_words_that_only_set_something() {
        let only = |line: &str, wrapped| only_settings(&words(line), wrapped);
        assert!(only("", false) && only("--model a/b --auto", false));
        for more in ["-s ses_1", "--fork", "-p fix", "--auto mini", "mini", "sub"] {
            assert!(!only(more, false), "{more}");
        }
        assert!(only("run --auto", true) && !only("run -p fix", true));
    }
}

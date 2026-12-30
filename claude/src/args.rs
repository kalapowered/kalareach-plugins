// SPDX-License-Identifier: Apache-2.0

//! What the words after `claude` in an alias mean for a conversation that is to open with it again.

/// Whether `claude` with these words prints something and leaves, as `claude -p` does in a script.
/// Nobody talks to it, so it is a command like any other. The manifest says the same of a process.
pub fn prints_only(words: &[String]) -> bool {
    const FLAGS: [&str; 6] = ["-p", "--print", "-v", "--version", "-h", "--help"];
    const COMMANDS: [&str; 7] =
        ["mcp", "update", "doctor", "install", "plugin", "auth", "setup-token"];
    let command = words.first().is_some_and(|first| COMMANDS.contains(&first.as_str()));
    let mut options = words.iter().take_while(|word| *word != "--");
    command || options.any(|word| FLAGS.contains(&word.as_str()))
}

/// With one of these, Claude Code opens a conversation of its own choice, a new one, or no screen.
const PICKS: &[&str] = &[
    "-c",
    "--continue",
    "-r",
    "--resume",
    "--fork-session",
    "--session-id",
    "--from-pr",
    "--teleport",
    "--cloud",
    "--environment",
    "-w",
    "--worktree",
    "--bg",
    "--background",
    "--desktop",
    "-p",
    "--print",
];

/// The next word is the value, if it is no option.
const VALUED: &[&str] = &[
    "--agent",
    "--agents",
    "--append-system-prompt",
    "--append-system-prompt-file",
    "--autocompact",
    "-d",
    "--debug",
    "--debug-file",
    "--effort",
    "--fallback-model",
    "--model",
    "-n",
    "--name",
    "--permission-mode",
    "--plugin-dir",
    "--plugin-url",
    "--remote-control",
    "--remote-control-session-name-prefix",
    "--setting-sources",
    "--settings",
    "--system-prompt",
    "--system-prompt-file",
    "--system-prompt-snapshot",
];

/// All words up to the next option are values.
const MANY: &[&str] = &[
    "--add-dir",
    "--allowedTools",
    "--allowed-tools",
    "--betas",
    "--disallowedTools",
    "--disallowed-tools",
    "--file",
    "--mcp-config",
    "--tools",
];

/// Whether these words only set something, so that `--resume` and a conversation can follow them.
/// `wrapped`: they go to a program that runs Claude Code. They may begin with words of its own, and
/// it can have options of its own.
pub fn only_settings(words: &[&str], wrapped: bool) -> bool {
    let own = words.iter().take_while(|word| wrapped && !word.starts_with(['-', '/'])).count();
    let mut words = words[own..].iter().peekable();
    while let Some(word) = words.next() {
        let (name, joined) = word.split_once('=').map_or((*word, false), |(name, _)| (name, true));
        if !word.starts_with('-') || name == "--" || PICKS.contains(&name) {
            return false;
        }
        let value = |word: &&&str| !word.starts_with('-');
        if joined {
            continue;
        } else if MANY.contains(&name) {
            while words.next_if(value).is_some() {}
        } else if VALUED.contains(&name) {
            words.next_if(value);
        } else if wrapped {
            // Its value, maybe, but `/review` is said to Claude Code.
            words.next_if(|word| !word.starts_with(['-', '/']));
        }
    }
    true
}

// SPDX-License-Identifier: Apache-2.0

//! Pure questions to a plugin: words in, words out. A fresh copy of the module answers each of
//! them, without a clock, without a request to the host, with a small limit of steps. If it fails,
//! nothing is typed and nothing is started.
//!
//! The main process asks them, and so does every short-lived `kr` that a shell or the installer
//! starts: they need no main process.

use crate::Os;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum Call {
    // ---- To the plugin of a shell. `shell`: one of the kinds in its manifest.
    /// This word as the shell reads it back unchanged: a path, a name. [`Answer::Text`]. The host
    /// takes no control character and no line end in it.
    Quote { shell: String, word: String },
    /// The line that runs this program by its path or name, past any alias.
    ToRun { shell: String, program: String },
    /// The line that goes to this folder.
    GoTo { shell: String, folder: String },
    /// How a session starts it. [`Answer::Launch`].
    Launch { os: Os, path: String, login: bool, env: BTreeMap<String, String> },
    /// What it printed says that it took none of the line: the words for the person.
    /// [`Answer::Maybe`].
    Refused { shell: String, printed: String },
    /// This text isn't a whole line yet: a quote is open, a loop. [`Answer::Yes`].
    Open { shell: String, text: String },
    /// The word that names the program which this line starts, past what only leads to it: `sudo`,
    /// variables, `command`. [`Answer::Maybe`].
    Starts { shell: String, line: String },
    /// The person's aliases, from what the shell's own command prints (the tail) and the end of
    /// its history (behind it, from byte `history` on). [`Answer::Aliases`].
    Aliases { shell: String, history: u32 },
    /// The start files to put our line into, and where. [`Answer::StartFiles`].
    StartFiles { os: Os, env: BTreeMap<String, String>, there: Vec<String> },
    /// The line that reads a start file again: `source ~/.zshrc`.
    ReadAgain { shell: String, file: String },

    // ---- To the plugin of an agent or a program
    /// These words behind its command open it with its screen: `codex` does, `codex exec` doesn't.
    /// [`Answer::Yes`].
    Opens { words: Vec<String> },
    /// These words only set something, so that the words of [`crate::Reopens`] can follow them.
    /// [`Answer::Yes`].
    OnlySets { words: Vec<String> },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Yes { yes: bool },
    Text { text: String },
    Maybe { text: Option<String> },
    Launch(Launch),
    Aliases { aliases: Vec<Alias> },
    StartFiles { files: Vec<StartFile> },
    /// Not a question for this plugin, or a new one.
    #[serde(other)]
    Unknown,
}

/// It goes into the record that the holder starts with, because nobody can ask later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launch {
    /// The first word, if it isn't the path: "-zsh".
    pub name: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Titles of a window that only name the shell.
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alias {
    pub name: String,
    pub means: String,
    pub used: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartFile {
    pub path: String,
    pub line: String,
    /// The line goes after what has to be first: `#!`, `using`.
    #[serde(default)]
    pub after: Vec<String>,
    /// "\r\n" for PowerShell.
    #[serde(default)]
    pub ends: Option<String>,
}

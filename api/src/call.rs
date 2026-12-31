// SPDX-License-Identifier: Apache-2.0

//! Pure questions to a plugin: words in, words out. A fresh copy of the module answers each of
//! them, without a clock, without a request to the host, with a small limit of steps. If it fails,
//! nothing is typed and nothing is started.
//!
//! The main process asks them, and so does every short-lived `kr` that a shell or the installer
//! starts: they need no main process.
//!
//! Nobody waits for one while it holds something that others need: the main process asks before it
//! takes its lock, and before the key that puts a half-typed line aside.
//!
//! On Windows names have no letter case. A module gives them as they were written, and the host
//! compares, also without `.exe`, `.cmd`, `.bat`, `.com` and `.ps1`.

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
    /// The line that runs this program by its path or name. It skips no alias: the host does that
    /// with what the manifest names, and only when an alias says more than settings.
    ToRun { shell: String, program: String },
    /// The line that goes to this folder.
    GoTo { shell: String, folder: String },
    /// How a session starts it. `env` has only the variables that the manifest names, because the
    /// others can be keys. [`Answer::Launch`]. Only on the systems in `[shell] launch`. If this
    /// fails, the shell starts as any program does: a new window always gets its prompt.
    Launch { os: Os, session: String, path: String, login: bool, env: BTreeMap<String, String> },
    /// What it printed says that it took none of the line: the words for the person.
    /// [`Answer::Maybe`].
    Refused { shell: String, printed: String },
    /// All that was typed since the prompt goes on by design: a loop, a block, a heredoc, `&&` or `\`
    /// at its end. An open quote says no: it is nearly always a slip, and the next line would go into
    /// it. [`Answer::Yes`].
    Open { shell: String, text: String },
    /// The commands of a line, each as its words. [`Answer::Split`].
    Split { shell: String, line: String },
    /// The person's aliases, from what the shell's own command prints and the end of its history.
    /// [`Answer::Aliases`].
    Aliases { shell: String, printed: String, history: String },
    /// The start files to put our line into, and where. `folders`: `home`, `root`, and `documents` if
    /// the manifest asks for it. [`Answer::StartFiles`], or [`Answer::Unknown`] from a shell without any.
    /// The file that a window which is open already reads comes last: that is the one to read again.
    StartFiles {
        shell: String,
        os: Os,
        folders: BTreeMap<String, String>,
        env: BTreeMap<String, String>,
    },
    /// The line that reads a start file again: `source ~/.zshrc`. `file` is a word already, as somebody
    /// types it.
    ReadAgain { shell: String, file: String },
    /// This line as a person would write it, where [`Call::Quote`] writes a name in a way that only the
    /// shell reads well. It is for the row of a command and never typed. [`Answer::Text`].
    Shown { shell: String, line: String },

    // ---- To the plugin of an agent or a program
    /// These words behind its command open it with its screen: `codex` does, `codex exec` doesn't.
    /// [`Answer::Yes`].
    Opens { words: Vec<String> },
    /// These words only set something, so that the words of [`crate::Reopens`] can follow them.
    /// `wrapped`: they go to a program that starts this one, such as `claude-wrapper run`. They can
    /// begin with words of its own and hold options of its own, and the plugin says which count.
    /// [`Answer::Yes`].
    OnlySets {
        words: Vec<String>,
        #[serde(default)]
        wrapped: bool,
    },
    #[serde(other)]
    Unknown,
}

impl Call {
    /// Whether this is an answer to it. [`Answer::Unknown`] is one to every question.
    pub fn takes(&self, answer: &Answer) -> bool {
        let is_it = match self {
            Call::Quote { .. }
            | Call::ToRun { .. }
            | Call::GoTo { .. }
            | Call::ReadAgain { .. }
            | Call::Shown { .. } => {
                matches!(answer, Answer::Text { .. })
            }
            Call::Launch { .. } => matches!(answer, Answer::Launch(_)),
            Call::Refused { .. } => matches!(answer, Answer::Maybe { .. }),
            Call::Open { .. } | Call::Opens { .. } | Call::OnlySets { .. } => {
                matches!(answer, Answer::Yes { .. })
            }
            Call::Split { .. } => matches!(answer, Answer::Split { .. }),
            Call::Aliases { .. } => matches!(answer, Answer::Aliases { .. }),
            Call::StartFiles { .. } => matches!(answer, Answer::StartFiles { .. }),
            Call::Unknown => false,
        };
        is_it || *answer == Answer::Unknown
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Yes {
        yes: bool,
    },
    Text {
        text: String,
    },
    Maybe {
        text: Option<String>,
    },
    Launch(Launch),
    /// `sure`: false where only the shell can tell what a word becomes. Then nobody decides
    /// anything from it.
    Split {
        commands: Vec<Words>,
        sure: bool,
        /// What `<` and `>` read from and write to.
        #[serde(default)]
        files: Vec<String>,
    },
    Aliases {
        aliases: Vec<Alias>,
    },
    /// `signs`: one of these is there when the person uses this shell, although it isn't the one that
    /// the system starts for them: `~/.config/fish`.
    StartFiles {
        files: Vec<StartFile>,
        #[serde(default)]
        signs: Vec<String>,
    },
    /// Not a question for this plugin, or a new one.
    #[serde(other)]
    Unknown,
}

/// It goes into the record that the holder starts with, because nobody can ask later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launch {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// One command of a line, without quotes, redirections and the text of a heredoc.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub words: Vec<String>,
    /// Which of them names the program, past what belongs to the shell: `FOO=1`, `command`. What
    /// `sudo` or `env` lead to is their manifests' business.
    pub program: Option<u16>,
}

impl Words {
    /// The program's name, as it is written.
    pub fn name(&self) -> Option<&str> {
        self.command().first().map(String::as_str)
    }

    /// The program and what it is told.
    pub fn command(&self) -> &[String] {
        self.program.and_then(|at| self.words.get(at.into()..)).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alias {
    pub name: String,
    pub means: String,
    pub used: u32,
    /// The words of its first command, from the program on: `claude --model opus`.
    #[serde(default)]
    pub starts: Vec<String>,
}

/// The host reads and writes these files itself, and notes where, so that taking the line out again
/// needs no plugin. What a person has in them never comes to a module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StartFile {
    /// The line goes into the first that is there, because a shell can read only one of them. If none
    /// is, the first is made. Uninstall takes it out of all, and nothing else does: `~/.profile` can
    /// have the line of another shell.
    pub paths: Vec<String>,
    pub line: String,
    /// What else a file needs that we make: `[ -f ~/.bashrc ] && . ~/.bashrc`.
    #[serde(default)]
    pub made: Option<String>,
    /// Not if the file says one of these, because it loads another one that has our line.
    #[serde(default)]
    pub unless: Vec<String>,
    /// The line goes after what has to be first: a byte order mark, `using `.
    #[serde(default)]
    pub after: Vec<String>,
    /// What begins and ends a comment of several lines: `<#` and `#>`. One can stand before or between
    /// what has to be first. A line that begins with `#` is a comment everywhere.
    #[serde(default)]
    pub comment: Option<(String, String)>,
    /// "\r\n" for PowerShell.
    #[serde(default)]
    pub ends: Option<String>,
    /// Where the line can stand from an earlier setup of the person's. Uninstall looks there too, and
    /// nothing writes there.
    #[serde(default)]
    pub before: Vec<String>,
}

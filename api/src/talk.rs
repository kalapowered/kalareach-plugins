// SPDX-License-Identifier: Apache-2.0

//! What a person sees: items of a conversation, buttons, questions. The same shapes as phones get,
//! but types of their own, so that a plugin depends on nothing else of KalaReach. The host turns
//! them into what phones know, and that is where it looks at them.

use crate::Millis;
use serde::{Deserialize, Serialize};

/// Text fields marked "styled" may hold colour and weight as SGR sequences and nothing else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum What {
    /// What the person said.
    Said(Said),
    /// What the agent said, in Markdown.
    Wrote {
        text: String,
        #[serde(default)]
        writing: bool,
    },
    Thought {
        text: String,
    },
    /// A command or a tool.
    Ran(Ran),
    Edited {
        file: FileRef,
        #[serde(default)]
        created: bool,
        #[serde(default)]
        added: u32,
        #[serde(default)]
        removed: u32,
        #[serde(default)]
        diff: String,
    },
    File {
        file: FileRef,
    },
    Plan {
        text: String,
    },
    Todo {
        entries: Vec<TodoEntry>,
    },
    /// A question in the flow. When it is about one run of a tool, its id is that item's id with
    /// "/ask" behind it, and the two are shown as one. `ask` is the id of the [`Ask`].
    Asked {
        ask: String,
        title: String,
        /// Empty where the title says enough, or where an item above has it, as for a plan.
        #[serde(default)]
        detail: String,
        #[serde(default)]
        reply: Option<String>,
    },
    /// A line from the program or its plugin.
    Note {
        text: String,
        #[serde(default)]
        bad: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    #[serde(default)]
    pub files: Vec<FileRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ran {
    /// The command line, or what the tool did: "Read Checkout.tsx".
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub state: RunState,
    /// The end of the output, styled.
    #[serde(default)]
    pub output: String,
    /// There is more: [`crate::Wish::Output`] asks for it.
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub exit: Option<i32>,
    #[serde(default)]
    pub took: Option<Millis>,
    #[serde(default)]
    pub folder: Option<String>,
    /// The picture of the row, by the names that [`PaletteCommand::icon`] has. Empty for the plain
    /// one.
    #[serde(default)]
    pub icon: String,
    /// The output is words to read, in Markdown, such as what one agent said to another. No program
    /// printed it. It has their start then, and not their end. The host keeps less of an old one, so
    /// a phone may ask for all of them also where `more` is false.
    #[serde(default)]
    pub words: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    #[default]
    Good,
    Failed,
    /// Denied, or stopped by a person.
    Stopped,
    /// It is over, and the program says of it what the module doesn't know.
    #[serde(other)]
    Unknown,
}

/// A file on this computer. A module fills in the path, in full, and the host the rest when it takes
/// the item. Where the module may not read, a card is still right: the person decides about it. With
/// a name and no path it is one that the program has and no disk: a picture that was pasted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileRef {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TodoEntry {
    pub text: String,
    pub state: TodoState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoState {
    Open,
    Doing,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum SessionState {
    Idle,
    Working {
        since: Millis,
    },
    /// It waits for something that no [`Ask`] and no [`crate::Card`] says.
    NeedsYou {
        since: Millis,
    },
    /// A turn has ended, now and not before this instance began: a phone rings for it if the turn was
    /// long. It says the [`crate::Show::line`] that comes with this or just before: how the answer
    /// begins. Without one it says "Finished".
    Finished {
        at: Millis,
        #[serde(default)]
        failed: bool,
    },
}

/// Why something didn't happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Gone,
    NotNow,
    /// Something is open there. The host keeps the message until the person says what happens to that.
    Held,
    Unsupported,
    NothingThere,
    TooBig,
    #[serde(other)]
    Other,
}

// ---------------------------------------------------------------------------------- buttons

/// One button. Its id on phones is `<plugin>/<id>`: they count its uses and keep pins by it, so it
/// never changes.
///
/// A phone gets the first ones that fit into 256 KB of JSON, and the one with the icon "exit". The
/// choices of each have 64 KB. Texts are cut to 300 characters, and a button or choice whose id is
/// longer than 512 bytes is left out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaletteCommand {
    pub id: String,
    pub name: String,
    /// What it is in the terminal: "/model", "^O".
    #[serde(default)]
    pub hint: String,
    /// One of "boost", "clear", "command", "compact", "context", "copy", "edit", "effort", "exit",
    /// "file", "folder", "help", "model", "new", "paste", "permissions", "plan", "resume", "review",
    /// "run", "save", "search", "start", "stop", "undo", "usage" and "web". A phone shows no picture for
    /// a name that it doesn't know.
    #[serde(default)]
    pub icon: String,
    pub does: Does,
    #[serde(default)]
    pub order: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Does {
    Run,
    Pick {
        choices: Vec<Choice>,
        #[serde(default)]
        now: Option<String>,
    },
    Fill {
        hint: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub detail: String,
}

// ---------------------------------------------------------------------------------- questions

/// Something that the program waits for a person to decide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// Never used again for another one, the same after a restart, and so long that no other plugin
    /// has it. Phones and notifications get it as it is.
    pub id: String,
    /// Which one asks, if that isn't the program of the session: "Claude Code in shop".
    #[serde(default)]
    pub name: Option<String>,
    /// Where a yes does its work, if the plugin knows: the phone shows the question under it.
    #[serde(default)]
    pub folder: Option<String>,
    pub what: AskWhat,
    /// The files that a yes changes or names. The host looks where they lead, reads what it has to
    /// and decides whether all of it must have been seen first, or whether there is no Allow at all.
    #[serde(default)]
    pub files: Option<Files>,
    /// The hook that waits for the answer: when it is gone, the ask is over.
    #[serde(default)]
    pub hook: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum AskWhat {
    Permission {
        /// "Run a command", "Edit a file".
        title: String,
        /// Exactly what it wants to do: the command, the path, the address.
        detail: String,
        #[serde(default)]
        detail_is: DetailIs,
        #[serde(default)]
        why: Option<String>,
        #[serde(default)]
        diff: Option<String>,
        /// The ways to say "and don't ask me again" that the program offers.
        #[serde(default)]
        always: Vec<Choice>,
        /// The module knows that `detail` or `diff` leaves something out. It can only add this.
        #[serde(default)]
        partly: bool,
    },
    Question {
        questions: Vec<Question>,
    },
    /// Something that only the terminal can answer.
    InTerminal {
        text: String,
    },
}

impl AskWhat {
    /// Whether this answers it with nothing that wasn't offered. The host lets no other answer
    /// through, and leaves the question open. A person can say No to anything that a phone answers,
    /// and leave out some of several questions. They can't say Yes to what no phone shows whole, as
    /// with control characters in it.
    pub fn takes(&self, answer: &Answer) -> bool {
        match (self, answer) {
            (AskWhat::InTerminal { .. }, _) => false,
            (_, Answer::Deny { .. }) => true,
            (
                AskWhat::Permission { detail, diff, always, partly, .. },
                Answer::Allow { always: picked },
            ) => {
                let unseen = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
                let whole = |text: &String| !text.contains(unseen);
                !partly
                    && whole(detail)
                    && diff.iter().all(whole)
                    && picked.iter().all(|picked| always.iter().any(|one| one.id == *picked))
            }
            (AskWhat::Question { questions }, Answer::Replies { replies }) => {
                let once = |(at, reply): (usize, &QuestionReply)| {
                    replies[..at].iter().all(|before| before.question != reply.question)
                };
                let fits = |reply: &QuestionReply| {
                    questions.iter().any(|one| one.id == reply.question && one.takes(reply))
                };
                replies.iter().enumerate().all(once) && replies.iter().all(fits)
            }
            _ => false,
        }
    }
}

/// How `detail` reads, for a phone that shows a command as a command and a plan as a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailIs {
    /// A command line.
    Command,
    /// Files or folders with their full paths, one on each line. One that moves is "old -> new".
    /// Words may follow after an empty line.
    Paths,
    /// Sentences: a plan, or what a yes lets through.
    Text,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub choices: Vec<Choice>,
    #[serde(default)]
    pub many: bool,
    #[serde(default)]
    pub free: bool,
    #[serde(default)]
    pub secret: bool,
}

impl Question {
    fn takes(&self, reply: &QuestionReply) -> bool {
        let offered = |picked: &String| self.choices.iter().any(|one| one.id == *picked);
        (self.many || reply.choices.len() <= 1)
            && reply.choices.iter().all(offered)
            && (reply.text.is_none() || self.free || self.choices.is_empty())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    /// In full.
    pub paths: Vec<String>,
    /// What the program will replace. The host finds the whole lines around it, makes the diff and
    /// knows itself what it couldn't show. It looks again when the Yes comes: a file that is another
    /// one by then is asked about anew.
    pub edits: Vec<Edit>,
    /// Allow lets the program change more than this later on.
    pub more: bool,
    /// What goes as a whole: "file", "cell".
    pub whole: Option<String>,
    pub deleted: usize,
    /// Part of what changes is not in the diff.
    pub unshown: bool,
    /// Other files that the card names: as it has them, and in full.
    pub names: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub path: String,
    pub old: String,
    pub new: String,
    /// Every place that has the old words changes, not only one.
    pub every_place: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Answer {
    Allow {
        #[serde(default)]
        always: Option<String>,
    },
    Deny {
        #[serde(default)]
        say: Option<String>,
    },
    Replies {
        replies: Vec<QuestionReply>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestionReply {
    pub question: String,
    /// The [`Choice::id`] of each that was picked.
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub text: Option<String>,
}

// SPDX-License-Identifier: Apache-2.0

//! What the host has to know about a plugin before any of its code runs: which program it is for,
//! what that needs around it, and what the module may do. A plugin that needs no code is only this
//! file, `<id>.toml`. In a module it is the custom section `kalareach`.

use crate::talk::Choice;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The name of the section in a module that holds the manifest as TOML.
pub const SECTION: &str = "kalareach";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 2. A `kr` that doesn't know a version keeps the plugin that it has.
    pub version: u32,
    /// The [`crate::INTERFACE`] of its module. None: it has no module.
    #[serde(default)]
    pub interface: Option<u32>,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub order: u32,
    /// How the host finds out that this program runs, or is installed.
    #[serde(default)]
    pub program: Option<Program>,
    #[serde(default)]
    pub shell: Option<Shell>,
    #[serde(default)]
    pub start: StartButton,
    #[serde(default, rename = "button")]
    pub buttons: Vec<Button>,
    #[serde(default)]
    pub screen: ScreenRules,
    #[serde(default)]
    pub hooks: Option<Hooks>,
    #[serde(default)]
    pub session: Session,
    /// Files that the host writes under `~/.kalareach`, whole, before any session starts. `{kr}`,
    /// `{root}` are filled in as the file needs it. The name, and the name inside the module.
    #[serde(default, rename = "file")]
    pub files: Vec<OwnFile>,
    #[serde(default)]
    pub stand_in: Option<StandInRules>,
    #[serde(default)]
    pub allow: Allow,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Program {
    /// The names it runs under.
    pub commands: Vec<String>,
    /// Folders of npm packages and of installers that mean it: `@openai/codex`, `claude/versions/`.
    pub packages: Vec<String>,
    /// Where it is installed besides PATH, from the home folder: `.claude/local`.
    pub folders: Vec<String>,
    /// Not offered on these systems.
    pub not_on: Vec<crate::Os>,
    /// First words behind the command that print something and leave: it is not this program then.
    pub prints: Vec<String>,
    /// A coding agent.
    pub agent: bool,
    /// While it runs, the session is this program. `docker` only runs commands.
    pub stays: Option<bool>,
    /// It is waited for: what git or ssh starts is no session of its own.
    pub under: Vec<String>,
    /// It takes seconds to start: words for it wait until its module says it is ready.
    pub slow: bool,
    /// It waits for the person and isn't "working": a pager, a picker.
    pub waits: bool,
    /// Its own checkouts inside a project: `.codex/worktrees`.
    pub checkouts: Vec<String>,
}

/// Facts about a shell that the host uses in the step in which it types.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shell {
    /// One plugin can serve several that read the same words: sh, dash, ash.
    pub kinds: Vec<String>,
    /// "Command Prompt". Empty: "Terminal".
    pub title: String,
    /// A new window joins KalaReach by itself.
    pub joins: bool,
    /// Our lines in it mark each prompt and command.
    pub marks: bool,
    /// It can put a half-typed line aside for one of ours and bring it back.
    pub aside: bool,
    /// The keys that ask for that, as bytes, for each system.
    pub aside_keys: BTreeMap<String, String>,
    /// It takes several lines as one paste.
    pub paste: bool,
    /// Its prompt never reads line by line.
    pub edits: bool,
    /// Ctrl+C at an empty prompt draws no new one.
    pub quiet_stop: bool,
    /// A line that it doesn't take stays in its editor.
    pub keeps_refused: bool,
    /// What before a word skips an alias.
    pub past_alias: String,
    pub scripts: Vec<OwnFile>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StartButton {
    /// `{command}` is the program, `{value}` what was asked for.
    pub line: Option<String>,
    pub ask: Option<String>,
    pub pick: Option<Vec<String>>,
    pub hint: String,
}

/// A button that types keys. A module gives its own with [`crate::Show::commands`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub icon: String,
    pub keys: String,
    #[serde(default)]
    pub ask: Option<String>,
    #[serde(default)]
    pub pick: Option<Vec<Choice>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenRules {
    /// The module gets the screen.
    pub events: bool,
    /// The module takes the keys that Conversation sends.
    pub keys: bool,
    /// Words are typed as they are, without Enter: an editor.
    pub text: bool,
    /// A swipe scrolls it with the wheel.
    pub wheel: bool,
    /// A tap may move the cursor.
    pub cursor: Option<bool>,
    /// The keys that leave it.
    pub quit: Option<String>,
    /// Its own Stop, if that isn't Ctrl+C.
    pub stop: Option<String>,
    /// Words on a screen that a key there would buy something. They come on top of the host's own.
    pub buys: Vec<String>,
}

/// `kr hook <plugin>` is started by the program itself. It is small and knows only this.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hooks {
    /// Where the event's name stands in its JSON.
    pub name: String,
    /// The variable that holds the number of the program's process.
    pub pid: String,
    /// Variables that the module needs.
    pub env: Vec<String>,
    /// It says nothing and does nothing unless this variable is unset or has one of these values.
    pub only_if: BTreeMap<String, Vec<String>>,
    /// These don't wait for a word of the main process.
    pub tell: Vec<String>,
    /// These wait for an answer, a day if need be. All others wait 3 seconds for "I have it".
    pub wait: Vec<String>,
    /// Answers that need nobody.
    pub fixed: Vec<Fixed>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fixed {
    pub event: String,
    /// A field of the event, and what it has to look like (`*` at either end).
    pub when: BTreeMap<String, String>,
    pub print: String,
}

/// What every new session gets for this program.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Session {
    pub set: BTreeMap<String, String>,
    /// Added to a list of paths, after what the person has in it.
    pub add: BTreeMap<String, String>,
    /// Taken away only from this program. `{none}`: set to nothing.
    pub hide: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnFile {
    pub path: String,
    /// A file beside the manifest, which the build puts into the module.
    pub from: String,
    #[serde(default)]
    pub not_on: Vec<crate::Os>,
}

/// `kr` stands in front of this command on PATH.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StandInRules {
    /// The command.
    pub command: String,
    /// Only to change its variables ([`Session::hide`]): the module isn't asked.
    pub only_env: bool,
    pub not_on: Vec<crate::Os>,
    pub env: Vec<String>,
}

/// What the module may do. The host refuses everything else, and a person sees this list before
/// they allow a module of their own.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Allow {
    /// Keys and words for its own program.
    pub types: bool,
    /// Folders of its program, by the variable that can move them: `CLAUDE_CONFIG_DIR = "~/.claude"`.
    pub config: BTreeMap<String, String>,
    /// First words with which it may start its own program again.
    pub run: Vec<String>,
    /// HTTP to ports of its own program on this computer.
    pub http: bool,
    /// Megabytes. At most 256.
    pub memory: Option<u32>,
}

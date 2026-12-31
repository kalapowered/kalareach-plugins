// SPDX-License-Identifier: Apache-2.0

//! What the host has to know about a plugin before any of its code runs: which program it is for,
//! what that needs around it, and what the module may do. A plugin that needs no code is only this
//! file, `<id>.toml`. In a module it is the custom section `kalareach`.
//!
//! The host asks the first half of this of every process in front, at every look, so it is data.
//!
//! A host skips what it doesn't know here, so that a file can say something new and still serve
//! those of before. Only half a [`Rule`] would be another rule: such a file isn't read at all.
//!
//! All of it counts only in a file of KalaReach's signed list. A person's own, which any program of
//! theirs can write, says how a program is found, started and typed into: `name`, `icon`, `order`,
//! `program` without `checkouts`, `start`, `button` and `screen`. One that says more isn't read, and
//! `kr` says why.

use crate::Os;
use crate::talk::Choice;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// The name of the section in a module that holds the manifest as TOML.
pub const SECTION: &str = "kalareach";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    /// 2. A `kr` that doesn't know a version keeps the plugin that it has.
    pub version: u32,
    /// The [`crate::INTERFACE`] of its module. None: it has no module. With one, no other file can
    /// take its commands, and a person's own file with its id changes only how it is offered.
    #[serde(default)]
    pub interface: Option<u32>,
    pub name: String,
    /// The picture on its Start button.
    #[serde(default = "start_icon")]
    pub icon: String,
    /// Where its Start button stands. Lower comes first.
    #[serde(default = "last")]
    pub order: u32,
    /// How the host finds out that this program runs, or is installed.
    #[serde(default)]
    pub program: Program,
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
    /// Files that the host writes under `~/.kalareach`, whole, before any session starts, in this
    /// order.
    #[serde(default, rename = "file")]
    pub files: Vec<OwnFile>,
    #[serde(default)]
    pub stand_in: Option<StandInRules>,
    #[serde(default)]
    pub allow: Allow,
}

fn start_icon() -> String {
    "start".to_owned()
}

fn last() -> u32 {
    100
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    /// The names it runs under, without `.exe`.
    pub commands: Vec<String>,
    /// Folders that nothing else lives in, of npm and of installers: `@openai/codex`,
    /// `claude/versions/`. What runs from there is this program, whatever its file is called.
    pub packages: Vec<String>,
    /// What it calls itself where that is none of its commands. It means the first of those.
    pub called: Vec<String>,
    /// Where it is installed besides PATH, from the home folder: `.claude/local`.
    pub folders: Vec<String>,
    /// Files by its name that are not it.
    pub skip: Vec<Skip>,

    /// A coding agent.
    pub agent: bool,
    pub role: Option<Role>,
    /// While it runs, the session is this program. `docker` only runs commands.
    pub stays: bool,
    /// With these arguments it prints and leaves. Nobody talks to it then.
    pub leaves: Vec<Rule>,
    /// It reads by itself what a person types, so its screen shows. As `stays` if this says nothing.
    pub shows: Option<When>,
    /// It is there for the person alone and never "working": a debugger, a list to pick from. As
    /// `shows` if this says nothing.
    pub waits: Option<When>,
    /// Options that take the next word as their value: `--user`, `-u`. A letter can also stand in one
    /// word with others, as in `-iu root`.
    pub takes_value: Vec<String>,
    /// Its options are whole words behind one dash, as in `-NoProfile`, and no letters.
    pub whole_words: bool,
    /// What stands behind so many words is for another program: `ssh host tar -tf x`.
    pub own_words: Option<u32>,
    /// So many plain words stand in front of the command that it runs: `timeout 5m make`.
    pub before: u32,
    /// Behind its options begins another command, which then decides: `sudo`, `env`, `npx`.
    pub leads: bool,
    /// It runs scripts, which are the programs then.
    pub scripts: Option<Scripts>,

    /// It gives what it runs a terminal of its own and hands on what is typed.
    pub gives_terminal: Option<Where>,
    /// What it runs is somebody else's, and a system can keep such a program to itself.
    pub as_somebody: bool,
    /// It asks for a password by itself.
    pub asks_password: bool,
    /// It has shells of its own in panes, each with a prompt.
    pub panes: bool,
    /// How a shell in a window or a pane of its own finds out: these variables are set (`TMUX`), or
    /// have this value, in any letter case (`TERM_PROGRAM=vscode`, `TERMINAL_EMULATOR=JetBrains*`).
    /// New sessions leave such a window alone.
    pub inside: Vec<String>,
    /// The same on Linux where such a shell has no variable to go by: what started it has one of these
    /// names (`dolphin`).
    pub parents: Vec<String>,
    /// It takes seconds to start: words for it wait until its module says it is ready.
    pub slow: bool,
    /// Its own checkouts inside a project: `.codex/worktrees`.
    pub checkouts: Vec<String>,
}

impl Default for Program {
    fn default() -> Program {
        Program {
            commands: Vec::new(),
            packages: Vec::new(),
            called: Vec::new(),
            folders: Vec::new(),
            skip: Vec::new(),
            agent: false,
            role: None,
            stays: true,
            leaves: Vec::new(),
            shows: None,
            waits: None,
            takes_value: Vec::new(),
            whole_words: false,
            own_words: None,
            before: 0,
            leads: false,
            scripts: None,
            gives_terminal: None,
            as_somebody: false,
            asks_password: false,
            panes: false,
            inside: Vec::new(),
            parents: Vec::new(),
            slow: false,
            checkouts: Vec::new(),
        }
    }
}

/// Both count more than the program that started them: `git log` is a pager then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Shows a page, and waits for the person to leaf on or leave.
    Pager,
    /// Has the person pick a line from a list.
    Picker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    /// On this computer: `sudo`.
    Here,
    /// On another one, or in a container. No path of this one means anything there.
    Away,
}

/// A file that has the program's name and is something else.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Skip {
    /// It lies in a folder of this name,
    pub folder: Option<String>,
    /// unless there is something there whose name begins so.
    pub unless: Option<String>,
    /// It lies beside this file.
    pub beside: Option<String>,
}

/// How a program that runs scripts is told what to run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Scripts {
    /// What the names of scripts end in. The program is called by what is before it.
    pub endings: Vec<String>,
    /// Options behind which stands the program itself, and no script: `-c`.
    pub code: Vec<String>,
    /// With one of these it reads what the person types once the script is over: `python3 -i x.py`.
    pub goes_on: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum When {
    Always(bool),
    /// When one of them holds.
    Rules(Vec<Rule>),
}

/// What the arguments of a program say. All that a rule names has to be so.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    /// One of these is among the arguments. One that ends in `*` only has to begin so.
    pub has: Vec<String>,
    /// And one of these.
    pub also: Vec<String>,
    /// And none of these.
    pub no: Vec<String>,
    /// The very first argument is one of these, or the first word, where `takes_value` says which
    /// options have one behind them: `codex -m gpt login`.
    pub first: Vec<String>,
    /// There are no more words than this that are no options.
    pub words: Option<u32>,
    /// There are more words than this that are no options.
    pub words_over: Option<u32>,
    /// They end with a shell and its options, as in `exec -it web sh`. Right behind an option such
    /// a word is what the option is set to, but not behind one of these.
    pub shell_after: Option<Vec<String>>,
}

/// Facts about a shell that the host uses in the step in which it types. One that nobody has a
/// plugin for is only a name in `kinds`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shell {
    /// One plugin can serve several that read the same words: sh, dash, ash.
    pub kinds: Vec<Kind>,
    /// On these systems its module answers for shells that have none.
    pub answers_for_others: Vec<Os>,
    /// A new window joins KalaReach by itself.
    pub joins: bool,
    /// What our lines in it mark.
    pub marks: Marks,
    /// We have no lines for it there.
    pub marks_not_on: Vec<Os>,
    /// The keys that put a half-typed line aside for one of ours, as bytes, by system (`mac`, `linux`,
    /// `windows`). The shell says by itself whether it can.
    pub aside_keys: BTreeMap<String, String>,
    /// The keys that throw away what was typed at its prompt, after a Stop from a phone. A Ctrl-C
    /// that the shell hasn't noticed yet takes the key behind it, so they begin with a space. They
    /// also end a paste that was cut off.
    pub wipe_keys: BTreeMap<String, String>,
    /// Its prompt never reads line by line.
    pub edits: bool,
    /// The questions of what runs in it that are read as a line, so that Enter follows the answer. The
    /// host can't see that itself on Windows.
    pub answers_with_enter: Questions,
    /// What before a word skips an alias.
    pub past_alias: String,
    /// Its own words that run the file behind them: `source`.
    pub sources: Vec<String>,
    /// Files and folders without a dot in front that it reads at its start by itself: `profile.d`. A `*`
    /// at the beginning stands for the start of a name. Whoever allows a change to one has to have
    /// seen all of it.
    pub reads: Vec<String>,
    /// The variables that its questions get, because the others can be keys: `PROMPT`, `ZDOTDIR`.
    pub env: Vec<String>,
    /// Where its module says how a session starts it ([`crate::call::Call::Launch`]). Elsewhere it
    /// starts as any program does.
    pub launch: Vec<Os>,
    /// Variables that often aren't exported, and the arguments with which the shell prints one:
    /// `ZDOTDIR` in `.zshenv`. The host asks if it isn't set, waits 5 seconds, and takes what stands
    /// behind the last zero byte, because the start file can print too. Its questions get it like
    /// those of `env`.
    pub tells: BTreeMap<String, Vec<String>>,
    /// Its start files are in the Documents folder of Windows, which somebody may have moved.
    pub documents: bool,
    pub check: Option<Check>,
    /// They run in every new window, so they come only with `kr` itself, which was tried with them on
    /// clean computers. A newer version of the plugin in the signed list is taken when its scripts are
    /// the ones that this `kr` has. Otherwise it waits for the `kr` that brings them. The one that
    /// loads the others comes last, because shells start while an update writes them.
    pub scripts: Vec<OwnFile>,
}

/// Questions by their words, in any case.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Questions {
    /// One of these is in it: "(y/n)".
    pub has: Vec<String>,
    /// None of these is its end: "]?".
    pub not_at_end: Vec<String>,
}

impl Questions {
    pub fn include(&self, question: &str) -> bool {
        let question = question.to_lowercase();
        self.has.iter().any(|form| question.contains(&form.to_lowercase()))
            && !self.not_at_end.iter().any(|end| question.ends_with(&end.to_lowercase()))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kind {
    /// The name of its file, without its ending: "pwsh".
    pub name: String,
    /// "PowerShell". Empty: "Terminal".
    pub title: String,
    /// Where it usually is: `{ProgramFiles}/PowerShell/7/pwsh.exe`. The host looks here first.
    pub at: Vec<String>,
    /// Then in this place, seen from a program on PATH: Git Bash is `../bin/bash.exe` from
    /// `git.exe`. Without it, on PATH by its own name.
    pub beside: Option<Beside>,
    /// The person's shell where the system names none: the one with the lowest number that is there.
    pub own: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Beside {
    pub program: String,
    pub path: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Marks {
    #[default]
    None,
    /// Only where a prompt begins.
    Prompts,
    /// Also what runs, and how it ended.
    Commands,
}

/// Runs each kind of the shell once at setup, before our lines go in: Windows can forbid scripts.
/// The host takes this only from plugins of our own list, and only for the shell's own program. It
/// gives it 30 seconds and no window.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    pub args: Vec<String>,
    /// Variables that it runs without.
    pub without: Vec<String>,
    /// What it prints, and what that means.
    pub says: BTreeMap<String, Said>,
    /// It printed something else: no lines, and this for the person, a whole sentence as in
    /// [`Said::tell`].
    pub otherwise: String,
    /// What takes back what it changed. The host notes the program where it did, and runs that with
    /// this at uninstall.
    pub undo: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    /// Our lines can go in.
    pub ok: bool,
    /// It changed something, which uninstall takes back.
    pub changed: bool,
    /// For the person. `{shell}` stands for the name of this one: "Windows PowerShell".
    pub tell: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct StartButton {
    /// It has a button where it is installed.
    pub offer: bool,
    /// `{command}` is the program, `{value}` what was asked for.
    pub line: String,
    /// The button asks for a line first, or offers choices.
    pub ask: Option<String>,
    pub pick: Option<Vec<String>>,
}

impl Default for StartButton {
    fn default() -> StartButton {
        StartButton { offer: true, line: "{command}".to_owned(), ask: None, pick: None }
    }
}

/// A button that types keys. A module gives its own with [`crate::Show::commands`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Button {
    /// Phones keep what a person pinned by it, so it never changes.
    ///
    /// Three ids mean the same in every program. `stop` and `save-open` stand first on phones, because
    /// they are offered for this moment only. `save-open` saves what the program has open and takes
    /// the message that was refused with [`crate::talk::Why::Held`]; once it has gone well, that
    /// message counts as sent. `forget` has no button: it comes when the person has deleted that
    /// message.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub icon: String,
    pub keys: String,
    #[serde(default)]
    pub ask: Option<String>,
    /// Plain words, or a table for each choice.
    #[serde(default, deserialize_with = "choices")]
    pub pick: Option<Vec<Choice>>,
}

fn choices<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Vec<Choice>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Word(String),
        Choice(Choice),
    }
    let all = Option::<Vec<Either>>::deserialize(from)?;
    let one = |either| match either {
        Either::Word(word) => Choice { id: word.clone(), name: word, detail: String::new() },
        Either::Choice(choice) => choice,
    };
    Ok(all.map(|all| all.into_iter().map(one).collect()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenRules {
    /// The first row begins with one of these: so the host knows a program that draws in another
    /// one's process, as nano does under git and ssh.
    pub draws: Vec<String>,
    /// The module gets the screen.
    pub events: bool,
    /// The keys that the module gets, `esc` and the like. The host types all others itself.
    pub takes: Vec<String>,
    /// Words are typed as they are, without Enter: an editor, a program that takes single keys.
    pub text: bool,
    /// The person writes in a file there, so a tap opens no address in it. Without code, a tap on
    /// another line moves the cursor there with the arrow keys.
    pub edits: bool,
    /// A tap may move the cursor at all.
    pub cursor: bool,
    /// The names of its files in which no tap may, though it does in the others: `vim.tiny`.
    pub no_tap: Vec<String>,
    /// The keys that leave it.
    pub quit: Option<String>,
    /// The key that is its own Stop, `esc`, if that isn't Ctrl+C. Empty: no key at all.
    pub stop: Option<String>,
    /// A phone shows Stop only while the line with the cursor holds one of these, for a program that
    /// does nothing with that key at other times. In a narrow terminal that line can have several rows,
    /// and the words must reach the cursor's. Empty: always.
    pub stop_while: Vec<String>,
    /// Words on a screen that a key there would buy something. They come on top of the host's own.
    pub buys: Vec<String>,
}

impl Default for ScreenRules {
    fn default() -> ScreenRules {
        ScreenRules {
            draws: Vec::new(),
            events: false,
            takes: Vec::new(),
            text: false,
            edits: false,
            cursor: true,
            no_tap: Vec::new(),
            quit: None,
            stop: None,
            stop_while: Vec::new(),
            buys: Vec::new(),
        }
    }
}

/// `kr hook <plugin>` is started by the program itself. It is small and knows only this.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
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
    /// Answers that need nobody, printed once the main process has the event. Never for one that
    /// waits: such a file isn't read.
    pub fixed: Vec<Fixed>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Fixed {
    pub event: String,
    /// A field of the event, and what it has to look like: `*` stands for anything, and how the
    /// letters are written does not matter.
    pub when: BTreeMap<String, String>,
    pub print: String,
}

/// What every new session gets for this program.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub set: BTreeMap<String, String>,
    /// Added to a list of paths, after what the person has in it.
    pub add: BTreeMap<String, String>,
    /// Taken away only from this program. `{none}`: set to nothing. All plugins with such a list have
    /// the same one, because the shells' scripts know only one.
    pub hide: BTreeMap<String, String>,
}

/// A placeholder in it is always a whole word, and the host fills it as the file's reader needs it:
/// in the script of a shell with that shell's answer to [`crate::call::Call::Quote`]. Which shell
/// that is says the ending of [`OwnFile::path`], if it is one of the plugin's kinds (`start.sh`), else
/// the plugin's own: `~/.profile` and what it loads are read by bash and by sh. The file of a program
/// that is no shell is JSON, where a placeholder is a whole string: `"{kr}"`. `{kr}` is the
/// program, `{bin}` its folder, `{root}` is `~/.kalareach`, and `{hides}` are the commands of all
/// plugins with [`Session::hide`], each with its own variables behind it as `NAME=value`:
/// `'claude' 'A=' 'codex' 'A=' 'B='`. `{inside}` are the rules of all plugins with
/// [`Program::inside`], for a script that starts nothing in such a window.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OwnFile {
    /// Below `~/.kalareach`.
    pub path: String,
    /// A file beside the manifest, which the build puts into the module.
    pub from: String,
    #[serde(default)]
    pub not_on: Vec<Os>,
    /// It begins with a byte order mark. Without one, PowerShell 5.1 reads another code page.
    #[serde(default)]
    pub bom: bool,
    /// How its lines end, if not with "\n".
    #[serde(default)]
    pub ends: Option<String>,
}

/// `kr` stands in front of this command on PATH.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StandInRules {
    /// The plain name of the command, one of [`Program::commands`].
    pub command: String,
    /// Only to change its variables ([`Session::hide`]): the module isn't asked.
    pub only_env: bool,
    pub not_on: Vec<Os>,
    /// The variables that the module needs.
    pub env: Vec<String>,
    /// The host listens on a port for its screen, see [`crate::stand_in::Act::Proxy`].
    pub proxy: bool,
    /// So many seconds a request there waits for [`crate::stand_in::Act::Let`] before its connection
    /// is closed. Fewer than its screen waits before it sends the request again, or the server gets
    /// both. 10 if it doesn't say.
    pub proxy_waits: Option<u32>,
    /// Set for all that it starts when the person has no room left to watch files on Linux.
    pub unwatched: BTreeMap<String, String>,
}

/// What the module may do. The host refuses everything else, and a person sees this list before
/// they allow a module of their own.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Allow {
    /// Keys and words for its own program.
    pub types: bool,
    /// Folders of its program, by the variable that can move them: `CLAUDE_CONFIG_DIR = "~/.claude"`.
    pub config: BTreeMap<String, String>,
    /// Only these below the ones of `config`: a program's folder can hold the login of its account.
    /// Empty: all of them.
    pub read: Vec<String>,
    /// This in the folder of the session and in every one above it: `.claude/commands`.
    pub above: Vec<String>,
    /// What may stand behind the command when it starts its own program again, word for word:
    /// `["--version"]`. Free words could carry a prompt or an option that runs something.
    pub run: Vec<Vec<String>>,
    /// HTTP to ports of its own program on this computer.
    pub http: bool,
    /// Megabytes. At most 256.
    pub memory: Option<u32>,
}

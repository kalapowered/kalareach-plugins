// SPDX-License-Identifier: Apache-2.0

//! What KalaReach and a plugin say to each other.
//!
//! KalaReach is the host. It loads a plugin's module, which can reach nothing by itself: no file,
//! no program, no network, no terminal. All that it does is to take the events below and to send
//! requests, and the host decides about each of them.
//!
//! A module has one thread and never waits inside a call. It asks for something, returns, and gets
//! the answer as a later event with the number of its request. The SDK makes `async` Rust of that.
//!
//! What holds for every request:
//! - It has exactly one answer, unless it was given up with [`Want::Cancel`].
//! - The host begins them in the order in which they were sent. One that has to wait for something
//!   (typing, HTTP, a program, a stream, time) holds no other one up.
//! - What goes on (a file that grows, a program's output, a socket) is a stream, and the module
//!   takes from it, see [`Want::Next`]. Nothing that it didn't ask for piles up in it.
//! - What one side doesn't know yet does no harm: every list of words has an `Unknown` for a new
//!   one, and new fields have a default. The host reads the number of a request before the rest and
//!   answers one that it can't read with [`Error::NotAllowed`]. The SDK does the same with a reply.
//! - Nothing here is a promise that something is safe. Whether a person has to see a change before
//!   they allow it, whether a key would buy something, whether a file is on another computer: the
//!   host looks at that itself and no module can turn it off.
//! - Nothing is typed or sent on a module's own account: all of it is for a wish of a person or for
//!   a message that waits, see [`On`], and ends with it.
//! - A module may end at any time: it did something wrong, `kr` was updated or started again. The
//!   host starts it again with what it saved last. A person who waited hears "not now", or that
//!   nobody knows if something was typed or sent already. A hook that waits stays, its ask stays on
//!   the phones, and the next instance gets both again. Only once the host gives a module up, or an
//!   instance has had the hook for a minute and asked nobody, does such a hook print nothing, and
//!   the program asks at the computer. Nothing is ever typed again because of all that. A new version
//!   of a module serves only instances that start after it came.
//!
//! What a sandbox can't do: a module that types for its program, answers its hooks or stands in for
//! it can also say yes there. So the host runs the modules of KalaReach's own signed list, and
//! another one only after the person has allowed it by name.

pub mod call;
pub mod diff;
pub mod manifest;
pub mod reply;
pub mod stand_in;
pub mod talk;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use talk::{Answer, Ask, FileRef, PaletteCommand, Said, SessionState, What, Why};

/// Goes up when a module of before can't run any more. What only comes on top has a name in
/// [`Start::can`] instead.
pub const INTERFACE: u32 = 1;

/// In [`Start::can`]: the host takes [`Want::Notify`].
pub const NOTIFY: &str = "notify";

/// Milliseconds since 1970.
pub type Millis = u64;

/// Stands on both sides of the note in a string that was cut: half of what was allowed from its
/// start, `CUT`, the bytes of the whole string, a space, the first 16 hex digits of its SHA-256,
/// `CUT`, the other half from its end. Two strings that were cut are the same if the notes are.
pub const CUT: char = '\u{0}';

/// One message: the length of the header as a `u32` (little endian), the header as JSON, and behind
/// it bytes that don't belong into JSON: keys, a file, what a module saves.
pub fn pack<T: Serialize>(header: &T, tail: &[u8]) -> Result<Vec<u8>, serde_json::Error> {
    let header = serde_json::to_vec(header)?;
    let mut message = Vec::with_capacity(4 + header.len() + tail.len());
    message.extend((header.len() as u32).to_le_bytes());
    message.extend(header);
    message.extend(tail);
    Ok(message)
}

/// The header and the bytes behind it. None if this isn't a message.
pub fn unpack<T: DeserializeOwned>(message: &[u8]) -> Option<(T, &[u8])> {
    let (length, rest) = message.split_first_chunk::<4>()?;
    let (header, tail) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    Some((serde_json::from_slice(header).ok()?, tail))
}

/// A map with numbers for keys, as a list of pairs. As a JSON object its keys would be strings, and
/// serde can't read those back as numbers inside an enum whose name stands among its fields.
mod by_number {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<T: Serialize, S: Serializer>(
        map: &BTreeMap<u16, T>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(map)
    }

    pub fn deserialize<'a, T: Deserialize<'a>, D: Deserializer<'a>>(
        from: D,
    ) -> Result<BTreeMap<u16, T>, D::Error> {
        Vec::<(u16, T)>::deserialize(from).map(|pairs| pairs.into_iter().collect())
    }
}

// ---------------------------------------------------------------------------------- the start

/// The first message of an instance. The tail is what its last one saved, see [`Want::Save`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Start {
    pub host: Host,
    pub role: Role,
    /// What this host can do beyond [`INTERFACE`], by name. A module asks this, never the version.
    #[serde(default)]
    pub can: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Host {
    pub os: Os,
    pub version: String,
    /// `~/.kalareach`.
    pub root: String,
    /// The program `kr`, at the place that stays the same after an update.
    pub program: String,
    pub home: String,
    /// Where files from phones land.
    pub uploads: String,
    /// The plugin's own folder, for what it keeps on this computer, see [`Want::Write`].
    pub own: String,
    /// The folders of the program that the manifest names in `allow.config`, by their variables: as
    /// the variable says in this process, or else the usual one.
    #[serde(default)]
    pub config: BTreeMap<String, String>,
    /// The person has switched KalaReach off.
    #[serde(default)]
    pub off: bool,
}

/// So much a plugin keeps in its own folder.
pub const OWN_BYTES: usize = 64 << 20;
pub const OWN_FILES: usize = 1000;

/// Whether a plugin may call a file of its own so.
pub fn is_file_name(name: &str) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    (1..=100).contains(&name.len())
        && name.chars().all(fine)
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !is_device(name)
}

/// Windows has these in every folder, with anything behind a dot: "con", "nul.txt", "com1.json".
fn is_device(name: &str) -> bool {
    let name = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let numbered = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    ["con", "prn", "aux", "nul"].contains(&name.as_str())
        || numbered.is_some_and(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()))
}

/// One module file runs on all systems, so this is asked at run time. Paths follow the rules of
/// this system: the SDK has a type for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

/// What an instance is for.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Role {
    /// It follows one process of its program, from when that came to the front or its first hook
    /// came, until that process ends. A session can have several: one suspended, one behind an
    /// editor, some in the panes of tmux.
    Program(Program),
    /// It runs in the person's terminal in the place of its program, in a process of its own. That
    /// one lives through every restart and update of the main process.
    StandIn(stand_in::StandIn),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Program {
    pub session: String,
    pub process: Process,
    /// Where the process works: the folder of the session, or its own if that is another one.
    pub folder: String,
    /// It has the terminal. None: a hook came from it, and it is in a pane or behind something.
    pub front: Option<u64>,
    /// The words that started it, when they were typed at our prompt: an alias of the person.
    #[serde(default)]
    pub typed: Option<String>,
    /// The number that the last instance gave [`Want::Save`]. None: nothing was saved.
    #[serde(default)]
    pub saved: Option<u32>,
    /// The ids that the conversation of this session has from this plugin already, in order. Not only
    /// those of this process: the same conversation can be opened twice in one window.
    #[serde(default)]
    pub known: Vec<String>,
    /// The messages that wait, were on their way or are held: its own, and those of processes that
    /// have ended. One of those belongs to the first instance that takes it up, by [`Want::Wait`],
    /// [`Want::Sending`], [`Want::Hold`], [`Want::Forget`] or typing for it, and nobody else can do
    /// anything with it any more. Later changes that the module didn't make come as
    /// [`Event::Waits`].
    #[serde(default)]
    pub waits: Vec<Waits>,
    /// The process is another one's, git's or ssh's, and this program draws in it: the host knew it
    /// by its first row.
    #[serde(default)]
    pub drawn: bool,
    /// It runs on another computer, so no path on this one means anything to it.
    #[serde(default)]
    pub away: bool,
    /// What the one before it left for it, see [`AtPrompt`].
    #[serde(default)]
    pub parcel: Option<Parcel>,
}

/// What an instance left for the one of the program that is started again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parcel {
    pub text: String,
    /// The wish that it is for: this instance answers it.
    pub person: u64,
}

/// A process and not only its number, because numbers are used again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    /// When it started, as its system counts.
    pub started: u64,
    /// Its process group. On Windows the same as `pid`.
    pub group: u32,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The one it runs in. That of the session can be another: `cd shop && claude`.
    #[serde(default)]
    pub folder: Option<String>,
    /// It has a terminal, and that isn't the one of this session: a pane of tmux.
    #[serde(default)]
    pub elsewhere: bool,
    /// A stand-in of ours answers for this process, see [`Want::Join`].
    #[serde(default)]
    pub stand_in: bool,
}

// ---------------------------------------------------------------------------------- host to module

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// Its process has the terminal now. What a phone sends from now on names this number.
    Front {
        number: u64,
    },
    /// Another program has the terminal, or this one is suspended. Its buttons are gone from the
    /// phones. The conversation goes on, and its asks still count.
    Behind,
    /// The process has ended, or the session is over and it goes on elsewhere. The module has five
    /// more seconds for what is left: the last lines of a file, the messages in them.
    Ended,
    /// Messages were deleted, held by a Stop or sent by the host. All that there are now.
    Waits {
        waits: Vec<Waits>,
    },
    /// The screen changed. Only if its manifest says `[screen] events`, and only in front. At most
    /// one each 30 ms while a phone looks or it holds the keyboard, else one each 250 ms, and
    /// always one more once the screen is at rest. Two that the module hasn't read become one, with
    /// the rows of both.
    Screen(Screen),
    Desk(Desk),
    Phones(Phones),
    /// A person wants something. It has exactly one answer, [`Want::Did`]. `by`: so long the phone
    /// waits, 5 seconds for a button and 40 at most. After that the host has answered by itself, and
    /// nothing is typed or sent for it any more: the person may have tapped again.
    Person {
        id: u64,
        by: Millis,
        wish: Wish,
    },
    /// A hook of its program. The bytes of the event are the tail, as they came. One from a process
    /// that isn't in this terminal comes first to the instance in front, which may show what that
    /// process does, and counts as taken, with all later ones of that process, until this one says
    /// [`Want::PassOn`]: within a second for one that doesn't wait. Two seconds later the instance is
    /// asked again. One that waits comes again to the next instance, with the same id.
    Hook(Hook),
    /// The hook's process has printed the answer, or is gone without; `printed` is None where nobody
    /// can say which. An ask that belongs to it stays open for one more second, so that the module can
    /// say how it ended.
    HookOver {
        hook: String,
        printed: Option<bool>,
    },
    /// The first answer to one of its asks. Later ones don't get here, and neither does one with a
    /// choice that wasn't offered. `of`: the request that asked this. If that wasn't the last one for
    /// this ask, the module has changed the question meanwhile: the answer counts for nothing, and the
    /// host tells the phone. Else the module has 14 seconds to pass it on and to say how that went,
    /// [`Want::Answered`].
    Answer {
        ask: String,
        of: u64,
        answer: Answer,
    },
    /// To a request with this number. The tail holds the bytes, where there are some.
    Reply {
        to: u64,
        reply: Reply,
    },
    /// Only for [`Role::StandIn`].
    StandIn(stand_in::Happened),
    #[serde(other)]
    Unknown,
}

/// The screen as one consistent picture. Rows come only when they changed; the first time and after
/// a new size all of them come.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Another picture has another number. It goes up.
    pub picture: u64,
    /// All output before this place is in the picture.
    pub printed: u64,
    pub cols: u16,
    pub lines: u16,
    #[serde(default, with = "by_number")]
    pub rows: BTreeMap<u16, Row>,
    pub cursor: (u16, u16),
    pub cursor_shown: bool,
    /// The alternate screen: what is on it is no history.
    pub full: bool,
    pub app_cursor: bool,
    pub paste: bool,
    pub mouse: bool,
    /// None: nobody can say. So it is on Windows, and then [`Only::reads`] must stay out.
    #[serde(default)]
    pub reads: Option<Reads>,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// Without the spaces at its end.
    pub text: String,
    /// It goes on in the next one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wraps: bool,
    /// Somebody typed spaces at its end, and it goes on to this column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u16>,
    /// The columns that are the second half of a wide letter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wide: Vec<u16>,
    /// From this column on it is drawn faint, as a hint in an empty box is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faint: Option<u16>,
    /// Addresses behind text, with the columns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<(u16, u16, String)>,
}

/// How the terminal takes what is typed now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reads {
    /// Key by key: an editor, an agent, a shell at its prompt.
    #[default]
    Keys,
    /// Line by line, and it shows what is typed.
    Lines,
    /// It doesn't show it. Nothing of a password ever goes to a module.
    Unshown,
    #[serde(other)]
    Unknown,
}

/// The person at the computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desk {
    /// A window shows this session.
    pub window: bool,
    /// How many times somebody has typed there, or in Terminal on a phone. A guard for
    /// [`Only::desk`].
    pub keys: u64,
    pub last: Option<Millis>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phones {
    /// One of them shows this session now.
    pub look: bool,
    /// All of them can show a message that a stop held back.
    pub show_held: bool,
    /// None is paired, so nobody but the person at the computer can answer. An earlier `kr` doesn't
    /// say.
    #[serde(default)]
    pub none: bool,
}

/// What a person wants. The host has checked that it was meant for this program.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "wish", rename_all = "snake_case")]
pub enum Wish {
    /// Words from the box, with files that are on this computer already.
    Say {
        text: String,
        #[serde(default)]
        files: Vec<FileRef>,
        #[serde(default)]
        now: bool,
    },
    /// One of its buttons: "model" of `claude/model`.
    Run {
        button: String,
        /// The [`talk::Choice::id`] of what was picked, or the line that was typed.
        #[serde(default)]
        value: Option<String>,
    },
    /// Stop. The host has noted the time and holds what waits; what was asked for before it is not
    /// typed any more, what is left of an earlier Stop too: go on with that for this one. If the
    /// module says neither [`Want::Has`] nor [`Want::Did`] within 300 ms, or says [`Did::Plain`], the
    /// host presses the key that the manifest names, or Ctrl+C.
    Stop,
    /// Keys on what Conversation shows of a full screen. Only those that the manifest names in
    /// `[screen] takes`; the host types all others itself.
    Keys { keys: Vec<String> },
    /// The cursor was dragged to this row and column of the whole screen, on this picture.
    MoveTo { picture: u64, row: u16, col: u16 },
    /// A swipe, up to 200 rows. Down is more than zero.
    Scroll { rows: i16 },
    /// Files to open in it.
    Open { files: Vec<FileRef> },
    /// The whole output of one of its items.
    Output { item: String },
    /// "Send" on a message that was held. It is this module's now and waits again.
    SendHeld { item: String, message: Message },
    #[serde(other)]
    Unknown,
}

/// Exactly what the hook's process read from its program, and what that process knew.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hook {
    /// The same after the main process was started anew: a permission can wait for a day.
    pub id: String,
    /// The one that the manifest names: "PermissionRequest".
    pub name: String,
    pub pid: u32,
    /// The variables that the manifest names, where they are set.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// When its process started.
    pub since: Millis,
    /// It stays until [`Want::Print`], and prints that. The others are gone already.
    pub waits: bool,
}

// ---------------------------------------------------------------------------------- module to host

/// The tail holds the bytes, where a request has some.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    /// Its own number for this request, never used twice by an instance.
    pub id: u64,
    pub want: Want,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "want", rename_all = "snake_case")]
pub enum Want {
    // ---- What phones see
    /// Puts an item into the conversation, or replaces the one with this id in its place. The id
    /// comes from the program (its own id of a message), never from a counter, so that reading
    /// again changes nothing. `only_new`: leaves one alone that is there. [`Reply::Yes`]: it is new.
    Put {
        item: String,
        what: What,
        #[serde(default)]
        at: Option<Millis>,
        #[serde(default)]
        only_new: bool,
    },
    /// The ids and texts of its items whose id begins so. [`Reply::Written`].
    Written {
        start: String,
    },
    Show(Show),
    /// Words that the program has for the person now, and that need no answer. The host puts them into
    /// the conversation as what the program wrote, and notifies phones of them. It does neither for
    /// an item that is there already, so that reading again rings nobody. Without an `item` they
    /// stand there already, and phones are only notified, each time this is said. `at`: when the
    /// program said it. What is older than ten minutes by then rings nobody. Of several within ten
    /// seconds only the last one rings, and none does while somebody is at the session.
    /// [`Reply::Done`]. Only where [`Start::can`] names [`NOTIFY`].
    Notify {
        #[serde(default)]
        item: Option<String>,
        text: String,
        #[serde(default)]
        at: Option<Millis>,
    },
    /// The answer to a person's wish. The words are for people.
    Did {
        person: u64,
        how: Did,
    },
    /// "I am on it", the first thing to say for a Stop. [`Reply::Yes`]: the host presses nothing for
    /// it, also not when the module ends before its [`Want::Did`]. [`Reply::No`]: it was too late, the
    /// host has pressed the key. Then press none, because a second Esc can mean something else.
    Has {
        person: u64,
    },

    // ---- Messages that wait. The host owns them: they outlive the module and the main process.
    /// Shows it as waiting. Before the program gets it, so that a crash between loses nothing. Also
    /// puts one back that surely didn't get through. Phones see the row once it has waited for 300
    /// ms, so one that the program takes at once never says that it waits.
    Wait {
        item: String,
        message: Message,
        #[serde(default)]
        at: Option<Millis>,
    },
    /// From now on the program may have it. [`Reply::Yes`] comes once the session's holder keeps
    /// that, and the request that hands the message over comes after it. [`Reply::No`]: it doesn't
    /// wait any more. An instance that starts later sees [`Stands::Sent`] and looks for it in the
    /// conversation, and never sends it a second time by itself. A Stop doesn't hold it: a program can
    /// have a queue of its own, and only the module knows when it surely got it back.
    ///
    /// Where its words are typed ([`On::Message`]), the host does all of this by itself before the
    /// first letter, and puts it back only if nothing was typed: else an end between the words and
    /// the Enter would bring them a second time.
    Sending {
        item: String,
    },
    /// The program has it: the row stops waiting. [`Reply::Yes`] once, for whoever is first.
    Took {
        item: String,
    },
    /// Stopped before it was taken: only a person sends it now.
    Hold {
        item: String,
    },
    /// Surely not taken and not wanted. Its row says this instead, as [`talk::What::Note`] does:
    /// "Taken back at the computer." If no phone has seen the row yet, there is none.
    Forget {
        item: String,
        text: String,
        #[serde(default)]
        bad: bool,
    },

    // ---- Questions to the person
    /// Shows it on every phone. The same id again changes it, and rings nobody twice. A phone answers
    /// what it had on its screen: once anything changed that a yes covers, the host takes no answer to
    /// what was there before, and lets none that the module has got already do anything.
    ///
    /// The number of this request says which question an answer is for: it is the `of` of all that is
    /// said about that answer. What names an older one does nothing.
    Ask(Ask),
    /// It is over without an answer of a phone.
    Unask {
        ask: String,
        of: u64,
        how: Over,
    },
    /// What became of the answer. A phone says "Allowed" only after `Taken`.
    Answered {
        ask: String,
        of: u64,
        how: Taken,
    },
    /// What on the screen waits for a key, and no hook says so. The host compares the rows that the
    /// card names and no others: it shows the card once they have stood still for 1.2 s, takes one
    /// key for as long as they read the same, and types it itself. None: nothing waits.
    Card {
        card: Option<Card>,
    },

    // ---- The keyboard
    /// One writer at a time for one program, the host's own keys too. [`Reply::Yes`]: it is ours.
    Keyboard {
        wait: u32,
    },
    LetGo,
    /// Types the tail. [`Reply::Typed`].
    Type(Type),

    // ---- Hooks
    /// Prints the tail, which is JSON, as the hook's answer. Without a tail the hook prints nothing and
    /// ends. Words once, and only `on` the [`On::Answer`] to an [`Ask`] that names this hook: several
    /// can wait at the same time, a question can change, and a yes is for one of them. Once that is
    /// over they fail with [`Error::NotSent`]. What needs nobody stands in the manifest.
    Print {
        hook: String,
        #[serde(default)]
        on: On,
    },
    /// The hook isn't about this process, or no longer. Another instance gets it, a new one if need
    /// be, with all others of that process that are open.
    PassOn {
        hook: String,
    },

    // ---- After a restart
    /// How this conversation is opened again once the computer was restarted. None: nothing to open.
    Reopens {
        with: Option<Reopens>,
    },
    /// For when the program has left and the shell is back. Ask before the key that makes it leave:
    /// [`Reply::Done`], or [`Error::Failed`] when its line can't be typed again, as one with several
    /// commands. From then on the wish is the next instance's to answer, and it has the same number
    /// there. None takes it back, and the wish is this one's again.
    AtPrompt {
        with: Option<AtPrompt>,
    },
    /// Keeps the tail for the next instance for this process, with all that was put before it. At
    /// most 1 MiB. Send it whenever something changed that reading again wouldn't bring back.
    /// [`Reply::Done`] comes once the session's holder has it: wait for that before a key that can't
    /// be taken back, such as the one that puts a draft aside.
    Save {
        format: u32,
    },

    // ---- Files: only those of its program (`[allow] config` in the manifest), of the session's folder,
    // ---- of uploads and of its own folder. Never one on another computer.
    /// [`Reply::Bytes`]
    Read {
        path: String,
        #[serde(default)]
        from: u64,
        most: u32,
    },
    /// A file that grows, from this byte on: [`Reply::Stream`]. It need not be there yet. The host
    /// looks each `every` milliseconds. A string in a line of JSON that has more bytes than `cut`
    /// comes cut, because a picture in a transcript has megabytes, see [`CUT`]. Who asks for bytes
    /// and not for lines gets all of them.
    Follow {
        path: String,
        #[serde(default)]
        from: u64,
        every: u32,
        #[serde(default)]
        cut: Option<u32>,
    },
    /// [`Reply::Place`]: where the line begins that is `lines` before this place.
    LineBefore {
        path: String,
        at: u64,
        lines: u32,
    },
    /// [`Reply::File`]
    Look {
        path: String,
    },
    /// [`Reply::Files`]
    List {
        path: String,
    },
    /// Into [`Host::own`], whole or not at all: at most [`OWN_FILES`] with [`OWN_BYTES`] in all. The
    /// name is that of a file on every system, see [`is_file_name`].
    Write {
        name: String,
    },
    /// Out of its own folder.
    Remove {
        name: String,
    },
    /// What a turn made. The host looks at each file and puts at most five cards. For one that is
    /// read back, see [`Made::until`], it answers [`Reply::Files`].
    Made(Made),

    // ---- Programs and what they serve: only its own program and what runs below it
    /// Starts its own program once more, for what only that knows: [`Reply::Stream`] of its output.
    /// The tail goes to its input. It ends with the instance, and all below it.
    Run(Run),
    /// [`Reply::Process`]: None once it has ended. Also for one whose hook came here, and for a
    /// stand-in of this plugin in another session.
    Process {
        pid: u32,
    },
    /// Web addresses on this computer in this text. Ports that the program and all below it start to
    /// listen on while it works, and for 20 seconds after, the host finds by itself. It watches them
    /// all and keeps their cards.
    Links {
        #[serde(default)]
        text: String,
    },
    /// To an address on this computer that its own program gave it. [`Reply::Http`].
    Http(Http),
    /// The same with an answer that goes on for hours: [`Reply::Stream`].
    HttpStream(Http),
    /// The stand-in of this process: [`Reply::Stream`], lines both ways. It waits up to 10 seconds for
    /// one that has just started. The stream's end means that the stand-in or its connection has gone;
    /// joining again is right as long as the process lives. [`Error::Gone`]: the process is the plain
    /// program now.
    Join,

    // ---- Streams
    /// What comes next, at most this many bytes, as soon as there is something: [`Reply::Piece`].
    /// `lines`: only whole lines, and one that is longer than `most` comes whole. `now`: it looks at
    /// once and answers also when there is nothing.
    Next {
        of: u64,
        most: u32,
        #[serde(default)]
        lines: bool,
        #[serde(default)]
        now: bool,
    },
    /// The tail goes in. `on`: only as long as that lasts, else [`Error::NotSent`].
    Tell {
        to: u64,
        #[serde(default)]
        on: On,
    },
    Close {
        of: u64,
    },

    // ---- Time and the rest
    /// [`Reply::Done`] after so many milliseconds.
    Sleep {
        ms: u32,
    },
    /// The answer isn't wanted any more. What was done stays done. This one has no answer itself.
    Cancel {
        id: u64,
    },
    /// Only for [`Role::StandIn`].
    StandIn(stand_in::Act),
    #[serde(other)]
    Unknown,
}

/// Only what is there changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<SessionState>,
    /// One line about what it does now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// All its buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<PaletteCommand>>,
    /// It works and takes more words: both ways to send make sense.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_queue: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes_files: Option<bool>,
    /// Conversation shows messages, or this part of the screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<Shown>,
    /// It is ready for words. Until then the host keeps them for up to 20 seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

/// What Conversation shows of a program that draws. The host adds colour and weight.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "as", rename_all = "snake_case")]
pub enum Shown {
    Messages,
    /// The host's own way to show any screen. A module that can't follow its program says this. For an
    /// agent it has only the keys that dismiss or leave, because Enter could allow something there.
    /// It is the same while no module runs for it, and then no message goes to it.
    Plain,
    Rows {
        /// Of this picture, and never put on the next one.
        picture: u64,
        first: u16,
        last: u16,
        /// Columns at the left that aren't text, such as numbers of lines.
        #[serde(default)]
        margin: u16,
        /// There is a cursor that a finger can drag.
        #[serde(default)]
        cursor: bool,
        /// A row that is full goes on in the next one.
        #[serde(default)]
        wraps: bool,
        #[serde(default)]
        title: String,
        #[serde(default)]
        status: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Did {
    Done,
    /// Do what you would do without me: by the manifest, with keys, the wheel, the arrow keys.
    Plain,
    Text {
        text: String,
    },
    No {
        why: Why,
        text: String,
    },
    /// It may have happened. Never said when it surely didn't.
    Unsure {
        text: String,
    },
}

/// Words of a person that wait.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// The program's own id of the conversation that they were for.
    pub conversation: String,
    pub said: Said,
    /// What the module needs to send it. The host only keeps it.
    #[serde(default)]
    pub send: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waits {
    pub item: String,
    pub stands: Stands,
    pub message: Message,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    Waits,
    /// It was on its way when the last instance ended.
    Sent,
    Held,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "over", rename_all = "snake_case")]
pub enum Over {
    /// Somebody answered at the computer.
    Here {
        reply: String,
    },
    Gone,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "taken", rename_all = "snake_case")]
pub enum Taken {
    Taken,
    Unsure,
    /// It didn't get through, and the ask is over or stays, with a word for people.
    Refused {
        text: String,
        over: bool,
    },
}

/// A dialog that the program draws.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    /// The one in which its rows read as they should.
    pub picture: u64,
    /// Those that belong to it, without pictures, empty ones and advertising, and without one in
    /// which something turns or counts: a key would never fit it. The one that shows which entry is
    /// marked has to be here: once somebody types at the computer, no key goes in until one of these
    /// rows changes.
    pub rows: Vec<u16>,
    /// What the person reads in place of these rows, where the program's own words don't say what the
    /// keys do here. At most as many. Only `rows` are compared before a key goes in.
    #[serde(default)]
    pub says: Vec<String>,
    /// Its question in a line.
    pub text: String,
    /// "up", "down", "enter", "esc", "1", "y". The host leaves out what may not be offered. Once a
    /// key went in that isn't an arrow, no other does until the card's rows, words or keys change.
    pub keys: Vec<String>,
    /// The keys that go in for one of them, where that isn't the key itself: "2" is "down" and
    /// "enter".
    #[serde(default)]
    pub types: BTreeMap<String, Vec<String>>,
    /// Only a way back: this is about money, or not all of it is in view.
    #[serde(default)]
    pub only_back: bool,
    /// The name of a page that the person opened to read, such as "Usage", and that waits for
    /// nothing. No phone rings for it. `says` is then the page from its top, each line whole however
    /// wide the terminal is, with an empty one between its parts, and may have more lines than
    /// `rows`. "esc" has to close it. The other keys only show more of it: "left" and "right" its
    /// tabs, "pageup" and "pagedown" what is above and below.
    #[serde(default)]
    pub page: Option<String>,
}

/// What typing or sending is for. It ends with a Stop that came after it, also when the module hasn't
/// read that one yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum On {
    /// Nothing is typed.
    #[default]
    Nobody,
    /// This wish, until its [`Want::Did`] or its `by`.
    Person { person: u64 },
    /// This message, until it was taken, is held or forgotten. Its words are typed once: when it was
    /// on its way already, only keys go in for it.
    Message { item: String },
    /// The answer to what the request `of` asked, until its [`Want::Answered`], 14
    /// seconds at most.
    Answer { ask: String, of: u64 },
    /// The person's last Stop, for as long as nobody has wished or typed anything since: an agent can
    /// go on by itself later, once a command in the background has ended. Only the key that stops it.
    Stop,
}

/// Types only if all of it is so in the step in which the first byte is typed. That its own process
/// reads the terminal and is in front, and that what this is for still lasts, is always asked, also
/// between the pieces: words for a program never reach the shell behind it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Type {
    pub on: On,
    /// Words: the host takes out what isn't text, but for one Enter (`\r`) at the end, and pastes
    /// several lines as one if the program takes that. They go in pieces of 256 bytes. Otherwise the
    /// tail is keys and goes in one write, because half of an arrow key is an Esc.
    pub words: bool,
    /// Words, and never as a paste: a line break is typed as Ctrl+J.
    pub by_hand: bool,
    pub only: Only,
    /// Between two pieces: stops if a row has one of these words now and none had it at the first
    /// byte. A dialog that opens while we type.
    pub unless: Vec<String>,
    /// Gives up after so many milliseconds. What wasn't read by then is taken back.
    pub within: Option<u32>,
}

/// Nobody can say which program of a group reads the terminal. So keys and words need a look at the
/// screen: with no row, no picture and no place here, nothing is typed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Only {
    /// These rows of the screen still read exactly so. Leave out rows that always change.
    #[serde(with = "by_number")]
    pub rows: BTreeMap<u16, String>,
    pub cursor: Option<(u16, u16)>,
    /// The whole picture is still this one.
    pub picture: Option<u64>,
    /// Nothing was printed after this place.
    pub printed: Option<u64>,
    /// Nobody typed since [`Desk::keys`] was this.
    pub desk: Option<u64>,
    pub reads: Option<Reads>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "typed", rename_all = "snake_case")]
pub enum Typed {
    /// The program has read all of it.
    Read,
    /// It has read so many bytes, and the rest was taken back.
    Part { read: u32 },
    /// Nothing was typed.
    No { why: Not },
    /// Nobody can say. It may have been read.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Not {
    /// The process has left, or another one reads the terminal.
    Gone,
    /// The screen isn't as it was asked for. Look again.
    Screen,
    Desk,
    Reads,
    Stopped,
    /// It took too long.
    Late,
    /// A key that would buy or agree to something for the person.
    Never,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reopens {
    pub folder: String,
    /// "Claude Code".
    pub name: String,
    /// What comes behind the command: `--resume`, `0b1c`. The plugin of the shell quotes each.
    pub args: Vec<String>,
}

/// The program has left. As soon as the shell takes a line, and within 10 seconds, it is started
/// again with this file, by the word that the person typed for it, and the next instance gets the
/// parcel. Not if it was one of several commands in a line, not after a Stop, not once anything else
/// was typed at the prompt, and not once the person has an answer or their time is over.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AtPrompt {
    pub file: Option<String>,
    pub parcel: String,
    /// The wish that this is for. The next instance answers it; if none comes, the host does.
    pub person: u64,
}

/// What happened in a turn that may have made files. The host finds the names in it, looks at each
/// file and puts the cards. One that nothing here names gets none.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Made {
    pub since: Millis,
    pub folder: String,
    pub reply: String,
    pub ran: Vec<Command>,
    pub wrote: Vec<Written>,
    /// Those that have a card already.
    pub shown: Vec<String>,
    /// This turn was read back, and was over at this time. The host puts no card, and answers with
    /// the files that the turn names and that were last changed before it was over.
    pub until: Option<Millis>,
}

/// So many of a turn's commands and of its texts count, the newest, and so many bytes of each. A turn
/// can go on for a day, and an instance couldn't hold all that happened in it.
const COUNT: usize = 2000;
const BYTES: usize = 4 << 20;

impl Made {
    pub fn has_run(&mut self, command: Command) {
        self.ran.push(command);
        only_newest(&mut self.ran, |ran| ran.command.len());
    }

    pub fn has_written(&mut self, wrote: Written) {
        self.wrote.push(wrote);
        only_newest(&mut self.wrote, |wrote| wrote.text.len());
    }
}

fn only_newest<T>(all: &mut Vec<T>, size: impl Fn(&T) -> usize) {
    let mut bytes = 0;
    let fits = |one: &&T| {
        bytes += size(one);
        bytes <= BYTES
    };
    let stay = all.iter().rev().take(COUNT).take_while(fits).count();
    all.drain(..all.len() - stay);
}

/// A command that ran, with the scripts that it starts: a file that it names counts if it changed
/// after `at`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Command {
    pub command: String,
    /// The name of the shell that ran it: "bash". Without one it is read as most shells here would.
    pub shell: Option<String>,
    pub folder: String,
    pub at: Millis,
}

/// Text that was written into this file. What it names counts once a command runs the file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Written {
    pub path: String,
    pub text: String,
    pub at: Millis,
}

/// Its own program, with other arguments: one of the lines in [`manifest::Allow::run`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub args: Vec<String>,
    pub folder: String,
    /// `*` at the end stands for the rest of a name.
    pub unset: Vec<String>,
    pub within: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Http {
    /// For whatever does something for a person: it isn't sent once that is over
    /// ([`Error::NotSent`]).
    pub on: On,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub within: u32,
    /// A string in the JSON of the answer, or in a line of it, that has more bytes comes cut, see
    /// [`CUT`]. Who asks for bytes and not for lines gets all of them.
    pub cut: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Done,
    Yes,
    No,
    Failed {
        error: Error,
        words: String,
    },
    Stream {
        stream: u64,
        #[serde(default)]
        status: u16,
    },
    Piece(Piece),
    Written {
        items: Vec<(String, String)>,
    },
    Typed(Typed),
    /// The tail. `size` is that of the whole file.
    Bytes {
        size: u64,
    },
    Place {
        at: u64,
    },
    File {
        file: Option<FileInfo>,
    },
    Files {
        files: Vec<FileInfo>,
    },
    Process {
        process: Option<Process>,
    },
    /// The tail is the body.
    Http {
        status: u16,
        #[serde(default)]
        headers: Vec<(String, String)>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    /// Its manifest or the host doesn't allow it.
    NotAllowed,
    NotFound,
    /// It surely never reached the other side.
    NotSent,
    /// It was sent, and nothing clear came back: it may have been done.
    Unsure,
    TimedOut,
    TooLarge,
    /// The stream, the hook, the ask or the process is gone.
    Gone,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    /// In full, with links followed.
    pub path: String,
    pub size: u64,
    pub changed: Millis,
    pub folder: bool,
}

/// From a stream, with the bytes in the tail. One over HTTP that broke off fails with
/// [`Error::Gone`] once all that came whole was asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Piece {
    /// The place of the first byte, in a file.
    pub at: u64,
    /// Where each line begins, if some of them were cut and the bytes don't tell.
    pub starts: Vec<u64>,
    /// The file is another one now, or shorter, and this is from its start.
    pub again: bool,
    /// Nothing more comes.
    pub over: bool,
    /// Of a program that has ended.
    pub exit: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one side packs, the other one reads: as JSON it is the same again.
    fn there_and_back<T: Serialize + DeserializeOwned>(header: T) {
        let message = pack(&header, b"tail").unwrap();
        let (read, tail) = unpack::<T>(&message).expect("it can be read");
        assert_eq!(serde_json::to_value(&read).unwrap(), serde_json::to_value(&header).unwrap());
        assert_eq!(tail, b"tail");
    }

    #[test]
    fn rows_are_read_as_they_were_sent() {
        let row = Row { text: "> ".into(), faint: Some(2), ..Row::default() };
        there_and_back(Event::Screen(Screen { rows: [(3, row)].into(), ..Screen::default() }));
        let only = Only { rows: [(3, "> ".into())].into(), ..Only::default() };
        there_and_back(Request { id: 1, want: Want::Type(Type { only, ..Type::default() }) });
        there_and_back(Event::Reply { to: 1, reply: Reply::Typed(Typed::Part { read: 7 }) });
    }

    #[test]
    fn of_a_turn_without_an_end_only_the_newest_counts() {
        let mut made = Made::default();
        for at in 0..5000 {
            made.has_run(Command { command: "make".into(), at, ..Command::default() });
            let text = "x".repeat(10_000);
            made.has_written(Written { path: "a.py".into(), text, at });
        }
        assert_eq!((made.ran.len(), made.ran[0].at), (COUNT, 3000));
        assert_eq!((made.wrote.len(), made.wrote[0].at), (BYTES / 10_000, 5000 - 419));
    }

    #[test]
    fn what_is_new_harms_nobody() {
        let new = serde_json::json!({ "event": "weather", "rain": [1, 2] });
        let message = pack(&new, &[]).unwrap();
        assert!(matches!(unpack::<Event>(&message), Some((Event::Unknown, _))));
        let new = serde_json::json!({ "event": "reply", "to": 7, "reply": { "reply": "rain" } });
        let message = pack(&new, &[]).unwrap();
        assert!(matches!(
            unpack::<Event>(&message),
            Some((Event::Reply { to: 7, reply: Reply::Unknown }, _))
        ));
        let new = serde_json::json!({ "reply": "typed", "typed": "no", "why": "raining" });
        assert!(matches!(
            serde_json::from_value(new).unwrap(),
            Reply::Typed(Typed::No { why: Not::Unknown })
        ));
        let new = serde_json::json!({ "reply": "failed", "error": "raining", "words": "" });
        assert!(matches!(
            serde_json::from_value(new).unwrap(),
            Reply::Failed { error: Error::Unknown, .. }
        ));
        let new = serde_json::json!("raining");
        assert_eq!(serde_json::from_value::<Reads>(new.clone()).unwrap(), Reads::Unknown);
        assert_eq!(serde_json::from_value::<Stands>(new.clone()).unwrap(), Stands::Unknown);
        assert_eq!(serde_json::from_value::<Why>(new).unwrap(), Why::Other);
    }
}

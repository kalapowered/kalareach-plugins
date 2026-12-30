// SPDX-License-Identifier: Apache-2.0

//! A plugin in the person's terminal, in the place of its program. Codex and OpenCode have a server
//! and a screen: the stand-in starts both and passes what they say to each other, so that a phone
//! can take part.
//!
//! The host does everything that can go wrong with a terminal: it finds the program, starts and
//! ends processes, keeps the terminal's modes, watches over us with a second process, passes
//! signals on and gives the exit code. If the module is missing, fails, or hasn't said [`Act::Go`]
//! within 10 seconds, the host becomes the plain program with the arguments as the person gave
//! them, once. The module can ask for the same with [`Act::Plain`] until its first [`Act::Later`].
//! After that a failure ends what runs here, puts the terminal back and becomes the plain program with
//! the words that open the same conversation, or says how to go on where there are none.
//!
//! It never comes to a module at all when the manifest already says that the words only print
//! something, outside a session, without a terminal, or while KalaReach is off.
//!
//! Every [`crate::Want`] that isn't about phones, hooks or typing is open to this role too, before
//! `Go` as well: files, [`crate::Want::Run`], HTTP to what it started itself, time.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StandIn {
    /// What the person typed behind the command. One that isn't text makes the host run the plain
    /// program without asking.
    pub args: Vec<String>,
    /// Those of them that name a folder, with its full path. All paths here have their links
    /// followed.
    #[serde(default)]
    pub folders: BTreeMap<String, String>,
    pub folder: String,
    /// The session, if this terminal is one.
    pub session: Option<String>,
    /// Input and output are terminals.
    pub terminal: bool,
    /// The variables that the manifest names.
    pub env: BTreeMap<String, String>,
    /// The real program as PATH has it, and where the link leads: for words to the person. Only the
    /// host starts it.
    pub program: String,
    pub real: String,
    /// The path of the socket on which [`Act::Listen`] takes the screen.
    pub screen: String,
    /// The address on which [`Act::Proxy`] listens, "http://127.0.0.1:4711", for as long as this
    /// stand-in lives. Only if the manifest asks for it.
    #[serde(default)]
    pub proxy: Option<String>,
    pub group: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    /// Become the plain program. Only until the first [`Act::Later`]. The host ends what was started
    /// and puts the terminal right first.
    Plain,
    /// "I am working on it": ends the 10 seconds. Something else has to be asked for before or within
    /// 30 more. And while no screen runs, the next [`Act::Serve`], [`Act::Draw`] or the end has to
    /// follow within 3 minutes. Else this module has failed.
    Go,
    /// One line for the person, while no screen runs. One from before the first screen, "Starting
    /// Codex ...", goes away again when something else comes.
    Say { text: String },
    /// Starts its program in the background, with pipes, without a terminal, tied to our life. One at
    /// a time: the last one is ended first. One that breaks takes its group with it. One that ends
    /// because we closed its input may leave something running: a web server that the agent started.
    Serve { args: Vec<String>, set: BTreeMap<String, String>, unset: Vec<String>, frames: Frames },
    /// Closes its input, and 2 seconds later ends it with its group. `leave`: only the first of the
    /// two, because it may still hold its database.
    EndServer { leave: bool },
    /// Starts its program on the terminal. One at a time: the last one is ended first, and that one
    /// gives no [`Happened::Ended`].
    Draw { args: Vec<String>, set: BTreeMap<String, String>, unset: Vec<String> },
    /// Ends the screen, politely first where the system can.
    EndScreen,
    /// Takes connections of its screen on the socket `screen`, from this user only. One at a time: a
    /// new one ends the last one, which then gives no [`Happened::Disconnected`]. One that doesn't
    /// read is closed.
    Listen { frames: Frames },
    /// Passes HTTP between the screen and the server on this computer. The module sees each head, with
    /// the headers that `show` names, and says yes; the bodies never come in here.
    ///
    /// `change`: words of a head, its address too, and what the server gets in their place: our
    /// password, and the server's. A request that comes without ours stays without, so the server
    /// turns it away. Never add one: any user of this computer can find the port. A request is known by
    /// our words, so there has to be one, and each has 16 bytes at least.
    ///
    /// Again after another server came: the target is tied to the process of the server, and when that
    /// ends every connection ends in the same step, because its port may be anybody's then.
    Proxy { target: String, change: Vec<(String, String)>, show: Vec<String> },
    /// Answers [`Happened::Head`], within `proxy_waits` of the manifest.
    Let { head: u64, pass: bool },
    /// Sends the tail to a side. `conn`: only to this connection of [`Happened::Connected`] or
    /// [`Happened::Joined`], or to the server that this request started. One that is gone fails with [`crate::Error::Gone`], so that a late reply
    /// never reaches the next one, whose ids begin again. The module may not have seen yet that
    /// another one came, so give it for every reply. For the server it is the request that started it,
    /// as in [`Happened::Message`].
    Send {
        to: Side,
        #[serde(default)]
        conn: Option<u64>,
    },
    /// Passes a message on as it came, all of it, also where the module has seen only a short form.
    /// `id`: another id for it, as JSON. `around`: words before and behind it, for a line to
    /// [`Side::Main`]. The host keeps the last 1,024 messages and at most 64 MiB of them, but always
    /// the newest; one that is gone fails with [`crate::Error::NotFound`]. `conn`: as with
    /// [`Act::Send`].
    Pass {
        message: u64,
        to: Side,
        #[serde(default)]
        conn: Option<u64>,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        around: Option<(String, String)>,
    },
    /// How to go on by hand, should this module fail later: "To go on with this conversation later,
    /// run: codex resume 0b1c". The host says it then.
    ///
    /// From the first one on, the plain program can't have the person's words any more, because they
    /// may have been said. So send it before you pass on anything that can carry them, with `None`
    /// while there is nothing to go on with.
    ///
    /// `args`: with these words the plain program goes on with that conversation by itself, or with
    /// none while there is none. Should this module fail, the host becomes it at once, in the same
    /// terminal, so that a fault here never takes the person's work away. They say nothing that was
    /// said before, and allow it no more than it was allowed.
    Later {
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args: Option<Vec<String>>,
    },
    /// The tail, one line of JSON, to the instance that follows this program in the main process. On
    /// the socket `run/<plugin>/<group>` there is nothing around it. What was told before the end
    /// still arrives, for at most 2 seconds.
    Tell,
    /// The end: the exit code, and a line for the person.
    Leave { code: i32, text: Option<String> },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Server,
    Screen,
    /// The instance in the main process, as with [`Act::Tell`].
    Main,
}

/// How the bytes between them are cut into messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frames {
    /// One JSON-RPC message in one line. The host reads its id and method, see [`Happened::Message`].
    Lines,
    /// One in each message of a WebSocket.
    WebSocket,
    /// Lines that are only for the module. There is nothing to pass on.
    Text,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "happened", rename_all = "snake_case")]
pub enum Happened {
    /// A message of a side: the tail. One over 256 KiB comes shortened (`short`) and is still JSON:
    /// long strings are cut at 1 KiB, and of a long list only the last 8 entries are there. If that
    /// is still over 2 MiB, further fields are missing, inner ones first. A line of [`Frames::Text`]
    /// is cut at 256 KiB. `id` is the JSON of its id: `7`, `"kr-1"`.
    ///
    /// `of`: the connection that it came on, or for the server the request that started it, so that
    /// nobody takes what the last one still said for a word of the new one.
    Message {
        from: Side,
        of: u64,
        message: u64,
        id: Option<String>,
        method: Option<String>,
        size: u64,
        #[serde(default)]
        short: bool,
    },
    /// The screen has connected, with this process. No other connection has the number `conn`.
    Connected {
        conn: u64,
        pid: u32,
    },
    Disconnected,
    /// A request that came with one of our words from `change`, so it is our screen's. The path has its
    /// query. One that waits for [`Act::Let`] holds up only its own connection.
    Head {
        head: u64,
        method: String,
        path: String,
        #[serde(default)]
        headers: Vec<(String, String)>,
    },
    /// The server or the screen has ended by itself: the one that the request `of` started, because
    /// another one can have taken its place by now. 128 and the signal's number if one ended it, 130
    /// for Ctrl+C.
    Ended {
        side: Side,
        of: u64,
        code: i32,
    },
    /// The main process follows us now, or again. Say everything it has to know. It can come before
    /// [`Act::Go`]: while a server starts, phones have a line about that and a Stop.
    Joined {
        conn: u64,
    },
    /// The tail is a line of it.
    Told,
    Left,
    /// We are asked to go, with this code. `gone`: there is no terminal any more. The host waits
    /// 3 seconds for [`Act::Leave`]. Ctrl+C only comes here while no screen runs: else it is the
    /// screen's.
    Signal {
        code: i32,
        gone: bool,
    },
    #[serde(other)]
    Unknown,
}

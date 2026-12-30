// SPDX-License-Identifier: Apache-2.0

//! A plugin in the person's terminal, in the place of its program. Codex and OpenCode have a server
//! and a screen: the stand-in starts both and passes what they say to each other, so that a phone
//! can take part.
//!
//! The host does everything that can go wrong with a terminal: it finds the program, starts and
//! ends processes, keeps the terminal's modes, watches over us with a second process, passes
//! signals on and gives the exit code. If the module is missing, fails, or hasn't said [`Act::Go`]
//! within 10 seconds, the host becomes the plain program with the arguments as the person gave
//! them, once. After that point a failure ends the screen, puts the terminal back and says how to
//! go on.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StandIn {
    /// What the person typed behind the command. One that isn't text makes the host run the plain
    /// program without asking.
    pub args: Vec<String>,
    pub folder: String,
    /// The session, if this terminal is one.
    pub session: Option<String>,
    /// Input and output are terminals.
    pub terminal: bool,
    /// The variables that the manifest names.
    pub env: BTreeMap<String, String>,
    /// The real program, and what to put before its arguments (npm's script on Windows).
    pub program: String,
    /// Its socket for [`Happened::Joined`], and one for its own screen.
    pub sockets: BTreeMap<String, String>,
    pub group: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    /// Become the plain program. Only before [`Act::Go`].
    Plain,
    /// From now on this module answers for the program.
    Go,
    /// One line for the person. Before the screen runs, or after it.
    Say { text: String },
    /// Starts its program in the background, with pipes, in a group of its own, tied to our life.
    /// The end of our input tells it to go; 2 seconds later all of its group is ended.
    Serve { args: Vec<String>, set: BTreeMap<String, String>, unset: Vec<String>, frames: Frames },
    /// Starts its program on the terminal. One at a time: the last one is ended first.
    Draw { args: Vec<String>, set: BTreeMap<String, String>, unset: Vec<String> },
    /// Ends the screen, politely first.
    EndScreen,
    /// Takes connections of its screen on the socket `screen`, from this user only.
    Listen { frames: Frames },
    /// Passes HTTP between the screen and the server on this computer. The module sees each head
    /// and says yes; the bodies never come in here. The target is tied to the server's process.
    Proxy { target: String, change: Vec<(String, String)> },
    /// Answers [`Happened::Head`].
    Let { head: u64, pass: bool },
    /// Sends the tail to a side.
    Send { to: Side },
    /// Passes a message on as it came, without having read it, with another id if there is one.
    Pass { message: u64, to: Side, id: Option<String> },
    /// The tail, to the instance that follows this program in the main process.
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
}

/// How the bytes between them are cut into messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frames {
    /// One JSON-RPC message in one line. The host reads its id and method, see [`Happened::Message`].
    Lines,
    /// One in each message of a WebSocket.
    WebSocket,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "happened", rename_all = "snake_case")]
pub enum Happened {
    /// A message of a side. All of it is the tail if it is at most 256 KiB, else only what the host
    /// read of it is here, and [`Act::Pass`] sends it on.
    Message { from: Side, message: u64, id: Option<String>, method: Option<String>, size: u64 },
    /// The screen has connected, with this process.
    Connected { pid: u32 },
    Disconnected,
    Head { head: u64, method: String, path: String },
    /// The server or the screen has ended. 130 for Ctrl+C.
    Ended { side: Side, code: i32 },
    /// The main process follows us now, or again. Say everything it has to know.
    Joined,
    /// The tail is a line of it.
    Told,
    Left,
    /// We are asked to go, with this code. `gone`: there is no terminal any more. The host waits
    /// 3 seconds for [`Act::Leave`].
    Signal { code: i32, gone: bool },
    #[serde(other)]
    Unknown,
}

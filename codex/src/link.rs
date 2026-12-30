// SPDX-License-Identifier: Apache-2.0

//! What `kr codex` and the main process say to each other, one JSON object per line.
//!
//! A `kr codex` keeps running while `kr` is updated under it, so these only ever get additions.
//! It passes the server's messages on as they are, and the main process does all the reading.

use kr_plugin::api::{Error, On};
use kr_plugin::process;
use kr_plugin::sync::{mpsc, oneshot};
use kr_plugin::time::{Duration, sleep};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// From `kr codex`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Up {
    /// First on every connection.
    Hello {
        /// New for each `kr codex`, so that the ids of its asks are new too.
        instance: String,
        /// The conversation on the screen, once there is one.
        #[serde(default)]
        thread: Option<Thread>,
        /// The server's requests that still wait for an answer.
        #[serde(default)]
        pending: Vec<Value>,
        /// It takes `Down::Quit`. One that started before `kr` was updated may not.
        #[serde(default)]
        quits: bool,
    },
    /// Another conversation is on the screen.
    Thread { thread: Option<Thread> },
    /// What the server said: a notification, or a request.
    Server { message: Value },
    /// A request of the server's has its answer. `here` when it came from the screen at the desk.
    Answered {
        id: Value,
        here: bool,
        #[serde(default)]
        result: Value,
    },
    /// The server's reply to a `Call`.
    Reply { message: Value },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    /// The turn that runs now.
    #[serde(default)]
    pub turn: Option<String>,
    /// What the server said about model and permissions when the screen opened it, and what has
    /// changed since.
    #[serde(default)]
    pub settings: Value,
}

/// From the main process.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Down {
    /// A request to the server. Its reply comes as `Up::Reply` with the same id.
    Call { message: Value },
    /// The answer to a request of the server's.
    Answer { id: Value, result: Value },
    /// Start the screen again, on a new conversation or on this one.
    Restart {
        #[serde(default)]
        resume: Option<String>,
    },
    /// End the screen, and with it Codex, as `/quit` does at the desk.
    Quit,
    #[serde(other)]
    Unknown,
}

/// What the follower hears of the one in the terminal.
pub enum Heard {
    /// A line of this can be read as [`Up`]. Joined anew, the first is its `Hello`.
    Said(Vec<u8>),
    /// It is gone, and may come back.
    Lost,
    /// Plain Codex runs in its place.
    Plain,
}

/// Something for the one in the terminal.
pub struct Told {
    /// What the person did that it is for.
    pub on: On,
    pub down: Down,
    /// Whether it went there, or why it didn't.
    pub sent: oneshot::Sender<Result<(), Error>>,
}

/// Stays joined with the one in the terminal for as long as there is one.
pub async fn keep(heard: mpsc::UnboundedSender<Heard>, mut told: mpsc::UnboundedReceiver<Told>) {
    loop {
        let mut line = match process::join().await {
            Ok(line) => line,
            Err(failed) if failed.error == Error::Gone => {
                let _ = heard.send(Heard::Plain);
                return;
            }
            Err(_) => {
                sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        // Meant for the connection before: whoever wanted it has heard that it didn't get there.
        while let Ok(Told { sent, .. }) = told.try_recv() {
            let _ = sent.send(Err(Error::Gone));
        }
        loop {
            kr_plugin::select! {
                said = line.line() => {
                    let Ok(Some(said)) = said else { break };
                    let _ = heard.send(Heard::Said(said));
                }
                Some(Told { on, down, sent }) = told.recv() => {
                    let mut down = serde_json::to_vec(&down).unwrap_or_default();
                    down.push(b'\n');
                    let went = line.send_on(on, &down).await.map_err(|failed| failed.error);
                    let _ = sent.send(went);
                }
            }
        }
        let _ = heard.send(Heard::Lost);
    }
}

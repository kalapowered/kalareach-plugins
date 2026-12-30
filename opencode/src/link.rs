// SPDX-License-Identifier: Apache-2.0

//! What our two halves say to each other, one JSON object per line: the one that stands in for
//! OpenCode in the terminal, and the one that follows it in the main process.
//!
//! The first keeps running while `kr` is updated under it, so these only ever get additions. It
//! only says where its server is reached and which conversation is on the screen. The other talks
//! to the server itself, through the proxy.

use kr_plugin::api::{Error, On};
use kr_plugin::process;
use kr_plugin::sync::{mpsc, oneshot};
use kr_plugin::time::{Duration, sleep};
use serde::{Deserialize, Serialize};

/// From the terminal.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Up {
    /// First on every connection.
    Hello {
        /// New for each start of OpenCode, so that the ids of its asks are new too.
        instance: String,
        /// The proxy, which stays where it is when a server is started again.
        url: String,
        password: String,
        /// Where OpenCode was started.
        folder: String,
        /// It takes [`Down::Quit`]. One that started before `kr` was updated may not.
        #[serde(default)]
        quits: bool,
        /// The words that OpenCode was started with pick or begin a conversation, and its screen
        /// hasn't said which. What a phone says waits for that.
        #[serde(default)]
        picks: bool,
    },
    /// Another conversation is on the screen.
    Screen { session: String },
    /// The server is taking its time, so nothing can be done with it yet but to stop.
    Starting,
    /// The server is up.
    Ready,
    /// Our part gave up: plain OpenCode runs here from now on.
    Plain {
        /// What to tell the person, where it is an OpenCode that we can't follow.
        #[serde(default)]
        other: Option<String>,
    },
    /// The person left OpenCode. Without this, it may be the computer that goes down.
    Left,
    #[serde(other)]
    Unknown,
}

/// From the main process.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Down {
    /// Start the screen again on this conversation.
    Show { session: String },
    /// End the screen, and all with it.
    Quit,
    #[serde(other)]
    Unknown,
}

/// What the follower hears of the one in the terminal.
pub enum Heard {
    Said(Up),
    /// It is gone, and may come back.
    Lost,
    /// Plain OpenCode runs in its place.
    Gone,
}

/// Something for the one in the terminal.
pub struct Told {
    /// What the person did that it is for.
    pub on: On,
    pub down: Down,
    /// Whether it went there.
    pub sent: oneshot::Sender<bool>,
}

/// Stays joined with the one in the terminal for as long as there is one.
pub async fn keep(heard: mpsc::UnboundedSender<Heard>, mut told: mpsc::UnboundedReceiver<Told>) {
    loop {
        let mut line = match process::join().await {
            Ok(line) => line,
            Err(failed) if failed.error == Error::Gone => {
                let _ = heard.send(Heard::Gone);
                return;
            }
            Err(_) => {
                sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        loop {
            kr_plugin::select! {
                said = line.line() => {
                    let Ok(Some(said)) = said else { break };
                    if let Ok(up) = serde_json::from_slice(&said) {
                        let _ = heard.send(Heard::Said(up));
                    }
                }
                Some(Told { on, down, sent }) = told.recv() => {
                    let mut down = serde_json::to_vec(&down).unwrap_or_default();
                    down.push(b'\n');
                    let _ = sent.send(line.send_on(on, &down).await.is_ok());
                }
            }
        }
        let _ = heard.send(Heard::Lost);
    }
}

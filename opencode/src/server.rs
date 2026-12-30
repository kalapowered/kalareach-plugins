// SPDX-License-Identifier: Apache-2.0

//! The private `opencode serve` behind one screen.

use crate::api::Api;
use kr_plugin::api::stand_in::{Act, Frames};
use kr_plugin::stand_in::act;
use kr_plugin::sync::mpsc;
use kr_plugin::time::{Duration, Instant, sleep, timeout};
use kr_plugin::{info, random, warning};
use serde_json::Value;
use std::collections::BTreeMap;

/// The first start of a new version can take a while. After this, plain OpenCode runs instead.
const READY: Duration = Duration::from_secs(30);
/// A server that answers nothing at all for this long has stopped for good. A busy one still
/// answers a small question within a second.
const SILENT: Duration = Duration::from_secs(10);
/// However it answers, its first work doesn't take longer than this.
const LONGEST: Duration = Duration::from_secs(90);

pub struct Server {
    /// What its messages carry.
    pub number: u64,
    /// "http://127.0.0.1:4096".
    pub url: String,
    /// This server's own: no other has it, so that one who took its place learns nothing of use.
    pub password: String,
}

/// What a server says of itself, with its number: the last one may still have something to say.
pub type Said = (u64, Says);

pub enum Says {
    Line(Vec<u8>),
    Ended,
}

/// Variables for OpenCode, with this password and no other.
pub fn with(password: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let set = BTreeMap::from([("OPENCODE_PASSWORD".to_owned(), password.to_owned())]);
    (set, vec!["OPENCODE_SERVER_PASSWORD".to_owned()])
}

/// A server of ours that has done its first work. OpenCode's may stop for good while it does it
/// and answer nothing from then on: such a one is ended and another started, twice at most.
pub async fn awake(
    folder: &str,
    mut says: mpsc::UnboundedReceiver<Said>,
) -> Result<Server, &'static str> {
    for _ in 0..3 {
        let password = random::hex(24);
        let (set, unset) = with(&password);
        let args = ["serve", "--stdio", "--port", "0"].map(str::to_owned).to_vec();
        let start = Act::Serve { args, set, unset, frames: Frames::Text };
        let number = act(start, &[]).await.map_err(|_| "its server didn't start")?;
        let Ok(url) = timeout(READY, address(number, &mut says)).await else {
            // Not made to end: it may be in the middle of moving its data.
            let _ = act(Act::EndServer { leave: true }, &[]).await;
            return Err("its server didn't start");
        };
        let url = url.ok_or("its server didn't start")?;
        let api = Api::new(&url, &password, folder).ok_or("its server can't be reached")?;
        if !api.guarded().await {
            return Err("its server doesn't turn away a request without the password");
        }
        let info = api.get("/api/info").await.map_err(|_| "its server can't be reached")?;
        if !info["version"].as_str().is_some_and(|version| version.starts_with("2.")) {
            return Err("this version of OpenCode isn't one that we know");
        }
        let began = Instant::now();
        // One that exits is not waited for: its port may soon be another program's.
        let woke = kr_plugin::select! {
            woke = wakes(&api) => woke,
            () = ended(number, &mut says) => false,
        };
        if woke {
            info!("OpenCode's server was ready after {:.1?}", began.elapsed());
            return Ok(Server { number, url, password });
        }
        warning!("OpenCode's server stopped answering as it started");
    }
    Err("its server stops answering as it starts")
}

/// Where it listens, which it says in a line of JSON. None: it ended before.
async fn address(number: u64, says: &mut mpsc::UnboundedReceiver<Said>) -> Option<String> {
    while let Says::Line(line) = next(number, says).await {
        if let Ok(said) = serde_json::from_slice::<Value>(&line)
            && let Some(url) = said["url"].as_str()
        {
            return Some(url.trim_end_matches('/').to_owned());
        }
    }
    None
}

async fn ended(number: u64, says: &mut mpsc::UnboundedReceiver<Said>) {
    while let Says::Line(_) = next(number, says).await {}
}

async fn next(number: u64, says: &mut mpsc::UnboundedReceiver<Said>) -> Says {
    while let Some((of, says)) = says.recv().await {
        if of == number {
            return says;
        }
    }
    Says::Ended
}

/// Asks for the folder's models, which is what a server does its first work for. A slow one still
/// answers other questions meanwhile, one that has stopped answers none.
async fn wakes(api: &Api) -> bool {
    let began = Instant::now();
    let models = async {
        // Asked again if the connection broke: what counts is whether it still answers at all.
        while !api.answers("/api/model", true, LONGEST.saturating_sub(began.elapsed())).await {
            sleep(Duration::from_secs(1)).await;
        }
    };
    let silent = async {
        let mut heard = Instant::now();
        while heard.elapsed() < SILENT && began.elapsed() < LONGEST {
            sleep(Duration::from_secs(1)).await;
            let left = SILENT.saturating_sub(heard.elapsed());
            if api.answers("/api/info", false, left).await {
                heard = Instant::now();
            }
        }
        // One that still answers other questions after all that time is slow, not stopped.
        heard.elapsed() < SILENT
    };
    kr_plugin::select! {
        () = models => true,
        slow = silent => slow,
    }
}

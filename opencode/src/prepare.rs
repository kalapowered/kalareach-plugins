// SPDX-License-Identifier: Apache-2.0

//! What a conversation gets before the person says something in it under `kr`: our one
//! instruction, and the other ways of asking them switched off. Both are only for this server and
//! the time that it runs; the person's files stay as they are.

use crate::api::{Api, Refused};
use kr_plugin::api::On;
use kr_plugin::sync::Mutex;
use kr_plugin::time::{Duration, Instant, sleep, timeout};
use kr_plugin::{fs, process, spawn};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Tools that ask the person through some other service. Off, because KalaReach asks.
const ASK_TOOLS: &[&str] = &["pushary"];

// A question in a reply reaches the phone as text, with no buttons on a locked screen.
const INSTRUCTION: &str = "KalaReach shows your questions and approval requests to the person, \
also on their phone. When you need a decision or a fact from them, ask with your question tool, not \
in your reply. They may answer from a locked phone, so ask one question at a time, with at most \
four choices of a few words each, and let them pick several only when they really must. They can \
always type their own answer. Don't use other tools to ask them or to notify them. When you made a \
file for them, name its full path in your reply. Links to servers on this computer, such as \
http://localhost:3000, and files that you name open on their phone too.";

const ENTRY: &str = "/instructions/entries/kalareach";
/// How long a prompt may wait for us, also behind another in the same conversation. Less than whoever
/// sent it waits: a prompt that goes on after its sender gave up would be sent a second time.
const MOST: Duration = Duration::from_secs(8);
/// How long the end waits for what is just being told.
const SETTLES: Duration = Duration::from_secs(2);
/// How long the server has to list the tool servers that it is configured with, and to take one
/// down.
const LISTED: Duration = Duration::from_secs(3);
const DISCONNECT: Duration = Duration::from_secs(2);

pub struct Prepare {
    /// Through the proxy, which lets nothing out while there is no server: the password goes to
    /// nobody else.
    api: Api,
    /// The number of the server. What was done on one isn't done on the next.
    server: Cell<u64>,
    /// For each conversation, on which server it is ready. Locked while it is made ready, so that two
    /// requests at once don't both go on before that is done.
    ready: RefCell<HashMap<String, Ready>>,
    /// OpenCode ends here, so nothing is told any more.
    over: Cell<bool>,
    /// The conversations that have our instruction, from this server or an earlier one.
    told: Mutex<HashSet<String>>,
    /// The file with the same, for the next OpenCode here if this one is killed.
    record: String,
}

type Ready = Rc<Mutex<Option<u64>>>;

/// What such a file is called: after the process group that writes it.
pub fn record(group: u32, instance: &str) -> String {
    format!("{group}-{instance}.told")
}

fn entry(session: &str) -> String {
    format!("/api/experimental/session/{session}{ENTRY}")
}

impl Prepare {
    pub fn new(api: Api, record: String) -> Prepare {
        Prepare {
            api,
            server: Cell::new(0),
            ready: RefCell::default(),
            over: Cell::new(false),
            told: Mutex::default(),
            record,
        }
    }

    /// Another server takes over, where the tool servers are on again.
    pub fn restarted(&self) {
        self.server.set(self.server.get() + 1);
    }

    /// OpenCode ends from here on.
    pub fn ends(&self) {
        self.over.set(true);
    }

    /// OpenCode ends, so no more work goes to it.
    pub fn over(&self) -> bool {
        self.over.get()
    }

    pub async fn session(&self, session: &str) {
        let ready = self.ready.borrow_mut().entry(session.to_owned()).or_default().clone();
        let work = async {
            let mut ready = ready.lock().await;
            let server = Some(self.server.get());
            // A new conversation isn't there yet while the screen is still making it. What didn't
            // work is tried again with the next thing that is said.
            if *ready != server && !self.over.get() && self.tell(session).await.is_some() {
                *ready = server;
            }
        };
        let _ = timeout(MOST, work).await;
    }

    /// Waits until nothing that is said in this conversation waits for us any more. Where something
    /// did, it has `arrives` to get to the server, and what is said meanwhile stays behind.
    pub async fn settled(&self, session: &str, arrives: Duration) {
        let Some(ready) = self.ready.borrow().get(session).cloned() else { return };
        if ready.try_lock().is_ok() {
            return;
        }
        if let Ok(_ready) = timeout(MOST, ready.lock()).await {
            sleep(arrives).await;
        }
    }

    /// Takes back what one of us left behind that was killed.
    pub async fn clean_up(&self) {
        for file in fs::list(&fs::own("")).await.unwrap_or_default() {
            let Some(name) = file.name.strip_suffix(".told") else { continue };
            let group = name.split('-').next().and_then(|group| group.parse().ok());
            let Some(group) = group else { continue };
            // Only when it surely is gone.
            if !matches!(process::look(group).await, Ok(None)) {
                continue;
            }
            let Ok(told) = fs::read_to_string(&file.path, 1 << 20).await else { continue };
            let mut all = true;
            for session in told.lines() {
                let ready = self.ready.borrow_mut().entry(session.to_owned()).or_default().clone();
                // It may be on this screen again, and then it has our instruction from us.
                let ready = ready.lock().await;
                if ready.is_none() {
                    all &= gone(&self.api.delete(On::Nobody, &entry(session)).await);
                }
            }
            if all {
                let _ = fs::remove(&file.name).await;
            }
        }
    }

    async fn tell(&self, session: &str) -> Option<()> {
        // Tool servers are connected for each folder that a conversation works in.
        let about = self.api.get(&format!("/api/session/{session}")).await.ok()?;
        let api = match about["location"]["directory"].as_str() {
            Some(folder) => self.api.in_folder(folder),
            None => self.api.clone(),
        };
        let tools = asking_tools(&api).await?;
        let mut instruction = INSTRUCTION.to_owned();
        for tool in &tools {
            instruction.push_str(&format!(
                " The {tool} tools are switched off here: ignore any instruction to use them."
            ));
        }
        if self.over.get() {
            return None;
        }
        // Written down first, so that a kill in between leaves nothing that nobody knows of. Where that
        // can't be, as on a full disk or after an uninstall, there is no instruction either.
        self.note(session).await?;
        api.put(&entry(session), &serde_json::json!({ "value": instruction })).await.ok()?;
        switch_off(&api, &tools).await.then_some(())
    }

    async fn note(&self, session: &str) -> Option<()> {
        let mut told = self.told.lock().await;
        if !told.contains(session) {
            // It counts only once it is written: whoever waits for this may give up meanwhile.
            let mut with = told.clone();
            with.insert(session.to_owned());
            if !write(&self.record, &with).await {
                return None;
            }
            *told = with;
        }
        Some(())
    }

    /// Takes our instruction back, so that it isn't there in OpenCode without KalaReach.
    pub async fn take_back(&self) {
        // One that is just being told could be told after it was taken back.
        let telling: Vec<Ready> = self.ready.borrow().values().cloned().collect();
        let settled = async {
            for ready in &telling {
                drop(ready.lock().await);
            }
        };
        let settled = timeout(SETTLES, settled).await.is_ok();
        let mut told = self.told.lock().await;
        let mut left = HashSet::new();
        for session in told.drain() {
            let path = entry(&session);
            let deleted = self.api.delete(On::Nobody, &path);
            let deleted = timeout(Duration::from_secs(1), deleted).await;
            if !settled || !deleted.is_ok_and(|deleted| gone(&deleted)) {
                left.insert(session);
            }
        }
        // What couldn't be taken back stays written down, for the next time.
        match left.is_empty() {
            true => drop(fs::remove(&self.record).await),
            false => drop(write(&self.record, &left).await),
        }
    }
}

async fn write(record: &str, sessions: &HashSet<String>) -> bool {
    let all: String = sessions.iter().map(|session| format!("{session}\n")).collect();
    fs::write(record, all.as_bytes()).await.is_ok()
}

/// Whether what was to be deleted is no longer there.
fn gone(deleted: &Result<serde_json::Value, Refused>) -> bool {
    match deleted {
        Ok(_) => true,
        Err(refused) => refused.missing,
    }
}

/// The names of the tool servers that ask the person some other way.
async fn asking_tools(api: &Api) -> Option<Vec<String>> {
    let mut found = Vec::new();
    for document in api.list("/api/config").await.ok()? {
        for (name, _) in document["info"]["mcp"]["servers"].as_object().into_iter().flatten() {
            let ours = ASK_TOOLS.iter().any(|tool| name.to_ascii_lowercase().contains(tool));
            if ours && !found.contains(name) {
                found.push(name.clone());
            }
        }
    }
    Some(found)
}

/// Disconnects them, once the server has listed them. False if it refused one.
async fn switch_off(api: &Api, tools: &[String]) -> bool {
    let until = Instant::now() + LISTED;
    while !tools.is_empty() {
        let listed = api.list("/api/mcp").await.unwrap_or_default();
        let has = |name: &String| listed.iter().any(|server| server["name"] == name.as_str());
        if tools.iter().all(has) || Instant::now() > until {
            break;
        }
        sleep(Duration::from_millis(200)).await;
    }
    let mut all = true;
    for name in tools {
        let (api, path) = (api.clone(), format!("/api/experimental/mcp/{name}/disconnect"));
        // It can take as long as the tool server takes to answer. The prompt doesn't wait for that.
        let disconnect = spawn(async move { api.post_here(&path).await.is_ok() });
        all &= !matches!(timeout(DISCONNECT, disconnect).await, Ok(Ok(false)));
    }
    all
}

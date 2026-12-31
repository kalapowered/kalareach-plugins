// SPDX-License-Identifier: Apache-2.0

//! What the parts that follow Codex share: the way to `kr codex`, and what Codex does right now.

use crate::link::{Down, Thread, Told};
use crate::sandbox::Missing;
use kr_plugin::api::talk::Why;
use kr_plugin::api::{Did, Error, On};
use kr_plugin::sync::{mpsc, oneshot};
use kr_plugin::time::{Duration, Instant, now, sleep, timeout};
use kr_plugin::{Cx, no};
use serde_json::{Value, json};
use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, VecDeque};

const ANSWER: Duration = Duration::from_secs(15);
/// How long the screen may take to open another conversation when it was asked to.
const SWITCH: Duration = Duration::from_secs(10);
/// How many long outputs are kept for a phone that asks for the whole of one.
pub const OUTPUTS: usize = 100;

pub struct Shared {
    pub cx: Cx,
    state: RefCell<State>,
    out: mpsc::UnboundedSender<Told>,
}

#[derive(Default)]
pub struct State {
    /// `kr codex` is there.
    pub joined: bool,
    /// The conversation on the screen.
    pub thread: Option<Thread>,
    /// Nothing was said in it yet, as far as we know for sure.
    pub empty: bool,
    /// The `kr codex` takes `Down::Quit`.
    pub quits: bool,
    /// Something on Codex's screen waits for a key, and a phone has its card.
    pub asking: bool,
    /// The screen was asked to leave a conversation for another one, and hasn't yet.
    pub switching: Option<Switching>,
    /// How many times a screen has opened a conversation.
    pub opened: u64,
    /// The person's skills, for their buttons.
    pub skills: Vec<Value>,
    /// Requests of ours that the server hasn't replied to.
    waiting: HashMap<String, oneshot::Sender<Value>>,
    next: u64,
    /// Whole outputs, oldest first.
    outputs: VecDeque<(String, String)>,
    /// The messages that are on their way to Codex, and whether a stop wants them back.
    pub flying: HashMap<String, bool>,
    /// The turn that "Interrupt and send" stops: what waits stays for after the new one.
    pub replacing: Option<String>,
    /// The turn that our last message began. A stop may come before Codex has said so.
    pub begun: Option<String>,
    /// Set while Codex's sandbox isn't set up, on Windows.
    pub sandbox: Option<Missing>,
    /// Codex was asked to set it up, and hasn't said how that went.
    pub setting_up: bool,
}

pub struct Switching {
    pub since: Instant,
    /// The conversation that it leaves.
    pub left: String,
    /// [`State::opened`] then.
    pub opened: u64,
}

impl State {
    /// Whether nothing should go to the conversation that is still here. Longer than a switch takes
    /// only if the new screen has opened that one again, and not while it asks something first.
    pub fn switching(&self) -> bool {
        let still = |to: &Switching| to.since.elapsed() < SWITCH || self.opened == to.opened;
        self.switching.as_ref().is_some_and(still)
    }
}

/// Why a request came to nothing.
#[derive(Clone, Debug)]
pub enum Refused {
    /// It surely didn't leave: whoever it was for has stopped Codex meanwhile.
    Stopped,
    /// It surely didn't get there.
    Gone,
    /// Codex said no, with these words.
    No(String),
    /// It left, and no reply came: Codex may still carry it out.
    Unheard,
}

impl Refused {
    pub fn unsure(&self) -> bool {
        matches!(self, Refused::Unheard)
    }

    pub fn words(&self) -> String {
        match self {
            Refused::Stopped => "You stopped Codex before this was done.".to_owned(),
            Refused::Gone => "Codex isn't reachable right now.".to_owned(),
            Refused::No(why) => format!("Codex said no: {why}"),
            Refused::Unheard => "Codex didn't answer. Check before you try again.".to_owned(),
        }
    }

    /// A phone never hears that something didn't happen when it may have.
    pub fn did(&self) -> Did {
        match self {
            Refused::Stopped => no(Why::NotNow, self.words()),
            Refused::Gone => no(Why::Gone, self.words()),
            Refused::No(_) => no(Why::Other, self.words()),
            Refused::Unheard => Did::Unsure { text: self.words() },
        }
    }
}

impl Shared {
    pub fn new(cx: Cx, out: mpsc::UnboundedSender<Told>) -> Shared {
        Shared { cx, state: RefCell::new(State::default()), out }
    }

    /// Never kept over an `await`, or while something else is called that asks for it.
    pub fn state(&self) -> RefMut<'_, State> {
        self.state.borrow_mut()
    }

    /// Tells `kr codex` something. `on`: what a person did that it is for.
    pub async fn tell(&self, on: On, down: Down) -> Result<(), Refused> {
        if !self.state().joined {
            return Err(Refused::Gone);
        }
        let (sent, went) = oneshot::channel();
        self.out.send(Told { on, down, sent }).map_err(|_| Refused::Gone)?;
        match went.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(Error::NotSent)) => Err(Refused::Stopped),
            Ok(Err(Error::Gone | Error::NotAllowed | Error::NotFound)) => Err(Refused::Gone),
            // It may have gone through before that failed.
            _ => Err(Refused::Unheard),
        }
    }

    /// A request to the app server that nobody has to do anything for.
    pub async fn read(&self, method: &str, params: Value) -> Result<Value, Refused> {
        self.call(On::Nobody, method, params).await
    }

    /// A request to the app server, through `kr codex`.
    pub async fn call(&self, on: On, method: &str, params: Value) -> Result<Value, Refused> {
        let (send, receive) = oneshot::channel();
        let id = {
            let mut state = self.state();
            state.next += 1;
            let id = format!("main-{}", state.next);
            state.waiting.insert(id.clone(), send);
            id
        };
        let message = json!({ "id": id, "method": method, "params": params });
        if let Err(refused) = self.tell(on, Down::Call { message }).await {
            self.state().waiting.remove(&id);
            return Err(refused);
        }
        let reply = timeout(ANSWER, receive).await.ok().and_then(Result::ok);
        self.state().waiting.remove(&id);
        let mut reply = reply.ok_or(Refused::Unheard)?;
        match reply["error"]["message"].as_str() {
            Some(error) => Err(Refused::No(error.to_owned())),
            None => Ok(reply["result"].take()),
        }
    }

    /// Waits while the screen is on its way to another conversation. False when it didn't get
    /// there, and then what was meant for that one mustn't go to the one before.
    pub async fn settled(&self) -> bool {
        let until = Instant::now() + SWITCH;
        while self.state().switching() {
            if Instant::now() >= until {
                return false;
            }
            sleep(Duration::from_millis(100)).await;
        }
        self.state().switching.take().is_none()
    }

    /// Waits until a screen has opened a conversation again, after `before` of them.
    pub async fn reopened(&self, before: u64) -> bool {
        let opened = async {
            while self.state().opened == before {
                sleep(Duration::from_millis(100)).await;
            }
        };
        timeout(SWITCH, opened).await.is_ok()
    }

    /// An id for a message of ours that was never used before. It starts with "kr-", and
    /// [`written_at`] reads the time in it.
    pub fn message_id(&self) -> String {
        let mut state = self.state();
        state.next += 1;
        format!("kr-{:x}-{}", now(), state.next)
    }

    pub fn replied(&self, mut message: Value) {
        let id = message["id"].take();
        let waiting = id.as_str().and_then(|id| self.state().waiting.remove(id));
        if let Some(waiting) = waiting {
            let _ = waiting.send(message);
        }
    }

    /// The connection to `kr codex` is gone: nobody will reply now.
    pub fn disconnected(&self) {
        let mut state = self.state();
        state.joined = false;
        state.waiting.clear();
        state.setting_up = false;
    }

    pub fn keep_output(&self, item: &str, output: String) {
        let mut state = self.state();
        state.outputs.retain(|(old, _)| old != item);
        state.outputs.push_back((item.to_owned(), output));
        if state.outputs.len() > OUTPUTS {
            state.outputs.pop_front();
        }
    }

    pub fn output(&self, item: &str) -> Option<String> {
        self.state().outputs.iter().find(|(old, _)| old == item).map(|(_, output)| output.clone())
    }

    /// The id of the conversation on the screen.
    pub fn shown(&self) -> Option<String> {
        self.state().thread.as_ref().map(|thread| thread.id.clone())
    }
}

/// When a message of ours was written, in milliseconds since 1970.
pub fn written_at(id: &str) -> Option<u64> {
    let (time, _) = id.strip_prefix("kr-")?.split_once('-')?;
    u64::from_str_radix(time, 16).ok()
}

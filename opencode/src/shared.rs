// SPDX-License-Identifier: Apache-2.0

//! What the parts that follow OpenCode share: the way to it, and what it does right now.

use crate::api::Api;
use crate::link::{Down, Told};
use kr_plugin::Cx;
use kr_plugin::api::{Message, On};
use kr_plugin::sync::{Notify, mpsc, oneshot};
use kr_plugin::time::{Duration, Instant, now, sleep};
use serde_json::{Value, json};
use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, HashSet};

/// How long a turn that was stopped may take to be over.
const STOPS: Duration = Duration::from_secs(5);
/// How a stop is written down for the next instance.
const FORMAT: u32 = 1;

pub struct Shared {
    pub cx: Cx,
    state: RefCell<State>,
    /// To the one in the terminal.
    out: mpsc::UnboundedSender<Told>,
    /// Tells the follower that we put another conversation on the screen.
    show: mpsc::UnboundedSender<String>,
    /// Tells it that a phone picked something for a conversation that hasn't begun.
    pub picked: Notify,
}

/// A stop that a phone asked for, until what waited then is held.
#[derive(Clone)]
pub struct Stop {
    pub number: u64,
    pub session: String,
    pub waits: Vec<String>,
}

#[derive(Default)]
pub struct State {
    pub stop: Option<Stop>,
    /// How many there were, so that each has a number of its own.
    stops: u64,
    /// When OpenCode came in front, in milliseconds since 1970.
    pub came: u64,
    /// The one in the terminal is there.
    pub joined: bool,
    /// It takes `Down::Quit`.
    pub quits: bool,
    /// The words that OpenCode was started with pick or begin a conversation.
    pub picks: bool,
    /// The server, once that one has said where it is.
    pub api: Option<Api>,
    /// It is not up yet: all there is to do is to stop.
    pub starting: bool,
    /// The conversation on the screen, once there is one.
    pub session: Option<String>,
    /// Nothing was said in it yet, as far as we know for sure.
    pub empty: bool,
    /// The one that is about to take its place because a phone picked it. What a person says goes
    /// there already.
    pub next: Option<String>,
    /// How often somebody at the computer brought another one to the screen.
    pub moved: u64,
    /// All that were on the screen, for what a phone still has of them.
    pub shown: Vec<String>,
    pub agent: String,
    /// Provider and model.
    pub model: Option<(String, String)>,
    /// The conversations that are working right now.
    pub busy: HashSet<String>,
    /// The messages that are on their way to OpenCode, and whether a stop wants them back.
    pub flying: HashMap<String, bool>,
    /// What a stop takes out of OpenCode's queue, by its id: the message, until it is held.
    pub taking: HashMap<String, Option<Message>>,
    /// The conversations that "Interrupt and send" stops: what waits there stays for after the
    /// new message.
    pub replacing: HashSet<String>,
    /// The commands that the server listed.
    pub commands: Vec<Value>,
    /// What commands that still run have printed, by the id of their row.
    pub outputs: HashMap<String, String>,
}

impl State {
    /// Where what a person says goes.
    pub fn current(&self) -> Option<String> {
        self.next.clone().or_else(|| self.session.clone())
    }

    /// The conversation on the screen works. Another one can too, in another tab.
    pub fn working(&self) -> bool {
        self.session.as_ref().is_some_and(|shown| self.busy.contains(shown))
    }
}

impl Shared {
    pub fn new(
        cx: Cx,
        out: mpsc::UnboundedSender<Told>,
        show: mpsc::UnboundedSender<String>,
    ) -> Shared {
        let state = RefCell::new(State { came: now(), ..State::default() });
        Shared { cx, state, out, show, picked: Notify::new() }
    }

    /// Never kept over an `await`, or while something else is called that asks for it.
    pub fn state(&self) -> RefMut<'_, State> {
        self.state.borrow_mut()
    }

    pub fn api(&self) -> Option<Api> {
        self.state().api.clone()
    }

    pub fn session(&self) -> Option<String> {
        self.state().session.clone()
    }

    /// Asks the one in the terminal for something. False if it doesn't have that now.
    pub async fn ask(&self, on: On, down: Down) -> bool {
        if !self.state().joined {
            return false;
        }
        let (sent, went) = oneshot::channel();
        self.out.send(Told { on, down, sent }).is_ok() && went.await.unwrap_or_default()
    }

    /// Follows a conversation from now on. What is said next goes there, also before we know more
    /// of it.
    pub fn follow(&self, session: &str) {
        self.state().next = Some(session.to_owned());
        let _ = self.show.send(session.to_owned());
    }

    /// OpenCode answers a stop at once and says a moment later that the turn is over. Waits for
    /// that, though not for ever.
    pub async fn stopped(&self, session: &str) {
        let until = Instant::now() + STOPS;
        while self.state().busy.contains(session) && Instant::now() < until {
            sleep(Duration::from_millis(20)).await;
        }
    }

    /// A stop is about to go out. What waits in the conversation is held once OpenCode says that the
    /// turn is over. If `kr` is updated just then, nobody hears that, so it is written down.
    pub async fn stops(&self, session: &str) {
        let waits = self.cx.queued(session);
        let replaced = self.state().replacing.contains(session);
        if waits.is_empty() || replaced {
            return;
        }
        let saved = json!([session, waits]).to_string();
        {
            let mut state = self.state();
            state.stops += 1;
            let number = state.stops;
            state.stop = Some(Stop { number, session: session.to_owned(), waits });
        }
        self.cx.saved(FORMAT, saved.as_bytes()).await;
    }

    /// Nothing is left to do for the stop of this number, unless there was another since.
    pub fn stop_is_done(&self, number: Option<u64>) {
        let mut state = self.state();
        if number.is_some() && state.stop.as_ref().map(|stop| stop.number) == number {
            state.stop = None;
            drop(state);
            self.cx.save(FORMAT, b"");
        }
    }

    /// Takes up the stop that the last instance wrote down.
    pub fn stop_from_before(&self, format: Option<u32>, saved: &[u8]) {
        if format == Some(FORMAT)
            && let Ok((session, waits)) = serde_json::from_slice(saved)
        {
            self.state().stop = Some(Stop { number: 0, session, waits });
        }
    }

    /// The number of the stop that a phone asked for in this conversation and that isn't done.
    pub fn stop_of(&self, session: &str) -> Option<u64> {
        let state = self.state();
        state.stop.as_ref().filter(|stop| stop.session == session).map(|stop| stop.number)
    }

    /// "Interrupt and send" is about to stop this conversation.
    pub fn replaces(&self, session: &str) {
        let mut state = self.state();
        if state.busy.contains(session) {
            state.replacing.insert(session.to_owned());
        }
    }
}

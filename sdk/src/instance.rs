// SPDX-License-Identifier: Apache-2.0

//! What this instance knows of its session without asking: what it was started with, what it put
//! itself, and what `kr` told it since. `kr` tells of every change, so these copies are as new as
//! the last message.

use crate::api::stand_in::Happened;
use crate::api::talk::Answer;
use crate::api::{
    self, Desk, Did, Event as Told, Host, Phones, Process, Program, Role, Start, Taken, Waits,
    Want, Wish,
};
use crate::hook::{Hook, HookReply};
use crate::host::{self, Asked};
use crate::screen::View;
use crate::time::{Duration, Instant, now};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// What happens to a plugin, in order. What it looks at by itself has changed already when it hears
/// of it here.
#[derive(Debug)]
pub enum Event {
    /// Its program has the terminal now.
    Front,
    /// Another one has it, or this one is suspended.
    Behind,
    /// The program has ended, or the session is over. There are five more seconds for what is left:
    /// the last lines of a file, the messages in them.
    Ended,
    /// The screen changed. Several changes are one of these, if nobody looked in between.
    Screen,
    /// Somebody typed at the computer, or a window came or went.
    Desk,
    /// A phone came to look, or left.
    Phones,
    /// The messages that wait are others now, and not by what this plugin did.
    Waits,
    /// A person wants something. `id` is for [`crate::api::On::Person`].
    Person {
        id: u64,
        /// So long the phone waits. After it nothing is typed or sent for this any more.
        by: Instant,
        wish: Wish,
        done: Done,
    },
    Hook(Hook),
    /// Only for a stand-in, with the bytes that came with it.
    StandIn(Happened, Vec<u8>),
}

/// Where a plugin hears what happens.
pub struct Events {
    heard: mpsc::UnboundedReceiver<Event>,
    /// It has heard that nothing more comes.
    over: bool,
}

impl Events {
    /// None once `kr` has nothing more to say, and only that one time: whoever asks again waits. So
    /// a loop that doesn't look for the end can't go round without a rest.
    pub async fn next(&mut self) -> Option<Event> {
        if self.over {
            return std::future::pending().await;
        }
        let Some(event) = self.heard.recv().await else {
            self.over = true;
            return None;
        };
        match event {
            Event::Screen => HERE.with(|here| here.drawn.set(false)),
            // What comes after this can only be answers.
            Event::Ended => self.heard.close(),
            _ => {}
        }
        Some(event)
    }
}

/// How a message that a person sent changed here, until `kr` has said that it knows.
enum Change {
    Is(Waits),
    Gone(String),
}

impl Change {
    fn make(&self, waits: &mut Vec<Waits>) {
        let id = match self {
            Change::Is(new) => &new.item,
            Change::Gone(id) => id,
        };
        let old = waits.iter().position(|old| old.item == *id);
        match (self, old) {
            (Change::Is(new), Some(at)) => waits[at] = new.clone(),
            (Change::Is(new), None) => waits.push(new.clone()),
            (Change::Gone(_), Some(at)) => drop(waits.remove(at)),
            (Change::Gone(_), None) => {}
        }
    }
}

thread_local! {
    pub(crate) static HERE: Here = Here::default();
}

/// A question that is on the phones.
pub(crate) struct OpenAsk {
    pub answers: oneshot::Sender<Answer>,
    /// The request that asked it last. An answer to what was there before counts for nothing.
    pub of: u64,
}

/// How a hook ended: whether it printed the answer. None where nobody can say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Over {
    #[default]
    NotYet,
    Now(Option<bool>),
}

#[derive(Default)]
pub(crate) struct Here {
    host: RefCell<Option<Rc<Host>>>,
    program: RefCell<Option<Rc<Program>>>,
    can: RefCell<Vec<String>>,
    /// The ids of the items in the conversation.
    pub known: RefCell<HashSet<String>>,
    waits: RefCell<Vec<Waits>>,
    changes: RefCell<Vec<(u64, Change)>>,
    pub front: watch::Sender<Option<u64>>,
    pub screen: watch::Sender<Arc<View>>,
    pub desk: watch::Sender<Desk>,
    pub phones: watch::Sender<Phones>,
    /// The keyboard has one writer, also among our own tasks.
    pub keyboard: Arc<tokio::sync::Mutex<()>>,
    pub asks: RefCell<HashMap<String, OpenAsk>>,
    pub hooks: RefCell<HashMap<String, watch::Sender<Over>>>,
    events: RefCell<Option<mpsc::UnboundedSender<Event>>>,
    /// The last Stop that the plugin said it is on.
    pub on_it: Cell<u64>,
    /// The wish that the next instance answers.
    pub handed_on: Cell<Option<u64>>,
    /// The plugin hasn't heard of the last change of the screen yet.
    drawn: Cell<bool>,
}

impl Here {
    /// The messages that wait, with what we changed ourselves.
    pub fn waits<T>(&self, look: impl FnOnce(&[Waits]) -> T) -> T {
        look(&self.waits.borrow())
    }

    /// Changes one of them, here and there.
    pub fn change(&self, new: Waits, want: Want) -> Asked {
        self.make(Change::Is(new), want, &[])
    }

    /// The same for one whose words are typed: `kr` keeps by itself that it is on its way.
    pub fn typed(&self, new: Waits, want: Want, words: &[u8]) -> Asked {
        self.make(Change::Is(new), want, words)
    }

    pub fn gone(&self, id: &str, want: Want) -> Asked {
        self.make(Change::Gone(id.to_owned()), want, &[])
    }

    fn make(&self, change: Change, want: Want, tail: &[u8]) -> Asked {
        change.make(&mut self.waits.borrow_mut());
        let asked = host::ask(want, tail);
        self.changes.borrow_mut().push((asked.id(), change));
        asked
    }

    /// `kr` didn't send this one off after all, unless something else has become of it since.
    pub fn back(&self, old: Waits) {
        let mut waits = self.waits.borrow_mut();
        let one = waits.iter_mut().find(|one| one.item == old.item);
        if let Some(one) = one.filter(|one| one.stands == api::Stands::Sent) {
            *one = old;
        }
    }

    pub fn host(&self) -> Rc<Host> {
        self.host.borrow().clone().expect("a plugin runs after its start")
    }

    /// Whether this `kr` can do that, by its name in [`Start::can`].
    pub fn can(&self, what: &str) -> bool {
        self.can.borrow().iter().any(|can| can == what)
    }

    /// Only in an instance that follows a program.
    pub fn program(&self) -> Rc<Program> {
        self.program.borrow().clone().expect("a stand-in follows no program")
    }

    fn tell(&self, event: Event) {
        if let Some(events) = &*self.events.borrow() {
            // A plugin that looks at no events is fine. What it leaves is answered as it is dropped.
            let _ = events.send(event);
        }
    }
}

/// `kr` has done the request with this number.
pub(crate) fn settled(id: u64) {
    // Not there any more while a thread of a test ends.
    let _ = HERE.try_with(|here| {
        here.changes.borrow_mut().retain(|(of, _)| *of != id);
    });
}

/// No answer comes to what the request with this number asked, and whoever waits for one hears so.
pub(crate) fn no_answer(of: u64) {
    // Not there any more while a thread of a test ends.
    let _ = HERE.try_with(|here| {
        let mut asks = here.asks.borrow_mut();
        let ask = asks.iter().find(|(_, open)| open.of == of).map(|(ask, _)| ask.clone());
        let open = ask.and_then(|ask| asks.remove(&ask));
        drop(asks);
        drop(open);
    });
}

pub(crate) fn begin(start: &Start) -> Events {
    let (events, heard) = mpsc::unbounded_channel();
    HERE.with(|here| {
        here.host.replace(Some(Rc::new(start.host.clone())));
        here.can.replace(start.can.clone());
        here.events.replace(Some(events));
        if let Role::Program(program) = &start.role {
            here.known.replace(program.known.iter().cloned().collect());
            here.waits.replace(program.waits.clone());
            here.front.send_replace(program.front);
            here.program.replace(Some(Rc::new(program.clone())));
        }
    });
    Events { heard, over: false }
}

pub(crate) fn happened(event: Told, tail: &[u8]) {
    HERE.with(|here| match event {
        Told::Front { number } => {
            here.front.send_replace(Some(number));
            here.tell(Event::Front);
        }
        Told::Behind => {
            here.front.send_replace(None);
            here.tell(Event::Behind);
        }
        Told::Ended => here.tell(Event::Ended),
        Told::Screen(screen) => {
            here.screen.send_modify(|view| Arc::make_mut(view).draw(screen));
            if !here.drawn.replace(true) {
                here.tell(Event::Screen);
            }
        }
        Told::Desk(desk) => {
            here.desk.send_replace(desk);
            here.tell(Event::Desk);
        }
        Told::Phones(phones) => {
            here.phones.send_replace(phones);
            here.tell(Event::Phones);
        }
        Told::Waits { waits: items } => {
            {
                let mut waits = here.waits.borrow_mut();
                *waits = items;
                // What we changed since is on its way there.
                here.changes.borrow().iter().for_each(|(_, change)| change.make(&mut waits));
            }
            here.tell(Event::Waits);
        }
        Told::Person { id, by, wish } => {
            if let Wish::SendHeld { item, message } = &wish {
                let (item, message) = (item.clone(), message.clone());
                let waits = Waits { item, stands: api::Stands::Waits, message };
                Change::Is(waits).make(&mut here.waits.borrow_mut());
            }
            let done = Done::to(id, matches!(wish, Wish::Stop));
            let left = by.saturating_sub(now());
            let by = Instant::now() + Duration::from_millis(left);
            here.tell(Event::Person { id, by, wish, done });
        }
        // `kr` tells a new instance of every hook that waits, also of one that was on its way.
        Told::Hook(about) if here.hooks.borrow().contains_key(&about.id) => {}
        Told::Hook(about) => {
            let reply = HookReply::new(&about);
            here.tell(Event::Hook(Hook { about, event: tail.to_vec(), reply }));
        }
        Told::HookOver { hook, printed } => {
            if let Some(over) = here.hooks.borrow_mut().remove(&hook) {
                over.send_replace(Over::Now(printed));
            }
        }
        Told::Answer { ask, of, answer } => {
            let open = {
                let mut asks = here.asks.borrow_mut();
                // The question changed meanwhile, and `kr` tells the phone.
                if asks.get(&ask).is_some_and(|open| open.of != of) {
                    return;
                }
                asks.remove(&ask)
            };
            if open.is_none_or(|open| open.answers.send(answer).is_err()) {
                host::tell(Want::Answered { ask, of, how: closed() }, &[]);
            }
        }
        Told::StandIn(happened) => here.tell(Event::StandIn(happened, tail.to_vec())),
        Told::Reply { .. } | Told::Unknown => {}
    });
}

/// The answer came after the question, and surely didn't get to the program.
pub(crate) fn closed() -> Taken {
    Taken::Refused { text: "That question isn't open any more.".to_owned(), over: true }
}

/// Where the answer to a person goes. A plugin that drops it says that nobody knows.
#[derive(Debug)]
pub struct Done {
    person: u64,
    stops: bool,
    told: bool,
}

impl Done {
    pub(crate) fn to(person: u64, stops: bool) -> Done {
        Done { person, stops, told: false }
    }

    /// The wish is over with this: from here on nothing is typed for it.
    pub fn send(mut self, how: Did) {
        self.told = true;
        host::tell(Want::Did { person: self.person, how }, &[]);
    }
}

impl Drop for Done {
    fn drop(&mut self) {
        if self.told {
            return;
        }
        // Not there any more while a thread of a test ends.
        let _ = HERE.try_with(|here| {
            if here.handed_on.get() == Some(self.person) {
                return;
            }
            // Nobody was at this Stop, so the host does it.
            let plain = self.stops && here.on_it.get() < self.person;
            let how = if plain { Did::Plain } else { nobody_knows() };
            host::tell(Want::Did { person: self.person, how }, &[]);
        });
    }
}

/// What a person hears where the plugin dropped their wish without a word.
fn nobody_knows() -> Did {
    let text = "That may not have worked. Look before you try again.".to_owned();
    Did::Unsure { text }
}

/// For the next plugin on the same thread.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn clear() {
    HERE.with(|here| {
        let old = (here.events.take(), here.asks.take(), here.hooks.take());
        drop(old);
        here.host.take();
        here.program.take();
        here.known.take();
        here.waits.take();
        here.changes.take();
        here.front.send_replace(None);
        here.screen.send_replace(Arc::default());
        here.desk.send_replace(Desk::default());
        here.phones.send_replace(Phones::default());
        here.on_it.set(0);
        here.handed_on.set(None);
        here.drawn.set(false);
    });
}

/// The process that this instance follows.
pub(crate) fn process() -> Process {
    HERE.with(|here| here.program().process.clone())
}

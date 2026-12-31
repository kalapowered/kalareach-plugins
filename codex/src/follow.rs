// SPDX-License-Identifier: Apache-2.0

//! Follows one `kr codex` in the main process: what its server says becomes the conversation, the
//! state, the asks and the buttons of the session.

use crate::act::Acts;
use crate::files::Turn;
use crate::history::History;
use crate::link::{self, Heard, Thread, Up};
use crate::palette::{self, Catalog};
use crate::requests::PLAN;
use crate::sandbox::{self, Missing};
use crate::shared::Shared;
use crate::waiting::{Answered, For};
use crate::{menus, page, plain};
use kr_plugin::api::talk::{AskWhat, SessionState, What};
use kr_plugin::api::{Program, Stands};
use kr_plugin::sync::mpsc;
use kr_plugin::task::{AbortOnDropHandle, JoinSet};
use kr_plugin::time::{Duration, Instant, now, sleep_until, timeout};
use kr_plugin::{Cx, Event, Events, Started, spawn};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// How long the asks have to say how they ended, when Codex has.
const LAST_WORDS: Duration = Duration::from_secs(1);

const NO_MORE: &str = "KalaReach can't show this conversation any more. Codex keeps running: go on \
    in Terminal.";

/// What our own tasks bring back.
pub enum News {
    History(History),
    /// With the card for it, unless the person has turned that away.
    Sandbox {
        thread: String,
        missing: Option<Missing>,
        card: Option<AskWhat>,
    },
    /// Of the folder that it was read for.
    Catalog(String, Catalog),
}

pub struct Follow {
    pub cx: Cx,
    pub shared: Rc<Shared>,
    pub instance: String,
    /// The conversation that is shown.
    pub thread: Option<String>,
    /// Something was said in it. Codex keeps no other.
    pub said: bool,
    /// Another conversation was shown before, so the next one starts with a note.
    switched: bool,
    pub note: bool,
    /// A review runs. Its reviewer works in a turn of its own inside the conversation's.
    pub reviewing: bool,
    pub folder: String,
    pub since: Option<u64>,
    /// When the turn before was over: what was written by then is not this turn's.
    pub over: u64,
    pub ended: SessionState,
    state: Option<SessionState>,
    /// What Codex said last, for the line of a finished turn.
    pub words: String,
    /// What each turn under way has written, run and shown, for the files that it makes. By the
    /// turn, because the end of one may come after the next one has begun.
    pub turns: BTreeMap<String, Turn>,
    /// The plan that the turn made, if it made one.
    pub plan: Option<String>,
    pub limits: Value,
    /// The card about the sandbox on Windows was shown.
    sandbox_asked: bool,
    /// Items that are still going on.
    pub going: HashMap<String, Value>,
    pub dirty: HashSet<String>,
    pub flush: Option<Instant>,
    /// Requests that only the screen at the desk can answer, by their ids, and what each asks.
    pub desk: BTreeMap<String, String>,
    /// What of the screen was looked at last for a card, whether that can be a page, and what to
    /// call it otherwise.
    looked: Option<(u64, bool, Option<String>)>,
    /// A phone has a card of the screen.
    has_card: bool,
    /// The server's messages that wait until the history is in.
    pub loading: Option<Vec<Value>>,
    catalog: Catalog,
    /// The first address of each port on this computer that Codex or its commands named.
    pub links: HashMap<String, String>,
    /// The asks that are open, by what they are for.
    pub asks: HashMap<String, mpsc::UnboundedSender<Answered>>,
    /// Questions asked in passing that the turn before left open.
    pub left_open: Vec<String>,
    pub waiting: JoinSet<String>,
    pub tasks: JoinSet<()>,
    pub news: mpsc::UnboundedSender<News>,
}

/// Runs until Codex has ended.
pub async fn run(started: Started, program: &Program) {
    let Started { cx, mut events, .. } = started;
    let says = match program.process.stand_in {
        true => follow(&cx, &mut events).await,
        false => Some(""),
    };
    if let Some(says) = says {
        plain::run(&cx, &mut events, program, says).await;
    }
}

/// Nothing once Codex has ended. If only its screen can be followed from now on, what a phone shows
/// below that.
async fn follow(cx: &Cx, events: &mut Events) -> Option<&'static str> {
    let (news, mut inbox) = mpsc::unbounded_channel();
    let (told, tells) = mpsc::unbounded_channel();
    let (hears, mut heard) = mpsc::unbounded_channel();
    let shared = Rc::new(Shared::new(cx.clone(), told));
    let acts = Acts::new(shared.clone());
    let _joined = AbortOnDropHandle::new(spawn(link::keep(hears, tells)));
    let mut follow = Follow::new(shared, news);
    cx.takes_files(true);
    let plain = loop {
        kr_plugin::select! {
            event = events.next() => match event {
                Some(Event::Person { id, by, wish, done }) => acts.take(id, by, wish, done),
                // `kr` forgets how to open it again when another program takes its place.
                Some(Event::Front) if follow.said => follow.goes_on(),
                Some(Event::Ended) | None => break None,
                Some(_) => {}
            },
            Some(heard) = heard.recv() => match heard {
                Heard::Said(line) => follow.up(&line),
                Heard::Lost => follow.lost(),
                // Plain Codex runs. `kr codex` can stay as the program in front, as on Windows.
                Heard::Plain => {
                    if follow.thread.is_none() {
                        break Some("");
                    }
                    follow.sees_no_more();
                    break Some(NO_MORE);
                }
            },
            Some(news) = inbox.recv() => follow.news(news),
            () = at(follow.flush) => follow.flush(),
            Some(Ok(key)) = follow.waiting.join_next() => {
                if follow.asks.get(&key).is_some_and(mpsc::UnboundedSender::is_closed) {
                    follow.asks.remove(&key);
                }
            }
            Some(_) = follow.tasks.join_next() => continue,
        }
        if follow.look_at_the_screen() {
            break Some("");
        }
    };
    follow.lost();
    cx.card(None);
    follow.asks.clear();
    let _ =
        timeout(LAST_WORDS, async { while follow.waiting.join_next().await.is_some() {} }).await;
    plain
}

async fn at(when: Option<Instant>) {
    match when {
        Some(when) => sleep_until(when).await,
        None => std::future::pending().await,
    }
}

impl Follow {
    fn new(shared: Rc<Shared>, news: mpsc::UnboundedSender<News>) -> Follow {
        Follow {
            cx: shared.cx.clone(),
            shared,
            instance: String::new(),
            thread: None,
            said: false,
            switched: false,
            note: false,
            reviewing: false,
            folder: String::new(),
            since: None,
            over: 0,
            ended: SessionState::Idle,
            state: None,
            words: String::new(),
            turns: BTreeMap::new(),
            plan: None,
            limits: Value::Null,
            sandbox_asked: false,
            going: HashMap::new(),
            dirty: HashSet::new(),
            flush: None,
            desk: BTreeMap::new(),
            looked: None,
            has_card: false,
            loading: None,
            catalog: Catalog::default(),
            links: HashMap::new(),
            asks: HashMap::new(),
            left_open: Vec::new(),
            waiting: JoinSet::new(),
            tasks: JoinSet::new(),
            news,
        }
    }

    fn up(&mut self, line: &[u8]) {
        match serde_json::from_slice::<Up>(line) {
            Ok(Up::Hello { instance, thread, pending, quits }) => {
                self.instance = instance;
                {
                    let mut state = self.shared.state();
                    (state.quits, state.joined) = (quits, true);
                }
                // Asks that ended while we were away have no request here any more.
                let ids: HashSet<String> =
                    pending.iter().map(|request| request["id"].to_string()).collect();
                self.asks.retain(|key, _| {
                    ids.contains(key) || key.starts_with("q:") || key == PLAN || key == sandbox::ID
                });
                self.desk.retain(|key, _| ids.contains(key));
                self.open(thread, true);
                for request in pending {
                    self.later(request);
                }
                self.publish();
            }
            Ok(Up::Thread { thread }) => self.open(thread, false),
            Ok(Up::Server { message }) => self.later(message),
            Ok(Up::Answered { id, here, result }) => {
                if let Some(ask) = self.asks.remove(&id.to_string()) {
                    let _ = ask.send(Answered { here, result });
                }
            }
            Ok(Up::Reply { message }) => self.shared.replied(message),
            Ok(Up::Unknown) | Err(_) => {}
        }
    }

    /// The one in the terminal is gone.
    fn lost(&mut self) {
        self.shared.disconnected();
        self.desk.clear();
        self.loading = None;
    }

    /// Our part in the terminal failed in the middle of a conversation, and plain Codex goes on with
    /// it. What ran on that server ended with it, and a phone rings for that as for any turn.
    fn sees_no_more(&mut self) {
        for mut item in std::mem::take(&mut self.going).into_values() {
            item["status"] = "interrupted".into();
            self.show(&item, true);
        }
        // Nobody sends these now. One that was on its way may have arrived. An app from before shows
        // a held message as one that waits.
        if self.cx.shows_held() {
            let waits = self.cx.all_waiting().into_iter().filter(|one| one.stands == Stands::Waits);
            waits.for_each(|one| self.cx.hold(&one.item));
        }
        if self.since.is_none() {
            return self.note(NO_MORE.to_owned(), true);
        }
        let turn = self.shared.state().thread.as_ref().and_then(|thread| thread.turn.clone());
        let error = json!({ "message": NO_MORE });
        self.turn_over(&json!({ "id": turn, "status": "failed", "error": error }));
    }

    fn later(&mut self, message: Value) {
        match &mut self.loading {
            Some(held) => held.push(message),
            None => self.server(message),
        }
    }

    pub fn note(&self, text: String, bad: bool) {
        self.cx.put(self.shared.message_id(), What::Note { text, bad });
    }

    /// Another conversation is on the screen, or the same one after we were away.
    fn open(&mut self, thread: Option<Thread>, again: bool) {
        let Some(thread) = thread else {
            self.let_go_of_the_history();
            self.switched |= self.thread.take().is_some();
            self.said = false;
            self.shared.state().thread = None;
            self.cx.nothing_to_open();
            self.since = None;
            self.ended = SessionState::Idle;
            self.publish();
            return;
        };
        let new = self.thread.as_deref() != Some(&thread.id);
        if new {
            self.said = false;
            self.cx.nothing_to_open();
            self.let_go_of_the_history();
            self.switched |= self.thread.is_some();
            self.note = self.switched;
            self.reviewing = false;
            self.desk.clear();
            self.going.clear();
            self.dirty.clear();
            self.words.clear();
            self.turns.clear();
            self.ended = SessionState::Idle;
            self.plan = None;
            self.shared.state().begun = None;
            // What was asked in passing was asked there, and an answer would be said here.
            self.asks.retain(|key, _| key != PLAN && !key.starts_with("q:"));
            // Asked again for the conversation that comes, if nobody has answered.
            if self.asks.remove(sandbox::ID).is_some() {
                self.sandbox_asked = false;
            }
        }
        let folder = thread.settings["cwd"].as_str().map(str::to_owned);
        let folder = folder.unwrap_or_else(|| self.cx.folder());
        // A project has skills of its own.
        if std::mem::replace(&mut self.folder, folder) != self.folder {
            self.catalog.skills.clear();
            self.shared.state().skills.clear();
        }
        self.since = thread.turn.as_ref().map(|_| self.since.unwrap_or_else(now));
        let id = thread.id.clone();
        self.thread = Some(id.clone());
        {
            let mut state = self.shared.state();
            if state.switching.as_ref().is_some_and(|to| to.left != thread.id) {
                state.switching = None;
            }
            state.empty &= !new;
            state.thread = Some(thread);
            state.opened += 1;
        }
        if new || again {
            self.loading = Some(Vec::new());
            self.load_history(id);
            self.load_catalog();
            self.look_at_sandbox();
        }
        self.publish();
        self.cx.ready(true);
    }

    /// So that a phone can open the conversation again after a restart of the computer.
    pub fn goes_on(&mut self) {
        self.said = true;
        self.shared.state().empty = false;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        if let Some(thread) = self.thread.as_deref().filter(|id| id.bytes().all(plain)) {
            self.cx.goes_on("Codex", &["resume", thread]);
        }
    }

    /// The history that was being read isn't wanted. What the server asked in the meantime is.
    fn let_go_of_the_history(&mut self) {
        for message in self.loading.take().into_iter().flatten() {
            let resolved = message["method"] == "serverRequest/resolved";
            if message.get("id").is_some() || resolved {
                self.server(message);
            }
        }
    }

    fn look_at_sandbox(&mut self) {
        let (shared, news, folder) = (self.shared.clone(), self.news.clone(), self.folder.clone());
        let Some(thread) = self.shared.state().thread.clone() else { return };
        self.tasks.spawn(async move {
            let missing = sandbox::missing(&shared, &thread.settings, &folder).await;
            let card = match missing {
                Some(missing) => sandbox::card(&shared, missing).await,
                None => None,
            };
            let _ = news.send(News::Sandbox { thread: thread.id, missing, card });
        });
    }

    pub fn load_catalog(&mut self) {
        let (shared, news, folder) = (self.shared.clone(), self.news.clone(), self.folder.clone());
        self.tasks.spawn(async move {
            let catalog = palette::catalog(&shared, &folder).await;
            let _ = news.send(News::Catalog(folder, catalog));
        });
    }

    fn news(&mut self, news: News) {
        match news {
            News::History(read) => self.history(read),
            News::Sandbox { thread, missing, card } => {
                if self.thread.as_deref() != Some(&thread) {
                    return;
                }
                self.shared.state().sandbox = missing;
                // One card for one Codex, however many conversations.
                if let Some(missing) = missing
                    && let Some(what) = card
                    && !std::mem::replace(&mut self.sandbox_asked, true)
                {
                    let number = format!("sandbox-{}", now());
                    self.wait(sandbox::ID.into(), number, None, what, For::Sandbox { missing });
                }
                self.publish();
            }
            News::Catalog(folder, _) if folder != self.folder => {}
            News::Catalog(_, catalog) => {
                self.shared.state().skills.clone_from(&catalog.skills);
                self.catalog = catalog;
                self.publish();
            }
        }
    }

    /// Codex says how its sandbox's setup went.
    pub fn sandbox_set_up(&mut self, params: &Value) {
        if !std::mem::take(&mut self.shared.state().setting_up) {
            return;
        }
        if params["success"] != true {
            let why = params["error"].as_str().unwrap_or("unknown error");
            return self.note(format!("Codex's sandbox wasn't set up: {why}"), true);
        }
        self.shared.state().sandbox = None;
        self.asks.remove(sandbox::ID);
        // The conversation that runs keeps what it has, permissions too: the person chose them.
        self.note("Codex's sandbox is set up. New conversations use it.".to_owned(), false);
        self.publish();
    }

    /// Puts a menu of Codex's on the phone, if no ask of ours says what it waits for. True once
    /// Codex updates itself: no conversation comes of this one, and its screen shows how that goes.
    fn look_at_the_screen(&mut self) -> bool {
        let view = self.cx.screen();
        // Neither a question asked in passing nor the card about the sandbox stops anything, so
        // they don't say what Codex waits for.
        let asks = self.asks.keys().any(|key| !key.starts_with("q:") && key != sandbox::ID);
        let asked = self.desk.values().next().cloned().filter(|_| !asks);
        let quiet = !asks && !view.cursor_shown() && self.since.is_none();
        let rows = match (&asked, quiet) {
            (None, false) => Vec::new(),
            _ => view.text_rows(),
        };
        // A page can also be open while Codex works.
        let reads = !asks && asked.is_none();
        let waits = asked.or_else(|| {
            let name = quiet.then(|| menus::name(&rows)).flatten();
            name.map(str::to_owned)
        });
        let looked = Some((view.picture(), reads, waits));
        if looked == self.looked {
            return false;
        }
        let page = reads.then(|| page::card(&view)).flatten();
        let name = looked.as_ref().and_then(|(_, _, waits)| waits.as_deref());
        let card = page.or_else(|| menus::card(&view, name?));
        self.looked = looked;
        self.shared.state().asking = card.as_ref().is_some_and(|card| card.page.is_none());
        if card.is_some() {
            // What a person says now gets the answer that something has to be done first.
            self.cx.ready(true);
        }
        let has_card = card.is_some();
        if std::mem::replace(&mut self.has_card, has_card) || has_card {
            self.cx.card(card);
        }
        if !menus::updating(&view.text_rows()) {
            return false;
        }
        let text = "Codex is updating itself, as Terminal shows. Start it again when it says it \
            is done.";
        self.note(text.to_owned(), false);
        true
    }

    /// The state, whether "queue" makes sense, and the buttons.
    pub fn publish(&mut self) {
        // `kr` lays "needs you" over this while an ask of ours is open.
        let state = self.since.map_or(self.ended, |since| SessionState::Working { since });
        // Only changes, so that "seen" on a phone is not taken back.
        if self.state != Some(state) {
            self.state = Some(state);
            self.cx.state(state);
        }
        let working = self.since.is_some();
        self.cx.can_queue(working);
        let left_running = self.going.values().any(|item| item["type"] == "commandExecution");
        let commands = {
            let state = self.shared.state();
            state.thread.as_ref().map(|thread| {
                let (empty, sandbox, quits) = (state.empty, state.sandbox, state.quits);
                let of = palette::Of { working, empty, left_running, sandbox, quits };
                palette::commands(&self.catalog, &thread.settings, &thread.id, now(), of)
            })
        };
        self.cx.commands(commands.unwrap_or_default());
    }
}

// SPDX-License-Identifier: Apache-2.0

//! Follows one OpenCode in the main process: what its server says becomes the conversation, the
//! state, the asks and the buttons of the session.

use crate::act::Acts;
use crate::api::Api;
use crate::calls::Call;
use crate::link::{self, Heard, Up};
use crate::palette::{self, Catalog, Now};
use crate::plain;
use crate::screen;
use crate::shared::Shared;
use crate::turns::Turns;
use kr_plugin::api::talk::What;
use kr_plugin::api::{Card, Made, Program};
use kr_plugin::sync::mpsc;
use kr_plugin::task::{AbortHandle, AbortOnDropHandle, JoinSet};
use kr_plugin::text::dialog_keys;
use kr_plugin::time::{Duration, Instant, now, sleep, sleep_until};
use kr_plugin::{Cx, Event, Started, spawn};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// What our own tasks bring back.
pub enum News {
    /// The event stream is open, or open again: what happened before it is read from the server.
    Open,
    Event(Value),
    /// About the conversation that came to the screen.
    Session(Value),
    History {
        load: u32,
        session: String,
        /// The messages and what waits in the queue, if they could be read.
        read: Option<(Vec<Value>, Vec<Value>)>,
    },
    /// What a call that runs has printed so far, and what of it is new.
    Output {
        call: String,
        output: String,
        new: String,
    },
    Catalog(Catalog),
}

pub struct Follow {
    pub cx: Cx,
    pub shared: Rc<Shared>,
    /// The conversation on the screen, or the one that is about to be.
    pub wanted: Option<String>,
    /// How often another conversation came to the screen. Each begins with a note.
    pub switched: u32,
    pub note: bool,
    pub title: String,
    /// Where the conversation on the screen works.
    pub directory: String,
    pub turns: Turns,
    /// What the agent said last, for the line of a finished turn.
    pub words: String,
    /// The text of the messages that are being written, by the id of its item.
    pub texts: HashMap<String, String>,
    /// The thinking of those messages, by the id of its item. Some models' servers end it only
    /// after the answer, and its row belongs above that.
    pub thoughts: HashMap<String, String>,
    pub dirty: HashSet<String>,
    pub flush: Option<Instant>,
    pub calls: HashMap<String, Call>,
    /// What the turn on the screen has done so far, for the files that it made.
    pub making: Option<Made>,
    /// The picture whose card a phone has: whatever in the terminal waits for a key and no ask of
    /// ours says.
    card: Option<u64>,
    /// Events of the conversation that wait until its history is in.
    pub loading: Option<Vec<Value>>,
    /// Counts the reads of a history, so that only the last one counts.
    pub loads: u32,
    catalog: Catalog,
    /// When to read the catalog again.
    pub stale: Option<Instant>,
    /// The task that reads the event stream.
    listening: Option<AbortHandle>,
    pub tasks: JoinSet<()>,
    pub news: mpsc::UnboundedSender<News>,
}

/// Runs until OpenCode has ended.
pub async fn run(started: Started, program: &Program) {
    let Started { cx, mut events, .. } = started;
    if program.process.stand_in && !follow(&cx, &mut events).await {
        return;
    }
    plain::run(&cx, &mut events).await;
}

/// False once OpenCode has ended, and true if a plain one runs in our place.
async fn follow(cx: &Cx, events: &mut kr_plugin::Events) -> bool {
    let (news, mut inbox) = mpsc::unbounded_channel();
    let (told, tells) = mpsc::unbounded_channel();
    let (hears, mut heard) = mpsc::unbounded_channel();
    let (show, mut shown) = mpsc::unbounded_channel();
    let shared = Rc::new(Shared::new(cx.clone(), told, show));
    let acts = Acts::new(shared.clone());
    let _joined = AbortOnDropHandle::new(spawn(link::keep(hears, tells)));
    let mut follow = Follow::new(shared, news);
    cx.takes_files(true);
    let plain = loop {
        kr_plugin::select! {
            event = events.next() => match event {
                Some(Event::Person { id, wish, done, .. }) => acts.take(id, wish, done),
                Some(Event::Ended) | None => break false,
                Some(_) => {}
            },
            Some(heard) = heard.recv() => match heard {
                Heard::Said(Up::Plain { other }) => {
                    follow.gave_up(other.as_deref());
                    break true;
                }
                Heard::Said(up) => follow.up(up),
                Heard::Lost => follow.lost(),
                Heard::Gone => break true,
            },
            Some(news) = inbox.recv() => follow.news(news),
            Some(session) = shown.recv() => follow.screen(session),
            () = at(follow.flush) => follow.flush(),
            () = at(follow.stale) => follow.load_catalog(),
            () = follow.turns.next() => follow.publish(),
            Some(_) = follow.tasks.join_next() => continue,
        }
        follow.look_for_a_dialog();
    };
    follow.lost();
    follow.show_card(None);
    plain
}

async fn at(when: Option<Instant>) {
    match when {
        Some(when) => sleep_until(when).await,
        None => std::future::pending().await,
    }
}

/// Reads the server's events for as long as anybody wants them.
async fn listen(api: Api, news: mpsc::UnboundedSender<News>) {
    loop {
        if let Some(mut events) = api.events().await {
            if news.send(News::Open).is_err() {
                return;
            }
            while let Some(event) = events.next().await {
                if news.send(News::Event(event)).is_err() {
                    return;
                }
            }
        }
        sleep(Duration::from_secs(1)).await;
    }
}

impl Follow {
    fn new(shared: Rc<Shared>, news: mpsc::UnboundedSender<News>) -> Follow {
        Follow {
            turns: Turns::new(shared.clone()),
            cx: shared.cx.clone(),
            shared,
            wanted: None,
            switched: 0,
            note: false,
            title: String::new(),
            directory: String::new(),
            words: String::new(),
            texts: HashMap::new(),
            thoughts: HashMap::new(),
            dirty: HashSet::new(),
            flush: None,
            calls: HashMap::new(),
            making: None,
            card: None,
            loading: None,
            loads: 0,
            catalog: Catalog::default(),
            stale: None,
            listening: None,
            tasks: JoinSet::new(),
            news,
        }
    }

    fn up(&mut self, up: Up) {
        match up {
            Up::Hello { instance, url, password, folder } => {
                let Some(api) = Api::new(&url, &password, &folder) else { return };
                self.turns.instance = instance;
                {
                    let mut state = self.shared.state();
                    state.api = Some(api.clone());
                    state.joined = true;
                }
                self.stop_listening();
                self.listening = Some(self.tasks.spawn(listen(api, self.news.clone())));
            }
            Up::Screen { session } => self.screen(session),
            Up::Starting => self.starting(),
            Up::Ready => self.started(),
            Up::Left => self.cx.nothing_to_open(),
            Up::Plain { .. } | Up::Unknown => {}
        }
    }

    fn stop_listening(&mut self) {
        if let Some(old) = self.listening.take() {
            old.abort();
        }
    }

    /// The server takes its time: the phone says so, with a button that stops it.
    fn starting(&mut self) {
        self.shared.state().starting = true;
        self.cx.line("OpenCode is starting");
        self.cx.commands(palette::starting());
        self.note_start("OpenCode is starting.");
    }

    fn note_start(&self, words: &str) {
        let what = What::Note { text: words.to_owned(), bad: false };
        self.cx.put(format!("start-{}", self.turns.instance), what);
    }

    /// A start that was said to take its time is over.
    fn started(&mut self) {
        if !std::mem::take(&mut self.shared.state().starting) {
            return;
        }
        self.cx.line("");
        self.publish();
        self.note_start("OpenCode took a while to start.");
    }

    /// Our part gave up, and plain OpenCode runs in its place.
    fn gave_up(&mut self, other: Option<&str>) {
        self.shared.state().starting = false;
        self.cx.line("");
        let again = "OpenCode runs without KalaReach's view this time. Starting it again may help.";
        self.note_start(other.unwrap_or(again));
    }

    /// The one in the terminal is gone.
    fn lost(&mut self) {
        self.stop_listening();
        let starting = {
            let mut state = self.shared.state();
            (state.api, state.joined) = (None, false);
            std::mem::take(&mut state.starting)
        };
        if starting {
            self.cx.line("");
            self.cx.commands(Vec::new());
            self.note_start("OpenCode was stopped before it started.");
        }
    }

    /// Puts on the phone whatever stands where the message box should, while nothing goes on: a
    /// sign-in, a list to pick from, a notice.
    fn look_for_a_dialog(&mut self) {
        let quiet = !self.turns.asking() && !self.shared.state().working();
        let view = self.cx.screen();
        if !quiet || !view.full_screen() {
            self.show_card(None);
            return;
        }
        if self.card == Some(view.picture()) {
            return;
        }
        let rows = view.text_rows();
        let (row, column) = view.cursor();
        let cursor = view.cursor_shown().then_some((row.into(), column.into()));
        let waits = !screen::is_an_offer(&rows) && !screen::takes_a_message(&rows, cursor);
        self.show_card(waits.then(|| Card {
            picture: view.picture(),
            rows: (0..).zip(&rows).filter(|(_, row)| !row.is_empty()).map(|(at, _)| at).collect(),
            text: String::new(),
            keys: dialog_keys(&rows),
            only_back: false,
            says: Vec::new(),
            types: BTreeMap::new(),
        }));
    }

    fn show_card(&mut self, card: Option<Card>) {
        let picture = card.as_ref().map(|card| card.picture);
        if self.card != picture {
            self.card = picture;
            self.cx.card(card);
        }
    }

    /// Another conversation came to the screen. It takes over once we know what it is.
    fn screen(&mut self, session: String) {
        self.wanted = Some(session.clone());
        let shown = {
            let mut state = self.shared.state();
            let shown = state.session.as_deref() == Some(session.as_str());
            state.next = (!shown).then(|| session.clone());
            shown
        };
        if shown {
            return;
        }
        let Some(api) = self.shared.api() else { return };
        let news = self.news.clone();
        self.tasks.spawn(async move {
            for wait in [0, 1, 5] {
                sleep(Duration::from_secs(wait)).await;
                if let Ok(info) = api.get(&format!("/api/session/{session}")).await {
                    let _ = news.send(News::Session(info));
                    return;
                }
            }
        });
    }

    fn news(&mut self, news: News) {
        match news {
            News::Open => self.open(),
            News::Event(event) => self.event(event),
            News::Session(info) => self.session(&info),
            // A later read is on its way.
            News::History { load, .. } if load != self.loads => {}
            News::History { session, read: Some((messages, inbox)), .. } => {
                self.history(&session, &messages, &inbox);
            }
            // What is known stays, and goes on from the events.
            News::History { session, read: None, .. } => {
                self.replay(&session);
                self.publish();
            }
            News::Output { call, output, new } => self.output(&call, output, &new),
            News::Catalog(catalog) => {
                self.shared.state().commands.clone_from(&catalog.commands);
                self.catalog = catalog;
                self.publish();
            }
        }
    }

    /// The events start again here, so what they would have told us is read once.
    fn open(&mut self) {
        self.started();
        self.cx.ready(true);
        if let Some(api) = self.shared.api() {
            self.turns.reload(api);
        }
        // A look at another conversation that failed is tried again.
        if let Some(wanted) = self.wanted.clone() {
            self.screen(wanted);
        }
        self.load();
        self.load_catalog();
    }

    /// Where the conversation on the screen works.
    pub fn folder(&self) -> String {
        match self.directory.as_str() {
            "" => self.shared.api().map(|api| api.folder().to_owned()).unwrap_or_default(),
            directory => directory.to_owned(),
        }
    }

    pub fn load_catalog(&mut self) {
        self.stale = None;
        let Some(api) = self.shared.api() else { return };
        let news = self.news.clone();
        self.tasks.spawn(async move {
            let sessions = [
                ("limit", "20"),
                ("order", "desc"),
                ("parentID", "null"),
                ("directory", api.folder()),
            ];
            let (models, agents, commands, skills, sessions) = kr_plugin::join!(
                api.list("/api/model"),
                api.list("/api/agent"),
                api.list("/api/command"),
                api.list("/api/skill"),
                api.search("/api/session", &sessions),
            );
            let catalog = Catalog {
                models: models.unwrap_or_default(),
                agents: agents.unwrap_or_default(),
                commands: commands.unwrap_or_default(),
                skills: skills.unwrap_or_default(),
                sessions: sessions.unwrap_or_default(),
            };
            let _ = news.send(News::Catalog(catalog));
        });
    }

    /// Sends the buttons and whether words can wait in a queue.
    pub fn publish(&self) {
        let state = self.shared.state();
        // While it starts, what starting() put there stays.
        if state.starting {
            return;
        }
        // Stop and the queue are about the conversation on the screen, not one in another tab.
        let working = state.working();
        self.cx.can_queue(working);
        self.cx.commands(palette::commands(
            &self.catalog,
            &Now {
                session: state.session.as_deref(),
                agent: &state.agent,
                model: state.model.as_ref(),
                working,
                time: now(),
            },
        ));
    }
}

// SPDX-License-Identifier: Apache-2.0

//! Follows one OpenCode in the main process: what its server says becomes the conversation, the
//! state, the asks and the buttons of the session.

use crate::act::{Acts, Asked};
use crate::api::Api;
use crate::calls::Call;
use crate::link::{self, Heard, Up};
use crate::lists;
use crate::palette::{self, Catalog, Now};
use crate::plain;
use crate::queue;
use crate::screen;
use crate::shared::{Shared, Stop};
use crate::turns::Turns;
use kr_plugin::api::talk::What;
use kr_plugin::api::{Card, Made, Program, Stands};
use kr_plugin::sync::mpsc;
use kr_plugin::task::{AbortHandle, AbortOnDropHandle, JoinSet};
use kr_plugin::text::dialog_keys;
use kr_plugin::time::{Duration, Instant, now, sleep, sleep_until};
use kr_plugin::{Cx, Event, Started, page, spawn};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// How long words wait for the screen to say which conversation the command line picked. One that
/// isn't there any more never comes.
const PICKS: Duration = Duration::from_secs(15);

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
        read: Option<Read>,
    },
    /// What a call that runs has printed so far, and what of it is new.
    Output {
        call: String,
        output: String,
        new: String,
    },
    Catalog(Catalog),
}

/// A conversation as the server has it.
pub struct Read {
    /// The newest first.
    pub messages: Vec<Value>,
    /// There are older ones.
    pub more: bool,
    /// What waits in the queue, if that could be read.
    pub inbox: Option<Vec<Value>>,
    /// What we had waiting there before it was read.
    pub waits: Vec<String>,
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
    /// The rows of what OpenCode has put into its queue itself, until it takes them.
    pub reports: HashMap<String, What>,
    pub dirty: HashSet<String>,
    pub flush: Option<Instant>,
    pub calls: HashMap<String, Call>,
    /// What the turn on the screen has done so far, for the files that it made.
    pub making: Option<Made>,
    /// The picture whose card a phone has: whatever in the terminal waits for a key and no ask of
    /// ours says.
    card: Option<u64>,
    /// The screen when it last took a message, which goes on below a page.
    behind: Vec<String>,
    /// Events of the conversation that wait until its history is in.
    pub loading: Option<Vec<Value>>,
    /// Counts the reads of a history, so that only the last one counts.
    pub loads: u32,
    catalog: Catalog,
    /// When to read the catalog again.
    pub stale: Option<Instant>,
    /// Until when words wait for the conversation that the command line picks.
    ready_by: Option<Instant>,
    /// The task that reads the event stream.
    listening: Option<AbortHandle>,
    pub tasks: JoinSet<()>,
    pub news: mpsc::UnboundedSender<News>,
}

/// Runs until OpenCode has ended.
pub async fn run(started: Started, program: &Program) {
    let Started { cx, mut events, saved, .. } = started;
    if program.process.stand_in && !follow(&cx, &mut events, program.saved, &saved).await {
        return;
    }
    plain::run(&cx, &mut events).await;
}

/// False once OpenCode has ended, and true if a plain one runs in our place.
async fn follow(
    cx: &Cx,
    events: &mut kr_plugin::Events,
    format: Option<u32>,
    saved: &[u8],
) -> bool {
    let (news, mut inbox) = mpsc::unbounded_channel();
    let (told, tells) = mpsc::unbounded_channel();
    let (hears, mut heard) = mpsc::unbounded_channel();
    let (show, mut shown) = mpsc::unbounded_channel();
    let shared = Rc::new(Shared::new(cx.clone(), told, show));
    shared.stop_from_before(format, saved);
    let acts = Acts::new(shared.clone());
    let _joined = AbortOnDropHandle::new(spawn(link::keep(hears, tells)));
    let mut follow = Follow::new(shared, news);
    cx.takes_files(true);
    let plain = loop {
        kr_plugin::select! {
            event = events.next() => match event {
                Some(Event::Person { id, wish, done, by }) => {
                    acts.take(Asked { person: id, by }, wish, done);
                }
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
                Heard::Gone => {
                    follow.sees_no_more();
                    break true;
                }
            },
            Some(news) = inbox.recv() => follow.news(news),
            Some(session) = shown.recv() => follow.screen(session),
            () = at(follow.flush) => follow.flush(),
            () = at(follow.stale) => follow.load_catalog(),
            () = at(follow.ready_by) => follow.ready(),
            () = follow.turns.next() => follow.publish(),
            () = follow.shared.picked.notified() => follow.publish(),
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
            reports: HashMap::new(),
            dirty: HashSet::new(),
            flush: None,
            calls: HashMap::new(),
            making: None,
            card: None,
            behind: Vec::new(),
            loading: None,
            loads: 0,
            catalog: Catalog::default(),
            stale: None,
            ready_by: None,
            listening: None,
            tasks: JoinSet::new(),
            news,
        }
    }

    fn up(&mut self, up: Up) {
        match up {
            Up::Hello { instance, url, password, folder, quits, picks } => {
                let Some(api) = Api::new(&url, &password, &folder) else { return };
                self.turns.instance = instance;
                {
                    let mut state = self.shared.state();
                    state.api = Some(api.clone());
                    (state.joined, state.quits, state.picks) = (true, quits, picks);
                }
                self.stop_listening();
                self.listening = Some(self.tasks.spawn(listen(api, self.news.clone())));
            }
            Up::Screen { session } => self.moved(session),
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
        let again = "This OpenCode shows only in Terminal. Start it again to see its conversation \
            here.";
        self.note_start(other.unwrap_or(again));
    }

    /// Our part in the terminal failed in the middle of a conversation, and plain OpenCode goes on
    /// with it. What ran on that server ended with it, and a phone rings for that as for any turn.
    fn sees_no_more(&mut self) {
        let Some(session) = self.shared.session() else { return };
        self.cut_off();
        // Nobody sends these now. One that was on its way may have arrived. An app from before shows
        // a held message as one that waits.
        if self.cx.shows_held() {
            let waits = self.cx.all_waiting().into_iter().filter(|one| one.stands == Stands::Waits);
            waits.for_each(|one| self.cx.hold(&one.item));
        }
        let text = "KalaReach can't show this conversation any more. OpenCode keeps running: go on \
            in Terminal.";
        let what = What::Note { text: text.to_owned(), bad: true };
        self.cx.put(format!("no-more-{}", self.turns.instance), what);
        if self.shared.state().working() {
            let kind = "session.execution.failed";
            self.shared.state().busy.clear();
            text.clone_into(&mut self.words);
            self.turn(kind);
            self.turns.event(kind, &json!({ "sessionID": session }));
        }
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
    /// sign-in, a list to pick from, a notice. A page can also be open while something does.
    fn look_for_a_dialog(&mut self) {
        // Until the server has said what it waits for, a dialog can be a permission, and then Enter
        // takes what no card says.
        let known = self.turns.known() && !self.turns.asking();
        let works = self.shared.state().working();
        let view = self.cx.screen();
        if !known || !view.full_screen() {
            self.show_card(None);
            return;
        }
        if self.card == Some(view.picture()) && !works {
            return;
        }
        let rows = view.text_rows();
        let (row, column) = view.cursor();
        let cursor = view.cursor_shown().then_some((row.into(), column.into()));
        if screen::takes_a_message(&rows, cursor) {
            self.behind.clone_from(&rows);
        } else if let Some(page) = lists::page(&view, &self.behind) {
            let lines = page::lines(&page.says, page.cols);
            return self.show_card(Some(page::card(
                view.picture(),
                page.name,
                page.rows,
                lines,
                &[],
            )));
        }
        if works {
            return self.show_card(None);
        }
        let waits = !screen::is_an_offer(&rows) && !screen::takes_a_message(&rows, cursor);
        // One of the server's questions, which has a card of its own or is over already.
        let own = plain::dialog(&self.cx);
        self.show_card(own.or_else(|| {
            waits.then(|| {
                let card = Card {
                    picture: view.picture(),
                    rows: Vec::new(),
                    says: Vec::new(),
                    text: String::new(),
                    keys: Vec::new(),
                    types: BTreeMap::new(),
                    only_back: false,
                    page: None,
                };
                if let Some(list) = lists::open(&view) {
                    let keys = dialog_keys(&list.says);
                    // Nobody presses Enter on a row that the card doesn't show.
                    return Card {
                        rows: list.rows,
                        says: list.says,
                        keys,
                        only_back: !list.marked,
                        ..card
                    };
                }
                let shown = (0..).zip(&rows).filter(|(_, row)| !row.is_empty());
                Card { rows: shown.map(|(at, _)| at).collect(), keys: dialog_keys(&rows), ..card }
            })
        }));
    }

    fn show_card(&mut self, card: Option<Card>) {
        let picture = card.as_ref().map(|card| card.picture);
        if self.card != picture {
            self.card = picture;
            self.cx.card(card);
        }
    }

    /// The terminal shows this conversation, which a phone may have asked for.
    fn moved(&mut self, session: String) {
        {
            let mut state = self.shared.state();
            // What a phone picked last is on its way there, and this is what it picked before.
            if state.session.is_some() && state.next.as_ref().is_some_and(|next| *next != session) {
                return;
            }
            let here = state.current();
            state.moved += u64::from(here.is_some_and(|here| here != session));
        }
        self.screen(session);
        if self.ready_by.is_some() {
            self.ready();
        }
    }

    /// Another conversation came to the screen. It takes over once we know what it is.
    fn screen(&mut self, session: String) {
        self.wanted = Some(session.clone());
        let shown = {
            let mut state = self.shared.state();
            let shown = state.session.as_deref() == Some(session.as_str());
            if shown {
                state.next = None;
            } else if state.session.is_none() {
                state.next = Some(session.clone());
            }
            shown
        };
        if shown {
            return;
        }
        let Some(api) = self.shared.api() else { return };
        let (news, shared) = (self.news.clone(), self.shared.clone());
        self.tasks.spawn(async move {
            for wait in [0, 1, 5, 15, 30] {
                sleep(Duration::from_secs(wait)).await;
                if let Ok(info) = api.get(&format!("/api/session/{session}")).await {
                    let _ = news.send(News::Session(info));
                    return;
                }
            }
            // One that a phone picked and that isn't there any more.
            let mut state = shared.state();
            if state.session.is_some() && state.next.as_ref() == Some(&session) {
                state.next = None;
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
            News::History { session, read: Some(read), .. } => self.history(&session, read),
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

    /// Words from a phone have somewhere to go now.
    fn ready(&mut self) {
        self.ready_by = None;
        self.cx.ready(true);
    }

    /// The events start again here, so what they would have told us is read once.
    fn open(&mut self) {
        self.started();
        let waits = {
            let state = self.shared.state();
            state.picks && state.current().is_none()
        };
        match waits {
            true => self.ready_by = Some(Instant::now() + PICKS),
            false => self.ready(),
        }
        if let Some(api) = self.shared.api() {
            self.turns.reload(api.clone());
            // Nobody heard whether the turn that somebody stopped is over.
            let stop = self.shared.state().stop.clone();
            if let Some(Stop { session, waits, .. }) = stop.filter(|_| self.cx.shows_held()) {
                let mut ids = self.cx.queued(&session);
                ids.retain(|id| waits.contains(id));
                self.tasks.spawn(queue::stopped(self.shared.clone(), api, session, ids));
            }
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
                empty: state.empty,
                agent: &state.agent,
                model: state.model.as_ref(),
                working,
                quits: state.quits,
                time: now(),
            },
        ));
    }
}

// SPDX-License-Identifier: Apache-2.0

//! `kr` as a test has it: one session with one program in it, a person with a phone, and nothing
//! real behind them. It keeps what a phone would show, answers each request as `kr` does, and fails
//! the test when the plugin does what `kr` doesn't allow.

use super::streams::{From, MOST, Next, Stream};
use crate::api::stand_in::{Act, Happened, Side, StandIn};
use crate::api::talk::{Answer, Ask, AskWhat, What, Why};
use crate::api::{
    self, AtPrompt, Card, Desk, Did, Error, Event, FileInfo, Hook, Host, Http, INTERFACE, Made,
    Not, On, Only, Os, Over, Phones, Process, Program, Reopens, Reply, Request, Role, Row, Run,
    Screen, Show, Stands, Start, Taken, Type, Typed, Waits, Want, Wish,
};
use crate::http::Response;
use crate::native::Native;
use crate::plugin::Plugin;
use crate::time::{Duration, Instant, now};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// So many messages without a rest are a plugin that goes round in circles.
const CIRCLE: usize = 100_000;
/// A wish that is older is over: the phone has heard that nobody knows.
const LONGEST: Duration = Duration::from_secs(40);

/// Something that the plugin typed.
#[derive(Clone, Debug)]
pub struct Typing {
    /// As the program reads it: several lines of words as one paste, if it takes that.
    pub bytes: Vec<u8>,
    pub on: On,
}

impl Typing {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

type OnType = Box<dyn FnMut(&mut Screen, &[u8])>;
type OnRun = Box<dyn FnMut(&Run, &[u8]) -> (Vec<u8>, i32)>;
type OnHttp = Box<dyn FnMut(&Http, &[u8]) -> Option<Response>>;

pub struct Kr {
    plugin: Plugin,
    /// None once the program has ended.
    native: Option<Native>,
    program: Program,
    /// It runs in the place of the program.
    stand_in: Option<StandIn>,
    /// What is still to be said to the plugin.
    todo: VecDeque<(Event, Vec<u8>)>,
    alarms: Vec<(Instant, u64)>,
    count: u64,

    // What phones show.
    /// The conversation, in order.
    pub items: Vec<(String, What)>,
    /// All parts of the session as they are now.
    pub shows: Show,
    /// The questions that are open.
    pub asks: Vec<Ask>,
    /// How each question ended: with a phone's answer, or without.
    pub answered: Vec<(String, Taken)>,
    pub unasked: Vec<(String, Over)>,
    pub card: Option<Card>,
    pub waits: Vec<Waits>,
    pub reopens: Option<Reopens>,
    pub at_prompt: Option<AtPrompt>,
    /// The wishes that the plugin said it is on.
    pub has: Vec<u64>,
    did: HashMap<u64, Did>,

    // The program and its computer.
    pub typed: Vec<Typing>,
    /// Paths and what is in each file. Folders are there as far as a file is below them.
    pub files: BTreeMap<String, Vec<u8>>,
    /// What the plugin wrote into its own folder.
    pub written: BTreeMap<String, Vec<u8>>,
    /// What hooks printed, and those that were another instance's.
    pub printed: Vec<(String, Vec<u8>)>,
    pub passed_on: Vec<String>,
    /// What each turn may have made.
    pub made: Vec<Made>,
    /// What went to the stand-in, or what a stand-in did.
    pub told: Vec<Vec<u8>>,
    pub acts: Vec<(Act, Vec<u8>)>,
    pub kept: BTreeMap<String, String>,
    pub saved: Option<(u32, Vec<u8>)>,
    /// Other processes that live.
    pub processes: BTreeMap<u32, Process>,
    /// All texts that may name web pages on this computer.
    pub links: Vec<String>,
    /// Everything that was asked for, for what has no field here.
    pub wants: Vec<Want>,

    screen: Screen,
    /// The rows that the plugin has.
    sent: BTreeMap<u16, Row>,
    desk: Desk,
    keyboard: bool,
    /// When Stop was pressed last, and when each wish came, in messages.
    stopped: u64,
    /// How often somebody had typed by that Stop.
    stopped_at: u64,
    wished: HashMap<u64, Instant>,
    /// The same for the messages that wait.
    waited: HashMap<String, u64>,
    /// The questions whose answer the plugin has, and has said nothing about.
    answering: HashSet<String>,
    /// The hooks that may print words, because a person has answered.
    may_print: HashSet<String>,
    streams: BTreeMap<u64, Stream>,
    joined: Option<u64>,
    /// The connections of a stand-in.
    screen_is: Option<u64>,
    main_is: Option<u64>,
    /// Those that wait, with what the program gave them.
    hooks: Vec<(Hook, Vec<u8>)>,
    next_typed: VecDeque<Typed>,
    on_type: OnType,
    on_run: OnRun,
    on_http: OnHttp,
}

/// A program as it is followed after it was typed at the prompt.
pub fn program(name: &str) -> Program {
    let process = Process {
        pid: 4242,
        started: 1,
        group: 4242,
        name: name.to_owned(),
        path: format!("/usr/local/bin/{name}"),
        args: vec![name.to_owned()],
        folder: None,
        elsewhere: false,
        stand_in: false,
    };
    Program {
        session: "5e55104".to_owned(),
        process,
        folder: "/work".to_owned(),
        front: Some(1),
        typed: Some(name.to_owned()),
        saved: None,
        known: Vec::new(),
        waits: Vec::new(),
        drawn: false,
        away: false,
        parcel: None,
    }
}

/// The same program after these words, as its stand-in in the terminal starts.
pub fn stand_in(name: &str, args: &[&str]) -> StandIn {
    StandIn {
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        folders: BTreeMap::new(),
        folder: "/work".to_owned(),
        session: Some("5e55104".to_owned()),
        terminal: true,
        env: BTreeMap::new(),
        program: format!("/usr/local/bin/{name}"),
        real: format!("/usr/local/bin/{name}"),
        screen: format!("unix:///home/me/.kalareach/run/{name}/screen"),
        proxy: Some("http://127.0.0.1:4711".to_owned()),
        group: 4242,
    }
}

impl Kr {
    /// The plugin runs in the terminal in the place of its program.
    pub fn in_place(plugin: Plugin, stand_in: StandIn) -> Kr {
        let mut kr = Kr::new(plugin, program("a stand-in"));
        kr.stand_in = Some(stand_in);
        kr
    }

    /// The plugin follows this program from now on. The clock stands at the start of a test's time.
    pub fn new(plugin: Plugin, program: Program) -> Kr {
        let native = Native::in_a_test(plugin);
        let screen = Screen { cols: 80, lines: 24, cursor_shown: true, ..Screen::default() };
        let mut kr = Kr {
            plugin,
            native: Some(native),
            program,
            stand_in: None,
            todo: VecDeque::new(),
            alarms: Vec::new(),
            count: 0,
            items: Vec::new(),
            shows: Show::default(),
            asks: Vec::new(),
            answered: Vec::new(),
            unasked: Vec::new(),
            card: None,
            waits: Vec::new(),
            reopens: None,
            at_prompt: None,
            has: Vec::new(),
            did: HashMap::new(),
            typed: Vec::new(),
            files: BTreeMap::new(),
            written: BTreeMap::new(),
            printed: Vec::new(),
            passed_on: Vec::new(),
            made: Vec::new(),
            told: Vec::new(),
            acts: Vec::new(),
            kept: BTreeMap::new(),
            saved: None,
            processes: BTreeMap::new(),
            links: Vec::new(),
            wants: Vec::new(),
            screen,
            sent: BTreeMap::new(),
            desk: Desk { window: true, ..Desk::default() },
            keyboard: false,
            stopped: 0,
            stopped_at: 0,
            wished: HashMap::new(),
            waited: HashMap::new(),
            answering: HashSet::new(),
            may_print: HashSet::new(),
            streams: BTreeMap::new(),
            joined: None,
            screen_is: None,
            main_is: None,
            hooks: Vec::new(),
            next_typed: VecDeque::new(),
            on_type: Box::new(|_, _| {}),
            on_run: Box::new(|run, _| panic!("the test has no answer to {run:?}")),
            on_http: Box::new(|http, _| panic!("the test has no answer to {http:?}")),
        };
        kr.processes.insert(kr.program.process.pid, kr.program.process.clone());
        kr
    }

    /// What the program does with what is typed: it draws on the screen.
    pub fn on_type(mut self, does: impl FnMut(&mut Screen, &[u8]) + 'static) -> Kr {
        self.on_type = Box::new(does);
        self
    }

    /// What the program prints when it is run again, and its exit code.
    pub fn on_run(mut self, does: impl FnMut(&Run, &[u8]) -> (Vec<u8>, i32) + 'static) -> Kr {
        self.on_run = Box::new(does);
        self
    }

    /// What the program's server answers. None: nobody listens there.
    pub fn on_http(mut self, does: impl FnMut(&Http, &[u8]) -> Option<Response> + 'static) -> Kr {
        self.on_http = Box::new(does);
        self
    }

    pub fn file(mut self, path: &str, bytes: impl AsRef<[u8]>) -> Kr {
        self.files.insert(path.to_owned(), bytes.as_ref().to_vec());
        self
    }

    /// Starts the plugin, and tells it what it needs to know of the screen and the people.
    pub fn start(mut self) -> Kr {
        self.begin();
        self
    }

    fn begin(&mut self) {
        let mut program = self.program.clone();
        program.known = self.items.iter().map(|(id, _)| id.clone()).collect();
        program.waits = self.waits.clone();
        program.saved = self.saved.as_ref().map(|(format, _)| *format);
        let host = Host {
            os: Os::Linux,
            version: "0.1.0".to_owned(),
            root: "/home/me/.kalareach".to_owned(),
            program: "/home/me/.kalareach/bin/kr".to_owned(),
            home: "/home/me".to_owned(),
            uploads: "/home/me/.kalareach/uploads".to_owned(),
            off: false,
        };
        let role = match &self.stand_in {
            Some(stand_in) => Role::StandIn(stand_in.clone()),
            None => Role::Program(program),
        };
        let start = Start { host, role, can: Vec::new() };
        let saved = self.saved.as_ref().map(|(_, state)| state.clone()).unwrap_or_default();
        let message = api::pack(&start, &saved).expect("a start is JSON");
        let native = self.native.as_mut().expect("the program still runs");
        let requests = native.start(&message);
        self.take(requests);
        if self.stand_in.is_none() {
            self.tell(Event::Desk(self.desk));
            self.sent.clear();
            self.send_screen();
        }
        self.settle();
    }

    /// The plugin ends, as it does when `kr` is updated, and another instance goes on.
    pub fn restart(&mut self) {
        self.native = None;
        let now = Instant::now();
        self.native = Some(Native::in_a_test(self.plugin));
        // It is the same day.
        super::pass_to(now);
        (self.keyboard, self.joined) = (false, None);
        self.alarms.clear();
        self.todo.clear();
        self.streams.clear();
        // `kr` answers what was open. The hooks join again, and their questions stay.
        let open: Vec<_> = self.wished.keys().filter(|id| !self.did.contains_key(id)).collect();
        for id in open.into_iter().copied().collect::<Vec<_>>() {
            let text = "KalaReach was updated in that moment. Try again.".to_owned();
            self.did.insert(id, Did::No { why: Why::NotNow, text });
        }
        self.answering.clear();
        self.begin();
        for (hook, event) in self.hooks.clone() {
            self.event(Event::Hook(hook), &event);
        }
    }

    // ---------------------------------------------------------------------------- what happens

    /// All of this arrives in one go, before the plugin has said a word to any of it.
    pub fn at_once(&mut self, events: Vec<Event>) {
        for event in &events {
            if let Event::Answer { ask, .. } = event {
                self.answering.insert(ask.clone());
            }
        }
        self.todo.extend(events.into_iter().map(|event| (event, Vec::new())));
        self.settle();
    }

    /// Something that has no function of its own here.
    pub fn event(&mut self, event: Event, tail: &[u8]) {
        self.todo.push_back((event, tail.to_vec()));
        self.settle();
    }

    /// The program draws this, from the top left on. All other rows are empty.
    pub fn draw(&mut self, text: &str) {
        self.change(|screen| {
            screen.rows = (0..).zip(text.lines()).map(|(at, line)| (at, row(line))).collect();
        });
    }

    /// Changes anything about the screen. `rows` has all rows that aren't empty.
    pub fn change(&mut self, change: impl FnOnce(&mut Screen)) {
        change(&mut self.screen);
        self.send_screen();
        self.settle();
    }

    /// Time goes on, and everything that waits for a moment comes at its own.
    pub fn pass(&mut self, duration: Duration) {
        let end = Instant::now() + duration;
        self.settle();
        while let Some(&(at, id)) = self.alarms.iter().min().filter(|(at, _)| *at <= end) {
            self.alarms.retain(|(_, of)| *of != id);
            super::pass_to(at);
            self.reply(id, Reply::Done);
            self.settle();
        }
        super::pass_to(end);
        self.settle();
    }

    /// Time goes on until this is so.
    ///
    /// # Panics
    /// If it isn't within a minute of the test's time.
    #[track_caller]
    pub fn until(&mut self, what: &str, mut is: impl FnMut(&Kr) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !is(self) {
            assert!(Instant::now() < end, "not within a minute: {what}\n{self:?}");
            self.pass(Duration::from_millis(10));
        }
    }

    /// The person wants this. The number is for [`Kr::did`].
    pub fn wish(&mut self, wish: Wish) -> u64 {
        self.count += 1;
        let id = self.count;
        self.wished.insert(id, Instant::now());
        self.event(Event::Person { id, wish }, &[]);
        id
    }

    pub fn say(&mut self, text: &str) -> u64 {
        self.wish(Wish::Say { text: text.to_owned(), files: Vec::new(), now: false })
    }

    pub fn run(&mut self, button: &str, value: Option<&str>) -> u64 {
        self.wish(Wish::Run { button: button.to_owned(), value: value.map(str::to_owned) })
    }

    /// Stop: what waits is held, and what was asked for before isn't typed any more.
    pub fn stop(&mut self) -> u64 {
        let mut any = false;
        for one in &mut self.waits {
            any |= std::mem::replace(&mut one.stands, Stands::Held) != Stands::Held;
        }
        self.stopped = self.count + 1;
        self.stopped_at = self.desk.keys;
        self.at_prompt = None;
        if any {
            self.tell(Event::Waits { waits: self.waits.clone() });
        }
        self.wish(Wish::Stop)
    }

    /// What came of a wish, once the plugin has said it.
    pub fn did(&self, wish: u64) -> Option<&Did> {
        self.did.get(&wish)
    }

    /// The program ran a hook that waits for an answer. Its id is for [`Kr::print_of`].
    pub fn hook(&mut self, name: &str, event: &serde_json::Value) -> String {
        self.hook_with(name, event, true)
    }

    /// The same for one that only tells.
    pub fn hook_tells(&mut self, name: &str, event: &serde_json::Value) {
        self.hook_with(name, event, false);
    }

    fn hook_with(&mut self, name: &str, event: &serde_json::Value, waits: bool) -> String {
        self.count += 1;
        let id = format!("hook-{}", self.count);
        let (name, pid) = (name.to_owned(), self.program.process.pid);
        let hook = Hook { id: id.clone(), name, pid, env: BTreeMap::new(), since: now(), waits };
        let event = event.to_string().into_bytes();
        if waits {
            self.hooks.push((hook.clone(), event.clone()));
        }
        self.event(Event::Hook(hook), &event);
        id
    }

    /// Somebody answered at the computer, so the hook has gone.
    pub fn hook_gone(&mut self, hook: &str) {
        self.hooks.retain(|(one, _)| one.id != hook);
        self.event(Event::HookOver { hook: hook.to_owned(), printed: Some(false) }, &[]);
    }

    /// What this hook printed. Empty: nothing, and it went.
    pub fn print_of(&self, hook: &str) -> Option<&[u8]> {
        self.printed.iter().find(|(of, _)| of == hook).map(|(_, words)| words.as_slice())
    }

    /// "Send" on a message that a Stop held.
    #[track_caller]
    pub fn send_held(&mut self, item: &str) -> u64 {
        let held = self.waits.iter_mut().find(|one| one.item == item);
        let held = held.filter(|one| one.stands == Stands::Held).expect("a message that is held");
        held.stands = Stands::Waits;
        let (item, message) = (held.item.clone(), held.message.clone());
        self.waits_from_now(&item);
        self.wish(Wish::SendHeld { item, message })
    }

    /// A phone answers a question as it is now.
    #[track_caller]
    pub fn answer(&mut self, ask: &str, answer: Answer) {
        let seen = self.asks.iter().find(|one| one.id == ask).cloned();
        let seen = seen.unwrap_or_else(|| panic!("{ask} isn't open"));
        assert!(self.answer_to_what_it_saw(&seen, answer), "{ask} has an answer already");
    }

    /// The same for a phone that may be behind, with what it had on its screen. False: the question
    /// is another one by now, or has an answer, so the plugin never hears of this one.
    #[track_caller]
    pub fn answer_to_what_it_saw(&mut self, seen: &Ask, answer: Answer) -> bool {
        if let (Answer::Allow { always: Some(id) }, AskWhat::Permission { always, .. }) =
            (&answer, &seen.what)
        {
            assert!(always.iter().any(|one| one.id == *id), "{id} wasn't offered");
        }
        if !self.asks.contains(seen) || !self.answering.insert(seen.id.clone()) {
            return false;
        }
        self.may_print.extend(seen.hook.clone());
        self.event(Event::Answer { ask: seen.id.clone(), answer }, &[]);
        true
    }

    /// Somebody typed at the computer.
    pub fn typed_at_the_desk(&mut self) {
        self.desk.keys += 1;
        self.desk.last = Some(now());
        self.event(Event::Desk(self.desk), &[]);
    }

    pub fn desk(&mut self, desk: Desk) {
        self.desk = desk;
        self.event(Event::Desk(desk), &[]);
    }

    pub fn phones(&mut self, phones: Phones) {
        self.event(Event::Phones(phones), &[]);
    }

    /// Another program has the terminal.
    pub fn behind(&mut self) {
        self.program.front = None;
        self.event(Event::Behind, &[]);
    }

    pub fn front(&mut self, number: u64) {
        self.program.front = Some(number);
        self.event(Event::Front { number }, &[]);
    }

    /// The program has ended, and the plugin with it, after the time that it has for what is left.
    pub fn end(&mut self) {
        self.processes.remove(&self.program.process.pid);
        self.event(Event::Ended, &[]);
        self.pass(Duration::from_secs(5));
        self.native = None;
    }

    /// A file grows.
    pub fn append(&mut self, path: &str, bytes: impl AsRef<[u8]>) {
        self.files.entry(path.to_owned()).or_default().extend(bytes.as_ref());
        self.settle();
    }

    /// The stand-in, or whatever the plugin is joined with, says this.
    #[track_caller]
    pub fn stand_in_says(&mut self, bytes: impl AsRef<[u8]>) {
        let joined = self.joined.expect("the plugin hasn't joined its stand-in");
        self.stream_says(joined, bytes);
    }

    #[track_caller]
    fn stream_says(&mut self, stream: u64, bytes: impl AsRef<[u8]>) {
        let Some(Stream { from: From::Said { bytes: all, .. }, .. }) =
            self.streams.get_mut(&stream)
        else {
            panic!("that stream isn't open");
        };
        all.extend(bytes.as_ref());
        self.settle();
    }

    /// The last stream over HTTP that is open says this.
    #[track_caller]
    pub fn server_says(&mut self, bytes: impl AsRef<[u8]>) {
        let open = self.streams.iter().rev().find(|(id, stream)| {
            matches!(stream.from, From::Said { .. }) && Some(**id) != self.joined
        });
        let stream = *open.expect("the plugin has no stream of the server").0;
        self.stream_says(stream, bytes);
    }

    /// The connection to the stand-in ends.
    pub fn stand_in_leaves(&mut self) {
        if let Some(stream) = self.joined.take().and_then(|id| self.streams.get_mut(&id)) {
            stream.over = Some(None);
        }
        self.settle();
    }

    /// What comes of the next thing that is typed. The program doesn't get it, unless it is `Read`.
    pub fn next_typed(&mut self, typed: Typed) {
        self.next_typed.push_back(typed);
    }

    /// A stand-in hears a message of its server or its screen. Gives its number.
    pub fn message(&mut self, from: Side, json: &serde_json::Value) -> u64 {
        self.count += 1;
        let tail = json.to_string();
        let happened = Happened::Message {
            from,
            message: self.count,
            id: json.get("id").map(ToString::to_string),
            method: json["method"].as_str().map(str::to_owned),
            size: tail.len() as u64,
            short: false,
        };
        self.happened(happened, tail.as_bytes());
        self.count
    }

    /// A screen connects with the stand-in, in the place of the last one. Gives its number.
    pub fn screen_connects(&mut self) -> u64 {
        self.count += 1;
        self.screen_is = Some(self.count);
        self.happened(Happened::Connected { conn: self.count, pid: 4243 }, &[]);
        self.count
    }

    /// The main process follows the stand-in, or follows it again. Gives its number.
    pub fn main_joins(&mut self) -> u64 {
        self.count += 1;
        self.main_is = Some(self.count);
        self.happened(Happened::Joined { conn: self.count }, &[]);
        self.count
    }

    fn connection(&self, side: Side) -> Option<u64> {
        match side {
            Side::Screen => self.screen_is,
            Side::Main => self.main_is,
            Side::Server => None,
        }
    }

    /// Something else that a stand-in hears of.
    pub fn happened(&mut self, happened: Happened, tail: &[u8]) {
        self.event(Event::StandIn(happened), tail);
    }

    // ---------------------------------------------------------------------------- a look at it

    pub fn item(&self, id: &str) -> Option<&What> {
        self.items.iter().find(|(of, _)| of == id).map(|(_, what)| what)
    }

    /// All that was typed, as text.
    pub fn all_typed(&self) -> String {
        self.typed.iter().map(Typing::text).collect()
    }

    // ---------------------------------------------------------------------------- the machine

    fn tell(&mut self, event: Event) {
        self.todo.push_back((event, Vec::new()));
    }

    fn reply(&mut self, to: u64, reply: Reply) {
        self.reply_with(to, reply, Vec::new());
    }

    fn reply_with(&mut self, to: u64, reply: Reply, tail: Vec<u8>) {
        self.todo.push_back((Event::Reply { to, reply }, tail));
    }

    fn fail(&mut self, to: u64, error: Error, words: &str) {
        self.reply(to, Reply::Failed { error, words: words.to_owned() });
    }

    fn send_screen(&mut self) {
        let mut screen = self.screen.clone();
        screen.rows.retain(|at, row| *at < screen.lines && *row != Row::default());
        self.screen.rows = screen.rows.clone();
        self.screen.picture += 1;
        self.screen.printed += 1;
        (screen.picture, screen.printed) = (self.screen.picture, self.screen.printed);
        let empty = self.sent.keys().filter(|at| !screen.rows.contains_key(at));
        let mut changed: BTreeMap<_, _> = empty.map(|at| (*at, Row::default())).collect();
        let new = screen.rows.iter().filter(|(at, row)| self.sent.get(at) != Some(row));
        changed.extend(new.map(|(at, row)| (*at, row.clone())));
        self.sent = std::mem::replace(&mut screen.rows, changed);
        if self.program.front.is_some() {
            self.tell(Event::Screen(screen));
        }
    }

    /// Goes on until nobody has anything to say.
    fn settle(&mut self) {
        for _ in 0..CIRCLE {
            let next = self.todo.pop_front().or_else(|| self.next_piece());
            let Some((event, tail)) = next else { return };
            let Some(native) = &mut self.native else { return };
            let message = api::pack(&event, &tail).expect("an event is JSON");
            let requests = native.handle(&message);
            self.take(requests);
        }
        panic!("the plugin and kr talk without an end:\n{self:?}");
    }

    /// What a stream has is taken from it only as it is handed over, so whoever gives up a request
    /// loses nothing.
    fn next_piece(&mut self) -> Option<(Event, Vec<u8>)> {
        let files = &self.files;
        let (to, reply, tail) =
            self.streams.values_mut().find_map(|stream| stream.answer(files))?;
        Some((Event::Reply { to, reply }, tail))
    }

    fn take(&mut self, requests: Vec<Vec<u8>>) {
        for message in requests {
            let (Request { id, want }, tail) = api::unpack(&message).expect("a request is JSON");
            let tail = tail.to_vec();
            if !matches!(want, Want::Sleep { .. } | Want::Next { .. } | Want::Cancel { .. }) {
                self.wants.push(want.clone());
            }
            self.answer_to(id, want, tail);
        }
    }

    fn answer_to(&mut self, id: u64, want: Want, tail: Vec<u8>) {
        match want {
            Want::Put { item, what, only_new, .. } => {
                let old = self.items.iter().position(|(of, _)| *of == item);
                match old {
                    Some(at) if !only_new => self.items[at].1 = what,
                    Some(_) => {}
                    None => self.items.push((item, what)),
                }
                self.reply(id, if old.is_none() { Reply::Yes } else { Reply::No });
            }
            Want::Written { start } => {
                let wrote = |(id, what): &(String, What)| match what {
                    What::Wrote { text, .. } if id.starts_with(&start) => {
                        Some((id.clone(), text.clone()))
                    }
                    _ => None,
                };
                let items = self.items.iter().filter_map(wrote).collect();
                self.reply(id, Reply::Written { items });
            }
            Want::Show(show) => {
                merge(&mut self.shows, show);
                self.reply(id, Reply::Done);
            }
            Want::Did { person, how } => {
                assert!(self.wished.contains_key(&person), "nobody wished {person}");
                let twice = self.did.insert(person, how);
                assert!(twice.is_none(), "the plugin answered wish {person} twice: {twice:?}");
                self.reply(id, Reply::Done);
            }
            Want::Has { person } => {
                self.has.push(person);
                self.reply(id, Reply::Done);
            }
            Want::Wait { item, message, .. } => {
                self.waits_from_now(&item);
                self.stands(Waits { item, stands: Stands::Waits, message });
                self.reply(id, Reply::Done);
            }
            Want::Sending { item } => self.stands_so(id, &item, Stands::Sent),
            Want::Hold { item } => self.stands_so(id, &item, Stands::Held),
            Want::Took { item } => {
                let at = self.waits.iter().position(|one| one.item == item);
                if let Some(at) = at {
                    let said = self.waits.remove(at).message.said;
                    self.items.retain(|(of, _)| *of != item);
                    self.items.push((item, What::Said(said)));
                }
                self.reply(id, if at.is_some() { Reply::Yes } else { Reply::No });
            }
            Want::Forget { item } => {
                self.waits.retain(|one| one.item != item);
                self.reply(id, Reply::Done);
            }
            Want::Ask(ask) => {
                let over = self.answered.iter().map(|(of, _)| of);
                let over = over.chain(self.unasked.iter().map(|(of, _)| of));
                let again = over.filter(|of| **of == ask.id).count();
                assert_eq!(again, 0, "the question {} was over", ask.id);
                match self.asks.iter_mut().find(|open| open.id == ask.id) {
                    Some(open) => *open = ask,
                    None => self.asks.push(ask),
                }
                self.reply(id, Reply::Done);
            }
            Want::Unask { ask, how } => {
                self.close_ask(&ask);
                self.unasked.push((ask, how));
                self.reply(id, Reply::Done);
            }
            Want::Answered { ask, how } => {
                assert!(self.answering.remove(&ask), "nobody has answered {ask}");
                if !matches!(how, Taken::Refused { over: false, .. }) {
                    self.close_ask(&ask);
                }
                self.answered.push((ask, how));
                self.reply(id, Reply::Done);
            }
            Want::Card { card } => {
                self.card = card;
                self.reply(id, Reply::Done);
            }
            Want::Keyboard { .. } => {
                assert!(!self.keyboard, "the plugin has the keyboard already");
                self.keyboard = true;
                self.reply(id, Reply::Yes);
            }
            Want::LetGo => {
                self.keyboard = false;
                self.reply(id, Reply::Done);
            }
            Want::Type(how) => {
                let typed = self.types(&how, tail);
                self.reply(id, Reply::Typed(typed));
            }
            Want::Print { hook } => {
                assert!(
                    tail.is_empty() || self.may_print.contains(&hook),
                    "words for {hook}, and no person has answered its question"
                );
                let waits = self.hooks.iter().position(|(one, _)| one.id == hook);
                if let Some(at) = waits {
                    self.hooks.remove(at);
                    self.printed.push((hook.clone(), tail));
                }
                self.reply(id, Reply::Done);
                self.tell(Event::HookOver { hook, printed: Some(waits.is_some()) });
            }
            Want::PassOn { hook } => {
                self.hooks.retain(|(one, _)| one.id != hook);
                self.passed_on.push(hook);
                self.reply(id, Reply::Done);
            }
            Want::Reopens { with } => {
                self.reopens = with;
                self.reply(id, Reply::Done);
            }
            Want::AtPrompt { with } => {
                if let Some(AtPrompt { person, .. }) = &with {
                    assert!(self.wished.contains_key(person), "nobody wished {person}");
                }
                self.at_prompt = with;
                self.reply(id, Reply::Done);
            }
            Want::Save { format } => {
                assert!(tail.len() <= 1 << 20, "at most 1 MiB is kept, not {}", tail.len());
                self.saved = Some((format, tail));
                self.reply(id, Reply::Done);
            }
            Want::Keep { name, value } => {
                match value {
                    Some(value) => self.kept.insert(name, value),
                    None => self.kept.remove(&name),
                };
                self.reply(id, Reply::Done);
            }
            Want::Kept { name } => {
                let value = self.kept.get(&name).cloned();
                self.reply(id, Reply::Kept { value });
            }
            Want::Read { path, from, most } => match self.files.get(&path) {
                Some(bytes) => {
                    let from = bytes.len().min(from as usize);
                    let end = bytes.len().min(from + most.min(MOST) as usize);
                    let (part, size) = (bytes[from..end].to_vec(), bytes.len() as u64);
                    self.reply_with(id, Reply::Bytes { size }, part);
                }
                None => self.fail(id, Error::NotFound, "no such file"),
            },
            Want::Follow { path, from, .. } => {
                let from = From::File { path, at: from };
                self.open(id, 0, Stream { from, over: None, next: None });
            }
            Want::LineBefore { path, at, lines } => match self.files.get(&path) {
                Some(bytes) => {
                    let before = &bytes[..bytes.len().min(at as usize)];
                    // Its own end isn't one that is before it.
                    let before = before.strip_suffix(b"\n").unwrap_or(before);
                    let ends = before.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n');
                    let end = ends.map(|(end, _)| end as u64 + 1).nth(lines.max(1) as usize - 1);
                    self.reply(id, Reply::Place { at: end.unwrap_or(0) });
                }
                None => self.fail(id, Error::NotFound, "no such file"),
            },
            Want::Look { path } => {
                let file = self.look(&path);
                self.reply(id, Reply::File { file });
            }
            Want::List { path } => {
                let start = format!("{}/", path.trim_end_matches('/'));
                let below = self.files.keys().filter_map(|file| file.strip_prefix(&start));
                let mut names: Vec<_> = below.filter_map(|rest| rest.split('/').next()).collect();
                names.dedup();
                let paths: Vec<_> = names.iter().map(|name| format!("{start}{name}")).collect();
                match paths.is_empty() {
                    true => self.fail(id, Error::NotFound, "no such folder"),
                    false => {
                        let files = paths.iter().filter_map(|path| self.look(path)).collect();
                        self.reply(id, Reply::Files { files });
                    }
                }
            }
            Want::Write { name } => {
                self.written.insert(name, tail);
                self.reply(id, Reply::Done);
            }
            Want::Remove { name } => {
                self.written.remove(&name);
                self.reply(id, Reply::Done);
            }
            Want::Made(made) => {
                self.made.push(made);
                self.reply(id, Reply::Done);
            }
            Want::Run(run) => {
                let (bytes, exit) = (self.on_run)(&run, &tail);
                self.open(id, 0, Stream::said(bytes, Some(Some(exit))));
            }
            Want::Process { pid } => {
                let process = self.processes.get(&pid).cloned();
                self.reply(id, Reply::Process { process });
            }
            Want::Links { text } => {
                self.links.push(text);
                self.reply(id, Reply::Done);
            }
            Want::Http(Http { on, .. }) | Want::HttpStream(Http { on, .. })
                if self.over(&on).is_some() =>
            {
                self.fail(id, Error::NotSent, "what this was for is over");
            }
            Want::Http(http) => match (self.on_http)(&http, &tail) {
                Some(Response { status, headers, body }) => {
                    self.reply_with(id, Reply::Http { status, headers }, body);
                }
                None => self.fail(id, Error::NotSent, "nobody listens there"),
            },
            Want::HttpStream(http) => match (self.on_http)(&http, &tail) {
                Some(Response { status, body, .. }) => {
                    self.open(id, status, Stream::said(body, None));
                }
                None => self.fail(id, Error::NotSent, "nobody listens there"),
            },
            Want::Join => {
                let stream = self.open(id, 0, Stream::said(Vec::new(), None));
                self.joined = Some(stream);
            }
            Want::Next { of, most, lines, now } => match self.streams.get_mut(&of) {
                Some(stream) => {
                    assert!(stream.next.is_none(), "one Next at a time for each stream");
                    stream.next = Some(Next { id, most, lines, now });
                }
                None => self.fail(id, Error::Gone, "that stream isn't open"),
            },
            Want::Tell { on, .. } if self.over(&on).is_some() => {
                self.fail(id, Error::NotSent, "what this was for is over");
            }
            Want::Tell { to, .. } => match self.streams.contains_key(&to) {
                true => {
                    self.told.push(tail);
                    self.reply(id, Reply::Done);
                }
                false => self.fail(id, Error::Gone, "that stream isn't open"),
            },
            Want::Close { of } => {
                self.streams.remove(&of);
                self.joined.take_if(|joined| *joined == of);
                self.reply(id, Reply::Done);
            }
            Want::Sleep { ms } => {
                self.alarms.push((Instant::now() + Duration::from_millis(ms.into()), id));
            }
            Want::Cancel { id } => {
                self.alarms.retain(|(_, of)| *of != id);
                for stream in self.streams.values_mut() {
                    stream.next.take_if(|next| next.id == id);
                }
                self.todo.retain(|(event, _)| {
                    !matches!(event, Event::Reply { to, reply } if *to == id
                        // What was opened by then stays open, and only its owner closes it.
                        && !matches!(reply, Reply::Stream { .. }))
                });
            }
            Want::StandIn(
                Act::Send { to, conn: Some(conn) } | Act::Pass { to, conn: Some(conn), .. },
            ) if self.connection(to) != Some(conn) => {
                self.fail(id, Error::Gone, "that connection has ended");
            }
            Want::StandIn(act) => {
                self.acts.push((act, tail));
                self.reply(id, Reply::Done);
            }
            Want::Unknown => self.fail(id, Error::NotAllowed, "kr doesn't know that"),
        }
    }

    fn open(&mut self, id: u64, status: u16, stream: Stream) -> u64 {
        self.count += 1;
        let number = self.count;
        self.streams.insert(number, stream);
        self.reply(id, Reply::Stream { stream: number, status });
        number
    }

    fn close_ask(&mut self, ask: &str) {
        let open = self.asks.iter().position(|one| one.id == ask);
        self.asks.remove(open.unwrap_or_else(|| panic!("the question {ask} isn't open")));
    }

    fn stands(&mut self, new: Waits) {
        match self.waits.iter_mut().find(|one| one.item == new.item) {
            Some(old) => *old = new,
            None => self.waits.push(new),
        }
    }

    fn stands_so(&mut self, id: u64, item: &str, stands: Stands) {
        match self.waits.iter_mut().find(|one| one.item == item) {
            Some(one) => {
                one.stands = stands;
                self.reply(id, Reply::Done);
            }
            None => self.fail(id, Error::NotFound, "no such message waits"),
        }
    }

    fn waits_from_now(&mut self, item: &str) {
        self.count += 1;
        self.waited.insert(item.to_owned(), self.count);
    }

    /// Whether what something is done for has ended, and by what.
    fn over(&self, on: &On) -> Option<Not> {
        let (since, lasts) = match on {
            On::Nobody => return None,
            On::Person { person } => {
                let wished = self.wished.get(person);
                let wished = wished.unwrap_or_else(|| panic!("nobody wished {person}"));
                (*person, wished.elapsed() < LONGEST && !self.did.contains_key(person))
            }
            On::Message { item } => {
                let one = self.waits.iter().find(|one| one.item == *item);
                if one.is_some_and(|one| one.stands == Stands::Held) {
                    return Some(Not::Stopped);
                }
                (self.waited.get(item).copied().unwrap_or_default(), one.is_some())
            }
            // A Stop takes the program's question away, and its hook says so.
            On::Answer { ask } => (self.stopped, self.answering.contains(ask)),
            // The number of the last Stop is that of its wish.
            On::Stop => {
                let since = self.wished.keys().any(|wish| *wish > self.stopped);
                (self.stopped, self.stopped > 0 && !since && self.stopped_at == self.desk.keys)
            }
        };
        if since < self.stopped { Some(Not::Stopped) } else { (!lasts).then_some(Not::Late) }
    }

    fn look(&self, path: &str) -> Option<FileInfo> {
        let path = path.trim_end_matches('/');
        let file = self.files.get(path);
        let below = format!("{path}/");
        let folder = file.is_none() && self.files.keys().any(|one| one.starts_with(&below));
        (file.is_some() || folder).then(|| FileInfo {
            name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            path: path.to_owned(),
            size: file.map_or(0, |file| file.len() as u64),
            changed: now(),
            folder,
        })
    }

    fn types(&mut self, how: &Type, tail: Vec<u8>) -> Typed {
        let words = String::from_utf8_lossy(&tail);
        let Only { rows, picture, printed, .. } = &how.only;
        assert!(how.on != On::Nobody, "nobody wanted {words:?} typed: say what it is `on`");
        assert!(
            !rows.is_empty() || picture.is_some() || printed.is_some(),
            "{words:?} would be typed without a look at the screen: say it in `only`"
        );
        assert!(
            how.on != On::Stop || !how.words && !words.contains(['\r', '\n']),
            "{words:?} isn't a key that stops something"
        );
        if let On::Message { item } = &how.on {
            let waits = |one: &Waits| one.item == *item && one.stands == Stands::Waits;
            assert!(
                !words.contains('\r') || !self.waits.iter().any(waits),
                "Enter for {item} before `sending` was done: a crash now would send it twice"
            );
        }
        if let Some(why) = self.may_not(how) {
            return Typed::No { why };
        }
        let typed = self.next_typed.pop_front().unwrap_or(Typed::Read);
        if typed != Typed::Read {
            return typed;
        }
        let lines = tail.iter().filter(|byte| **byte == b'\n').count();
        let bytes = match how.words && lines > 0 && self.screen.paste {
            true => [b"\x1b[200~".as_slice(), &tail, b"\x1b[201~"].concat(),
            false => tail,
        };
        let before = format!("{:?}", self.screen);
        (self.on_type)(&mut self.screen, &bytes);
        self.typed.push(Typing { bytes, on: how.on.clone() });
        if before != format!("{:?}", self.screen) {
            self.send_screen();
        }
        typed
    }

    /// Why nothing may be typed now.
    fn may_not(&self, how: &Type) -> Option<Not> {
        let Only { rows, cursor, picture, printed, desk, reads } = &how.only;
        let screen = &self.screen;
        let row = |at: &u16| screen.rows.get(at).map_or("", |row| row.text.as_str());
        let same = rows.iter().all(|(at, text)| row(at) == text)
            && cursor.is_none_or(|cursor| cursor == screen.cursor)
            && picture.is_none_or(|picture| picture == screen.picture)
            && printed.is_none_or(|printed| printed == screen.printed);
        if self.program.front.is_none() {
            Some(Not::Gone)
        } else if let Some(why) = self.over(&how.on) {
            Some(why)
        } else if !same {
            Some(Not::Screen)
        } else if desk.is_some_and(|desk| desk != self.desk.keys) {
            Some(Not::Desk)
        } else if reads.is_some() && *reads != screen.reads {
            Some(Not::Reads)
        } else {
            None
        }
    }
}

/// What a phone and the program show, for a test that fails.
impl std::fmt::Debug for Kr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "conversation:")?;
        for (id, what) in &self.items {
            writeln!(f, "  {id}: {what:?}")?;
        }
        writeln!(f, "waits: {:?}\nasks: {:?}\nshows: {:?}", self.waits, self.asks, self.shows)?;
        writeln!(f, "typed: {:?}\nscreen:", self.all_typed())?;
        for (at, row) in &self.screen.rows {
            writeln!(f, "  {at:2} {}", row.text)?;
        }
        write!(f, "interface: {INTERFACE}")
    }
}

fn row(text: &str) -> Row {
    Row { text: text.trim_end().to_owned(), ..Row::default() }
}

fn merge(all: &mut Show, new: Show) {
    let Show { state, line, commands, can_queue, takes_files, screen, ready } = new;
    all.state = state.or(all.state.take());
    all.line = line.or(all.line.take());
    all.commands = commands.or(all.commands.take());
    all.can_queue = can_queue.or(all.can_queue);
    all.takes_files = takes_files.or(all.takes_files);
    all.screen = screen.or(all.screen.take());
    all.ready = ready.or(all.ready);
}

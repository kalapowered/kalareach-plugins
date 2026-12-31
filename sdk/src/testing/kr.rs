// SPDX-License-Identifier: Apache-2.0

//! `kr` as a test has it: one session with one program in it, a person with a phone, and nothing
//! real behind them. It keeps what a phone would show, answers each request as `kr` does, and fails
//! the test when the plugin does what `kr` doesn't allow.

use super::cut;
use super::streams::{From, MOST, Next, Stream};
use crate::api::manifest::Manifest;
use crate::api::stand_in::{Act, Happened, Side, StandIn};
use crate::api::talk::{Answer, Ask, Said, What, Why};
use crate::api::{
    self, AtPrompt, Card, Desk, Did, Error, Event, FileInfo, Hook, Host, Http, INTERFACE, Made,
    Not, On, Only, Os, Over, Parcel, Phones, Process, Program, Reopens, Reply, Request, Role, Row,
    Run, Screen, Show, Stands, Start, Taken, Type, Typed, Waits, Want, Wish,
};
use crate::http::Response;
use crate::native::Native;
use crate::plugin::Plugin;
use crate::time::{Duration, Instant, now};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const HOME: &str = "/home/me";
const OWN: &str = "/home/me/.kalareach/plugin-files/this";
/// So many messages without a rest are a plugin that goes round in circles.
const CIRCLE: usize = 100_000;
/// So long a plugin has to say that it is on a Stop.
const KEY: Duration = Duration::from_millis(300);
/// So long the questions of the last instance stay without a word of the next one.
const ASKS: Duration = Duration::from_secs(10);
/// So long an answer lets the plugin do something.
const ANSWER: Duration = Duration::from_secs(14);
/// Words of the program's that are older only stand in the conversation.
const NOTIFIES: Duration = Duration::from_secs(600);
/// So long words wait for a program that is slow to start and hasn't said that it is ready.
const READY: Duration = Duration::from_secs(20);
/// A message that is taken sooner never shows as one that waits.
const SEEN: Duration = Duration::from_millis(300);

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

type Draws = Box<dyn FnOnce(&mut Screen)>;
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
    /// How often a moment has come that the plugin waited for. A computer on battery feels each one,
    /// so there should be few while the program rests.
    pub woken: u64,
    /// The buttons in the order in which a phone has them that was open all the time: it leaves each
    /// one where it is, and puts what comes later behind them.
    pub placed: Vec<String>,
    count: u64,

    /// What this `kr` can do, for the next start. An older one has fewer of these.
    pub can: Vec<String>,

    // What phones show.
    /// The conversation, in order.
    pub items: Vec<(String, What)>,
    /// The words that phones were notified of.
    pub notified: Vec<String>,
    /// All parts of the session as they are now.
    pub shows: Show,
    /// The questions that are open.
    pub asks: Vec<Ask>,
    /// How each question ended: with a phone's answer, or without.
    pub answered: Vec<(String, Taken)>,
    pub unasked: Vec<(String, Over)>,
    pub card: Option<Card>,
    card_rows: Vec<String>,
    /// The card that has had its answer, as it was then.
    card_answered: Option<String>,
    pub waits: Vec<Waits>,
    pub reopens: Option<Reopens>,
    pub at_prompt: Option<AtPrompt>,
    /// The wishes that the plugin said it is on.
    pub has: Vec<u64>,
    did: HashMap<u64, Did>,

    // The program and its computer.
    pub typed: Vec<Typing>,
    /// Paths and what is in each file, also what the plugin wrote into its own folder. Folders are
    /// there as far as a file is below them.
    pub files: BTreeMap<String, Vec<u8>>,
    /// What hooks printed, and those that were another instance's.
    pub printed: Vec<(String, Vec<u8>)>,
    pub passed_on: Vec<String>,
    /// What each turn may have made.
    pub made: Vec<Made>,
    /// The files that `kr` finds for each turn that is read back.
    pub made_files: Vec<String>,
    /// What went to the stand-in, or what a stand-in did.
    pub told: Vec<Vec<u8>>,
    pub acts: Vec<(Act, Vec<u8>)>,
    pub saved: Option<(u32, Vec<u8>)>,
    /// Other processes that live.
    pub processes: BTreeMap<u32, Process>,
    /// All texts that may name web pages on this computer.
    pub links: Vec<String>,
    /// Paths that the plugin wanted to look at, and that `kr` keeps from it: `[allow]` in the
    /// manifest doesn't name them.
    pub refused: Vec<String>,
    /// Everything that was asked for, for what has no field here.
    pub wants: Vec<Want>,

    manifest: Manifest,

    screen: Screen,
    /// The rows that the plugin has.
    sent: BTreeMap<u16, Row>,
    desk: Desk,
    keyboard: bool,
    /// The number of the last Stop. Later wishes have higher ones.
    stopped: u64,
    /// How often somebody had typed by that Stop.
    stopped_at: u64,
    /// The last Stop and when `kr` presses the key for it, and those for which it has.
    key_by: Option<(u64, Instant)>,
    pressed: Vec<u64>,
    config: BTreeMap<String, String>,
    /// Words for a program that isn't ready, and until when they wait for that.
    early_words: Vec<(u64, Instant, Event)>,
    /// Until when the phone waits.
    wished: HashMap<u64, Instant>,
    /// The wishes for which `kr` has answered by itself.
    given_up: HashSet<u64>,
    /// When each message began to wait, counted like the last Stop.
    waited: HashMap<String, u64>,
    /// Those of other processes.
    others: HashSet<String>,
    /// Questions of the last instance that this one hasn't asked again, until when they stay, and the
    /// answers that they got meanwhile.
    asked_before: HashSet<String>,
    /// The request that asked each question last.
    asked: HashMap<String, u64>,
    asks_end: Option<Instant>,
    early: Vec<(String, Answer)>,
    /// From when on phones have a row for it.
    seen: HashMap<String, Instant>,
    /// The questions whose answer the plugin has, and has said nothing about.
    answering: HashMap<String, (u64, Instant)>,
    /// The hooks that may print words, because a person has answered.
    streams: BTreeMap<u64, Stream>,
    joined: Option<u64>,
    /// The plain program runs in the place of its stand-in.
    plainly: bool,
    /// Messages that can't be passed on any more.
    forgotten: Vec<u64>,
    /// The stand-in has said how to go on by hand, so it can't become the plain program any more.
    later: bool,
    /// The requests that started its server and its screen last.
    serve_is: u64,
    draw_is: u64,
    /// The connections of a stand-in.
    screen_is: Option<u64>,
    main_is: Option<u64>,
    /// Those that wait, with what the program gave them.
    hooks: Vec<(Hook, Vec<u8>)>,
    next_typed: VecDeque<Typed>,
    before_typed: Option<Draws>,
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
        screen: format!("/home/me/.kalareach/run/{name}/1.screen"),
        proxy: Some("http://127.0.0.1:4711".to_owned()),
        group: 4242,
    }
}

/// The manifest, as `kr` reads it.
fn read(plugin: &Plugin) -> Manifest {
    let manifest = toml::from_str(plugin.manifest);
    let manifest: Manifest = manifest.unwrap_or_else(|why| panic!("the manifest: {why}"));
    assert_eq!(manifest.version, 2, "the manifest: `kr` reads version 2");
    let runs = manifest.interface == Some(INTERFACE);
    assert!(runs, "the manifest: `kr` never runs the code without `interface = {INTERFACE}`");
    manifest
}

impl Kr {
    /// The plugin runs in the terminal in the place of its program.
    pub fn in_place(plugin: Plugin, mut stand_in: StandIn) -> Kr {
        let mut kr = Kr::new(plugin, program("a stand-in"));
        let rules = kr.manifest.stand_in.as_ref();
        let rules = rules.expect("the manifest has no [stand_in], so `kr` never stands in for it");
        for name in stand_in.env.keys() {
            assert!(rules.env.contains(name), "the manifest has no {name} in `env` of [stand_in]");
        }
        stand_in.proxy = stand_in.proxy.filter(|_| rules.proxy);
        kr.stand_in = Some(stand_in);
        kr
    }

    /// The plugin follows this program from now on. The clock stands at the start of a test's time.
    ///
    /// # Panics
    /// If `kr` couldn't read the manifest, or wouldn't run the code for what it says.
    pub fn new(plugin: Plugin, program: Program) -> Kr {
        let manifest = read(&plugin);
        // As it is where the person has moved nothing.
        let folder = |(variable, folder): (&String, &String)| {
            let below = folder.strip_prefix("~/").map(|below| format!("{HOME}/{below}"));
            (variable.clone(), below.unwrap_or_else(|| folder.clone()))
        };
        let config = manifest.allow.config.iter().map(folder).collect();
        let native = Native::in_a_test(plugin);
        let screen = Screen { cols: 80, lines: 24, cursor_shown: true, ..Screen::default() };
        let mut kr = Kr {
            plugin,
            native: Some(native),
            program,
            stand_in: None,
            todo: VecDeque::new(),
            alarms: Vec::new(),
            woken: 0,
            placed: Vec::new(),
            count: 0,
            can: vec![api::NOTIFY.to_owned()],
            items: Vec::new(),
            notified: Vec::new(),
            shows: Show::default(),
            asks: Vec::new(),
            answered: Vec::new(),
            unasked: Vec::new(),
            card: None,
            card_rows: Vec::new(),
            card_answered: None,
            waits: Vec::new(),
            reopens: None,
            at_prompt: None,
            has: Vec::new(),
            did: HashMap::new(),
            typed: Vec::new(),
            files: BTreeMap::new(),
            printed: Vec::new(),
            passed_on: Vec::new(),
            made: Vec::new(),
            made_files: Vec::new(),
            told: Vec::new(),
            acts: Vec::new(),
            saved: None,
            processes: BTreeMap::new(),
            links: Vec::new(),
            refused: Vec::new(),
            wants: Vec::new(),
            manifest,
            screen,
            sent: BTreeMap::new(),
            desk: Desk { window: true, ..Desk::default() },
            keyboard: false,
            stopped: 0,
            stopped_at: 0,
            key_by: None,
            pressed: Vec::new(),
            config,
            early_words: Vec::new(),
            given_up: HashSet::new(),
            later: false,
            serve_is: 0,
            draw_is: 0,
            wished: HashMap::new(),
            waited: HashMap::new(),
            others: HashSet::new(),
            asked_before: HashSet::new(),
            asked: HashMap::new(),
            asks_end: None,
            early: Vec::new(),
            seen: HashMap::new(),
            answering: HashMap::new(),
            streams: BTreeMap::new(),
            joined: None,
            plainly: false,
            forgotten: Vec::new(),
            screen_is: None,
            main_is: None,
            hooks: Vec::new(),
            next_typed: VecDeque::new(),
            before_typed: None,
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

    /// The person has moved this folder of the program, which the manifest names in `[allow] config`.
    #[track_caller]
    pub fn config(mut self, variable: &str, folder: &str) -> Kr {
        let named = self.manifest.allow.config.contains_key(variable);
        assert!(named, "the manifest has no {variable} in `config` of [allow]");
        self.config.insert(variable.to_owned(), folder.to_owned());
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
            root: format!("{HOME}/.kalareach"),
            program: format!("{HOME}/.kalareach/bin/kr"),
            home: HOME.to_owned(),
            uploads: format!("{HOME}/.kalareach/uploads"),
            own: OWN.to_owned(),
            config: self.config.clone(),
            off: false,
        };
        let role = match &self.stand_in {
            Some(stand_in) => Role::StandIn(stand_in.clone()),
            None => Role::Program(program),
        };
        let start = Start { host, role, can: self.can.clone() };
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

    /// The plugin ends, as it does when `kr` is updated, and another instance goes on. Its questions
    /// stay on the phones for ten seconds more, and longer if they are asked again by then.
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
        let open = self.wished.keys().filter(|id| self.waits_for(**id));
        for id in open.copied().collect::<Vec<_>>() {
            let text = "KalaReach was updated in that moment. Try again.".to_owned();
            self.did.insert(id, Did::No { why: Why::NotNow, text });
            self.given_up.insert(id);
        }
        self.early_words.clear();
        self.answering.clear();
        self.asked_before = self.asks.iter().map(|ask| ask.id.clone()).collect();
        self.asks_end = (!self.asks.is_empty()).then(|| Instant::now() + ASKS);
        self.begin();
        for (hook, event) in self.hooks.clone() {
            self.event(Event::Hook(hook), &event);
        }
    }

    /// The same after some time without `kr`, in which the hooks that waited have ended.
    pub fn restart_without_hooks(&mut self) {
        self.hooks.clear();
        self.restart();
    }

    // ---------------------------------------------------------------------------- what happens

    /// All of this arrives in one go, before the plugin has said a word to any of it. An answer is
    /// one to what is asked now, whatever its `of` says.
    pub fn at_once(&mut self, mut events: Vec<Event>) {
        for event in &mut events {
            if let Event::Answer { ask, of, .. } = event {
                *of = self.asked[ask];
                self.answering.insert(ask.clone(), (self.count, Instant::now()));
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

    /// The program draws this, from the top left on. All other rows are empty, and the cursor stays
    /// where it was: [`Kr::change`] moves it.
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
        while let Some(at) = self.next_moment().filter(|at| *at <= end) {
            super::pass_to(at);
            let due = |(_, by): &mut (u64, Instant)| *by <= at;
            if let Some((stop, _)) = self.key_by.take_if(due) {
                self.press_stop(stop);
            }
            self.words_for_a_ready_one();
            let late = self.wished.iter().filter(|(id, by)| **by <= at && self.waits_for(**id));
            for id in late.map(|(id, _)| *id).collect::<Vec<_>>() {
                let text = "That may not have worked.".to_owned();
                self.did.insert(id, Did::Unsure { text });
                self.given_up.insert(id);
            }
            if self.asks_end.take_if(|end| *end <= at).is_some() {
                self.early.clear();
                for ask in std::mem::take(&mut self.asked_before) {
                    self.answering.remove(&ask);
                    self.close_ask(&ask);
                    self.unasked.push((ask, Over::Gone));
                }
            }
            let alarm = self.alarms.iter().copied().filter(|(by, _)| *by <= at).min();
            if let Some((_, id)) = alarm {
                self.alarms.retain(|(_, of)| *of != id);
                self.woken += 1;
                self.reply(id, Reply::Done);
            }
            self.settle();
        }
        super::pass_to(end);
        self.settle();
    }

    /// How many files `kr` looks at again and again, because the plugin waits for more in them.
    pub fn watched_files(&self) -> usize {
        let waits = |stream: &&Stream| {
            matches!(stream.from, From::File { .. }) && stream.next.is_some_and(|next| !next.now)
        };
        self.streams.values().filter(waits).count()
    }

    /// When something happens next that only waits for its time.
    fn next_moment(&self) -> Option<Instant> {
        let alarms = self.alarms.iter().map(|(at, _)| *at);
        let wishes = self.wished.iter().filter(|(id, _)| self.waits_for(**id)).map(|(_, by)| *by);
        let early = self.early_words.iter().map(|(_, until, _)| *until);
        let once = self.key_by.map(|(_, by)| by).into_iter().chain(self.asks_end);
        alarms.chain(wishes).chain(early).chain(once).min()
    }

    /// Nobody has said yet what came of this wish.
    fn waits_for(&self, wish: u64) -> bool {
        !self.did.contains_key(&wish)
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

    /// The words that came before the program was ready.
    fn words_for_a_ready_one(&mut self) {
        let now = Instant::now();
        for (id, until, event) in std::mem::take(&mut self.early_words) {
            let text = if id < self.stopped {
                "It was stopped before it took this."
            } else if self.is_ready() {
                self.tell(event);
                continue;
            } else if until <= now {
                "It is still starting. Send this again in a moment."
            } else {
                self.early_words.push((id, until, event));
                continue;
            };
            self.did.insert(id, Did::No { why: Why::NotNow, text: text.to_owned() });
            self.given_up.insert(id);
        }
    }

    fn is_ready(&self) -> bool {
        self.shows.ready.unwrap_or(!self.manifest.program.slow)
    }

    /// The person wants this. The number is for [`Kr::did`]. Words wait as long as the program isn't
    /// ready: the manifest says that it is `slow`, and the plugin hasn't said [`Show::ready`].
    #[track_caller]
    pub fn wish(&mut self, wish: Wish) -> u64 {
        if let Wish::Keys { keys } = &wish {
            let takes = &self.manifest.screen.takes;
            let ours = matches!(&keys[..], [key] if takes.contains(key));
            assert!(ours, "`kr` types {keys:?} itself: they aren't in `takes` of [screen]");
        }
        self.count += 1;
        let id = self.count;
        // So long the phone waits.
        let time = Duration::from_secs(if matches!(wish, Wish::Run { .. }) { 5 } else { 40 });
        self.wished.insert(id, Instant::now() + time);
        let by = now() + time.as_millis() as u64;
        let words = matches!(wish, Wish::Say { .. } | Wish::SendHeld { .. });
        let event = Event::Person { id, by, wish };
        if words && !self.is_ready() {
            self.early_words.push((id, Instant::now() + READY, event));
        } else {
            self.event(event, &[]);
        }
        id
    }

    pub fn say(&mut self, text: &str) -> u64 {
        self.wish(Wish::Say { text: text.to_owned(), files: Vec::new(), now: false })
    }

    pub fn run(&mut self, button: &str, value: Option<&str>) -> u64 {
        self.wish(Wish::Run { button: button.to_owned(), value: value.map(str::to_owned) })
    }

    /// Stop: what waits is held, and what was asked for before isn't typed any more. If the plugin
    /// doesn't say within 300 ms that it is on it, `kr` presses the key: `stop` of `[screen]` in the
    /// manifest, or Ctrl+C.
    pub fn stop(&mut self) -> u64 {
        self.key_by = Some((self.count + 1, Instant::now() + KEY));
        self.stops()
    }

    /// A Stop that the plugin hears of only when `kr` has pressed the key already.
    pub fn stop_late(&mut self) -> u64 {
        self.press_stop(self.count + 1);
        self.stops()
    }

    fn press_stop(&mut self, stop: u64) {
        self.pressed.push(stop);
        self.given_up.insert(stop);
        self.did.entry(stop).or_insert(Did::Done);
        self.press_the_stop_key();
    }

    fn press_the_stop_key(&mut self) {
        let bytes = self.stop_key();
        if !bytes.is_empty() {
            self.press_bytes(bytes, On::Stop, &[]);
        }
    }

    /// Empty: no key stops it.
    fn stop_key(&self) -> Vec<u8> {
        let key = self.manifest.screen.stop.as_deref().unwrap_or("ctrl+c");
        if key.is_empty() {
            return Vec::new();
        }
        let bytes = crate::keys::bytes(key, self.screen.app_cursor);
        bytes.unwrap_or_else(|| panic!("`stop` of [screen]: {key} is no key"))
    }

    fn stops(&mut self) -> u64 {
        let mut any = false;
        for one in self.waits.iter_mut().filter(|one| one.stands == Stands::Waits) {
            one.stands = Stands::Held;
            any = true;
        }
        self.stopped = self.count + 1;
        self.stopped_at = self.desk.keys;
        self.at_prompt = None;
        if any {
            self.tell(Event::Waits { waits: self.waits.clone() });
        }
        self.wish(Wish::Stop)
    }

    /// A file in the plugin's own folder.
    pub fn own(&self, name: &str) -> Option<&[u8]> {
        self.files.get(&join(OWN, name)).map(Vec::as_slice)
    }

    /// What came of a wish, once the plugin has said it.
    pub fn did(&self, wish: u64) -> Option<&Did> {
        self.did.get(&wish)
    }

    /// The program ran a hook that waits for an answer. Its id is for [`Kr::print_of`].
    #[track_caller]
    pub fn hook(&mut self, name: &str, event: &serde_json::Value) -> String {
        self.hook_with(self.program.process.pid, now(), name, event, true)
    }

    /// The same for one that only tells.
    #[track_caller]
    pub fn hook_tells(&mut self, name: &str, event: &serde_json::Value) {
        self.hook_with(self.program.process.pid, now(), name, event, false);
    }

    /// The same from another process, which may be one of [`Kr::processes`]. It waits if the manifest
    /// says so.
    #[track_caller]
    pub fn hook_of(&mut self, pid: u32, name: &str, event: &serde_json::Value) -> String {
        let waits = self.waits_at(name);
        self.hook_with(pid, now(), name, event, waits)
    }

    /// A hook whose process began at `since`: it comes late from a busy computer, or asks again after
    /// `kr` was away. It waits if the manifest says so.
    #[track_caller]
    pub fn hook_since(&mut self, since: u64, name: &str, event: &serde_json::Value) -> String {
        let waits = self.waits_at(name);
        self.hook_with(self.program.process.pid, since, name, event, waits)
    }

    fn waits_at(&self, hook: &str) -> bool {
        let rules = self.manifest.hooks.as_ref();
        rules.is_some_and(|rules| rules.wait.iter().any(|one| one == hook))
    }

    #[track_caller]
    fn hook_with(
        &mut self,
        pid: u32,
        since: u64,
        name: &str,
        event: &serde_json::Value,
        waits: bool,
    ) -> String {
        let rules = self.manifest.hooks.as_ref();
        let rules = rules.expect("the manifest has no [hooks], so `kr` never tells of one");
        let named = rules.wait.iter().any(|one| one == name);
        assert_eq!(waits, named, "whether {name} waits for an answer is `wait` of [hooks]");
        self.count += 1;
        let id = format!("hook-{}", self.count);
        let (name, env) = (name.to_owned(), BTreeMap::new());
        let hook = Hook { id: id.clone(), name, pid, env, since, waits };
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
        assert!(seen.what.takes(&answer), "{answer:?} wasn't offered for {:?}", seen.what);
        if !self.asks.contains(seen) || self.answering.contains_key(&seen.id) {
            return false;
        }
        self.count += 1;
        self.answering.insert(seen.id.clone(), (self.count, Instant::now()));
        if self.asked_before.contains(&seen.id) {
            self.early.push((seen.id.clone(), answer));
            return true;
        }
        let of = self.asked[&seen.id];
        self.event(Event::Answer { ask: seen.id.clone(), of, answer }, &[]);
        true
    }

    /// The person presses a key of the card, and `kr` types it.
    #[track_caller]
    pub fn press(&mut self, key: &str) {
        let card = self.card.as_ref().expect("there is no card");
        assert!(card.keys.iter().any(|one| one == key), "{key} isn't on the card: {card:?}");
        let now = self.rows(&card.rows);
        assert_eq!(self.card_rows, now, "the rows of the card read differently now");
        let shown = format!("{now:?} {:?}", (&card.text, &card.says, &card.keys, &card.types));
        assert!(
            self.card_answered.as_ref() != Some(&shown),
            "{key} would answer it once more: all of the card reads as it did before the last key"
        );
        let keys = card.types.get(key).cloned().unwrap_or_else(|| vec![key.to_owned()]);
        let moves = keys.iter().all(|key| ["up", "down", "left", "right"].contains(&key.as_str()));
        self.card_answered = (!moves).then_some(shown);
        for key in keys {
            let bytes = crate::keys::bytes(&key, self.screen.app_cursor);
            let bytes = bytes.unwrap_or_else(|| panic!("{key} is no key"));
            self.press_bytes(bytes, On::Nobody, &[]);
        }
        self.settle();
    }

    /// What stands in these rows.
    fn rows(&self, rows: &[u16]) -> Vec<String> {
        let row = |at| self.screen.rows.get(at).map(|row| row.text.clone()).unwrap_or_default();
        rows.iter().map(row).collect()
    }

    /// Another instance of the plugin has taken up this message, and nobody else can do anything with
    /// it from now on.
    pub fn taken_elsewhere(&mut self, item: &str) {
        self.waits.retain(|one| one.item != item);
        self.others.insert(item.to_owned());
        self.event(Event::Waits { waits: self.waits.clone() }, &[]);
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

    /// The program has left, the shell is back and starts it again with the file of
    /// [`Kr::at_prompt`], which is returned. The screen is empty. What the new instance answers to the
    /// wish that it was for is in [`Kr::did`].
    ///
    /// # Panics
    /// If the plugin asked for no such thing.
    #[track_caller]
    pub fn starts_again(&mut self) -> Option<String> {
        self.event(Event::Ended, &[]);
        let AtPrompt { file, parcel: text, person } =
            self.at_prompt.take().expect("nothing is to start");
        assert!(self.waits_for(person), "nobody waits for {person} any more, so nothing starts");
        let now = Instant::now();
        self.native = Some(Native::in_a_test(self.plugin));
        super::pass_to(now);
        (self.keyboard, self.joined, self.saved) = (false, None, None);
        self.alarms.clear();
        self.todo.clear();
        self.streams.clear();
        self.screen.rows.clear();
        self.processes.remove(&self.program.process.pid);
        self.program.process.pid += 1;
        self.program.process.args.extend(file.clone());
        self.processes.insert(self.program.process.pid, self.program.process.clone());
        self.program.parcel = Some(Parcel { text, person });
        self.begin();
        self.program.parcel = None;
        file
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

    /// The stand-in fails, and the same process is the plain program from now on.
    pub fn plain_takes_over(&mut self) {
        self.plainly = true;
        self.stand_in_leaves();
    }

    /// The stand-in lets go of this message, as it does once it has too many.
    pub fn forgets(&mut self, message: u64) {
        self.forgotten.push(message);
    }

    /// What comes of the next thing that is typed. The program doesn't get it, unless it is `Read`.
    pub fn next_typed(&mut self, typed: Typed) {
        self.next_typed.push_back(typed);
    }

    /// What the program draws in the moment before the next keys go in, too late for the plugin to
    /// have seen it.
    pub fn before_typed(&mut self, draws: impl FnOnce(&mut Screen) + 'static) {
        self.before_typed = Some(Box::new(draws));
    }

    /// A stand-in hears a message of its server or its screen. Gives its number.
    #[track_caller]
    pub fn message(&mut self, from: Side, json: &serde_json::Value) -> u64 {
        self.count += 1;
        let tail = json.to_string();
        let of = self.connection(from);
        let happened = Happened::Message {
            from,
            of: of.unwrap_or_else(|| panic!("there is no {from:?}: start it, or let it connect")),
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

    /// The server or the screen ends by itself, with this code.
    pub fn side_ends(&mut self, side: Side, code: i32) {
        let of = if side == Side::Server { self.serve_is } else { self.draw_is };
        self.happened(Happened::Ended { side, of, code }, &[]);
    }

    fn connection(&self, side: Side) -> Option<u64> {
        match side {
            Side::Screen => self.screen_is,
            Side::Main => self.main_is,
            Side::Server => Some(self.serve_is).filter(|of| *of > 0),
        }
    }

    /// Something else that a stand-in hears of.
    pub fn happened(&mut self, happened: Happened, tail: &[u8]) {
        match happened {
            Happened::Disconnected => self.screen_is = None,
            Happened::Left => self.main_is = None,
            Happened::Ended { side: Side::Server, of, .. } if of == self.serve_is => {
                self.serve_is = 0;
            }
            _ => {}
        }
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

    /// The program draws the very same once more.
    pub fn draws_again(&mut self) {
        self.screen.printed += 1;
        if self.program.front.is_some() && self.manifest.screen.events {
            self.tell(Event::Screen(Screen { rows: BTreeMap::new(), ..self.screen.clone() }));
        }
        self.settle();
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
        if self.program.front.is_some() && self.manifest.screen.events {
            self.tell(Event::Screen(screen));
        }
    }

    fn place_buttons(&mut self) {
        let mut buttons: Vec<_> = self.shows.commands.iter().flatten().collect();
        buttons.sort_by_key(|button| button.order);
        for button in buttons {
            if !self.placed.contains(&button.id) {
                self.placed.push(button.id.clone());
            }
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
            Want::Notify { item, text, at } => {
                assert!(self.can.iter().any(|can| can == api::NOTIFY), "this kr can't notify");
                let known = |item: &String| self.items.iter().any(|(of, _)| of == item);
                if !item.as_ref().is_some_and(known) {
                    let new = at.is_none_or(|at| at + NOTIFIES.as_millis() as u64 >= now());
                    self.notified.extend(new.then(|| text.clone()));
                    let wrote = |item| (item, What::Wrote { text, writing: false });
                    self.items.extend(item.map(wrote));
                }
                self.reply(id, Reply::Done);
            }
            Want::Written { start } => {
                let wrote = |(id, what): &(String, What)| match what {
                    What::Wrote { text, .. }
                    | What::Note { text, .. }
                    | What::Said(Said { text, .. })
                        if id.starts_with(&start) =>
                    {
                        Some((id.clone(), text.clone()))
                    }
                    _ => None,
                };
                let items = self.items.iter().filter_map(wrote).collect();
                self.reply(id, Reply::Written { items });
            }
            Want::Show(show) => {
                merge(&mut self.shows, show);
                self.place_buttons();
                self.words_for_a_ready_one();
                self.reply(id, Reply::Done);
            }
            // The phone has heard something by then.
            Want::Did { person, .. } if self.given_up.contains(&person) => {
                self.reply(id, Reply::Done);
            }
            Want::Did { person, how } => {
                assert!(self.wished.contains_key(&person), "nobody wished {person}");
                let stop = self.key_by.take_if(|(stop, _)| *stop == person);
                if stop.is_some() && matches!(how, Did::Plain) {
                    self.press_the_stop_key();
                }
                let twice = self.did.insert(person, how);
                assert!(twice.is_none(), "the plugin answered wish {person} twice: {twice:?}");
                self.reply(id, Reply::Done);
            }
            Want::Has { person } => {
                self.has.push(person);
                let pressed = self.pressed.contains(&person);
                self.key_by.take_if(|(stop, _)| *stop == person);
                self.reply(id, if pressed { Reply::No } else { Reply::Yes });
            }
            Want::Wait { item, .. }
            | Want::Took { item }
            | Want::Hold { item }
            | Want::Forget { item, .. }
                if self.others.contains(&item) =>
            {
                self.fail(id, Error::NotAllowed, "it belongs to another process");
            }
            Want::Wait { item, message, .. } => {
                self.waits_from_now(&item);
                self.seen.entry(item.clone()).or_insert(Instant::now() + SEEN);
                self.stands(Waits { item, stands: Stands::Waits, message });
                self.reply(id, Reply::Done);
            }
            Want::Sending { item } => {
                let one = self.waits.iter_mut().find(|one| one.item == item);
                // Once: what is on its way may be there already.
                let one = one.filter(|one| one.stands == Stands::Waits);
                let sent = one.map(|one| one.stands = Stands::Sent).is_some();
                self.reply(id, if sent { Reply::Yes } else { Reply::No });
            }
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
            Want::Forget { item, text, bad } => {
                self.waits.retain(|one| one.item != item);
                if self.seen.remove(&item).is_some_and(|at| at <= Instant::now()) {
                    self.items.retain(|(of, _)| *of != item);
                    self.items.push((item, What::Note { text, bad }));
                }
                self.reply(id, Reply::Done);
            }
            Want::Ask(ask) => {
                let open = |how: &Taken| matches!(how, Taken::Refused { over: false, .. });
                let over = self.answered.iter().filter(|(_, how)| !open(how)).map(|(of, _)| of);
                let over = over.chain(self.unasked.iter().map(|(of, _)| of));
                let again = over.filter(|of| **of == ask.id).count();
                assert_eq!(again, 0, "the question {} was over", ask.id);
                self.asked_before.remove(&ask.id);
                self.asked.insert(ask.id.clone(), id);
                let changed = self.asks.iter().any(|open| open.id == ask.id && *open != ask);
                let early = self.early.iter().position(|(of, _)| *of == ask.id);
                if let Some((of, answer)) = early.map(|at| self.early.remove(at)) {
                    // An answer to other words counts for nothing.
                    if !changed {
                        self.tell(Event::Answer { ask: of, of: id, answer });
                    }
                }
                // The phone hears it from `kr`, and the plugin needs say nothing.
                if changed && self.answering.remove(&ask.id).is_some() {
                    let text = "The question changed. Look again.".to_owned();
                    let how = Taken::Refused { text, over: false };
                    self.answered.push((ask.id.clone(), how));
                }
                match self.asks.iter_mut().find(|open| open.id == ask.id) {
                    Some(open) => *open = ask,
                    None => self.asks.push(ask),
                }
                self.reply(id, Reply::Done);
            }
            Want::Unask { ask, of, how } => {
                let open = self.asks.iter().any(|open| open.id == ask);
                if open && self.asked.get(&ask) == Some(&of) {
                    self.close_ask(&ask);
                    self.answering.remove(&ask);
                    self.unasked.push((ask, how));
                }
                self.reply(id, Reply::Done);
            }
            // It reads differently by now, and its phone has heard so.
            Want::Answered { ask, of, .. }
                if self.asked.get(&ask).is_some_and(|last| *last > of) =>
            {
                self.reply(id, Reply::Done);
            }
            Want::Answered { ask, of, how } => {
                let last = self.asked.get(&ask) == Some(&of);
                let answered = last && self.answering.remove(&ask).is_some();
                assert!(answered, "nobody has answered what request {of} asked as {ask}");
                if !matches!(how, Taken::Refused { over: false, .. }) {
                    self.close_ask(&ask);
                }
                self.answered.push((ask, how));
                self.reply(id, Reply::Done);
            }
            Want::Card { card } => {
                if let Some(card) = &card {
                    let shows = ["esc", "left", "right", "pageup", "pagedown"];
                    let page = card.page.is_some();
                    assert!(page || card.says.len() <= card.rows.len(), "too many words: {card:?}");
                    assert!(
                        !page || card.keys.iter().all(|key| shows.contains(&key.as_str())),
                        "a page takes no such key: {card:?}"
                    );
                    self.card_rows = self.rows(&card.rows);
                }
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
            Want::Print { hook, on } => {
                if !tail.is_empty() {
                    let asks = |open: &Ask| open.hook.as_ref() == Some(&hook);
                    let mine = matches!(&on, On::Answer { ask, .. }
                        if self.asks.iter().any(|open| open.id == *ask && asks(open)));
                    assert!(mine, "words for {hook}, and no person has answered its question");
                    if self.over(&on).is_some() {
                        return self.fail(id, Error::NotSent, "nobody waits for that any more");
                    }
                }
                let waits = self.hooks.iter().position(|(one, _)| one.id == hook);
                if let Some(at) = waits {
                    self.hooks.remove(at);
                    self.printed.push((hook.clone(), tail.clone()));
                }
                self.reply(id, Reply::Done);
                let printed = Some(waits.is_some() && !tail.is_empty());
                self.tell(Event::HookOver { hook, printed });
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
                let person = with.as_ref().map(|with| with.person);
                let why = match person {
                    Some(_) if self.program.typed.is_none() => "it wasn't started by its own line",
                    Some(person) if !self.waits_for(person) => "nobody waits for that any more",
                    _ => {
                        self.at_prompt = with;
                        return self.reply(id, Reply::Done);
                    }
                };
                self.fail(id, Error::Failed, why);
            }
            Want::Save { format } => {
                assert!(tail.len() <= 1 << 20, "at most 1 MiB is kept, not {}", tail.len());
                self.saved = Some((format, tail));
                self.reply(id, Reply::Done);
            }
            Want::Read { path, .. }
            | Want::Follow { path, .. }
            | Want::LineBefore { path, .. }
            | Want::Look { path }
            | Want::List { path }
                if !self.may_read(&path) =>
            {
                self.fail(id, Error::NotAllowed, "it isn't for this plugin");
                self.refused.push(path);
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
            Want::Follow { path, from, cut, .. } => {
                let from = From::File { path, at: from };
                self.open(id, 0, Stream { from, over: None, next: None, cut });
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
            Want::Write { name } | Want::Remove { name } if !api::is_file_name(&name) => {
                self.fail(id, Error::NotAllowed, "that can't be the name of a file");
            }
            Want::Write { name } => {
                let (path, own) = (join(OWN, &name), format!("{OWN}/"));
                let ours = |(one, _): &(&String, _)| one.starts_with(&own) && **one != path;
                let others = self.files.iter().filter(ours).map(|(_, bytes)| bytes.len());
                let others: Vec<usize> = others.collect();
                let full = others.len() >= api::OWN_FILES
                    || others.iter().sum::<usize>() + tail.len() > api::OWN_BYTES;
                if full {
                    return self.fail(id, Error::TooLarge, "its folder is full");
                }
                self.files.insert(path, tail);
                self.reply(id, Reply::Done);
            }
            Want::Remove { name } => {
                self.files.remove(&join(OWN, &name));
                self.reply(id, Reply::Done);
            }
            Want::Made(made) => {
                let files = self.made_files.iter().map(|path| FileInfo {
                    name: path.rsplit('/').next().unwrap_or_default().to_owned(),
                    path: path.clone(),
                    size: 1,
                    changed: made.since,
                    folder: false,
                });
                let reply = match made.until {
                    Some(_) => Reply::Files { files: files.collect() },
                    None => Reply::Done,
                };
                self.made.push(made);
                self.reply(id, reply);
            }
            // It could put settings there that have its program do something else.
            Want::Run(run) if run.folder == OWN || run.folder.starts_with(&format!("{OWN}/")) => {
                self.fail(id, Error::NotAllowed, "its program can't be started in its own folder");
            }
            Want::Run(run) if !crate::path::here().is_full(&run.folder) => {
                self.fail(id, Error::NotAllowed, "its program starts in a folder with a full path");
            }
            Want::Run(run) if !self.may_read(&run.folder) => {
                self.fail(id, Error::NotAllowed, "the folder isn't for this plugin");
            }
            Want::Run(run) => {
                let allowed = self.manifest.allow.run.contains(&run.args);
                assert!(allowed, "the manifest has no {:?} in `run` of [allow]", run.args);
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
            Want::Http(_) | Want::HttpStream(_) if !self.manifest.allow.http => {
                panic!("the manifest has no `http = true` in [allow]");
            }
            Want::Http(Http { url, .. }) | Want::HttpStream(Http { url, .. }) if !is_here(&url) => {
                self.fail(id, Error::NotAllowed, "that isn't on this computer");
            }
            Want::Http(Http { on, .. }) | Want::HttpStream(Http { on, .. })
                if self.over(&on).is_some() =>
            {
                self.fail(id, Error::NotSent, "what this was for is over");
            }
            Want::Http(http) => match (self.on_http)(&http, &tail) {
                Some(Response { status, headers, body }) => {
                    let body = cut::strings(&body, http.cut);
                    self.reply_with(id, Reply::Http { status, headers }, body);
                }
                None => self.fail(id, Error::NotSent, "nobody listens there"),
            },
            Want::HttpStream(http) => match (self.on_http)(&http, &tail) {
                Some(Response { status, body, .. }) => {
                    let stream = Stream { cut: http.cut, ..Stream::said(body, None) };
                    self.open(id, status, stream);
                }
                None => self.fail(id, Error::NotSent, "nobody listens there"),
            },
            Want::Join if self.plainly => self.fail(id, Error::Gone, "nothing stands in for it"),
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
            Want::Tell { to, .. } if self.streams.contains_key(&to) && self.joined != Some(to) => {
                self.fail(id, Error::NotAllowed, "nothing can be sent there");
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
            Want::StandIn(Act::Send { to, conn } | Act::Pass { to, conn, .. })
                if self.connection(to).is_none_or(|now| conn.is_some_and(|conn| conn != now)) =>
            {
                self.fail(id, Error::Gone, "nobody is there");
            }
            Want::StandIn(Act::Pass { message, .. }) if self.forgotten.contains(&message) => {
                self.fail(id, Error::NotFound, "that message isn't kept any more");
            }
            Want::StandIn(act) => {
                match &act {
                    Act::Later { .. } => self.later = true,
                    Act::Serve { .. } => self.serve_is = id,
                    Act::Draw { .. } => self.draw_is = id,
                    Act::Plain => assert!(
                        !self.later,
                        "the plain program can't have the words any more: `Later` was said"
                    ),
                    _ => {}
                }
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
                (*person, Instant::now() < *wished && self.waits_for(*person))
            }
            On::Message { item } => {
                let one = self.waits.iter().find(|one| one.item == *item);
                if one.is_some_and(|one| one.stands == Stands::Held) {
                    return Some(Not::Stopped);
                }
                (self.waited.get(item).copied().unwrap_or_default(), one.is_some())
            }
            On::Answer { ask, of } => match self.answering.get(ask) {
                Some((since, at)) if self.asked.get(ask) == Some(of) => {
                    (*since, at.elapsed() < ANSWER)
                }
                _ => return Some(Not::Late),
            },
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

    /// What the manifest leaves open to the plugin, and what is its own.
    fn may_read(&self, path: &str) -> bool {
        let odd = |part| part == "." || part == "..";
        if !path.starts_with('/') || path.split('/').any(odd) {
            return false;
        }
        let allow = &self.manifest.allow;
        let folder = match &self.stand_in {
            Some(stand_in) => &stand_in.folder,
            None => &self.program.folder,
        };
        let above = std::iter::successors(Some(folder.as_str()), |folder| {
            folder.rsplit_once('/').map(|(above, _)| above)
        });
        let above = above.flat_map(|folder| allow.above.iter().map(move |name| join(folder, name)));
        let config = self.config.values().flat_map(|folder| {
            let whole = allow.read.is_empty().then(|| folder.clone());
            whole.into_iter().chain(allow.read.iter().map(move |name| join(folder, name)))
        });
        let ours = [format!("{HOME}/.kalareach/uploads"), OWN.to_owned()];
        let mut all = above.chain(config).chain(ours).chain([folder.clone()]);
        all.any(|one| {
            path.strip_prefix(&one).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    fn types(&mut self, how: &Type, tail: Vec<u8>) -> Typed {
        let words = String::from_utf8_lossy(&tail);
        assert!(self.manifest.allow.types, "the manifest has no `types = true` in [allow]");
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
        if how.on == On::Stop {
            assert_eq!(self.stop_key(), tail, "only the key that stops it, `stop` of [screen]");
        }
        if let Some(draws) = self.before_typed.take() {
            draws(&mut self.screen);
            self.send_screen();
        }
        if let Some(why) = self.may_not(how) {
            return Typed::No { why };
        }
        let mut row = None;
        if let On::Message { item } = &how.on {
            let on_its_way = |one: &Waits| one.item == *item && one.stands == Stands::Sent;
            let on_its_way = self.waits.iter().any(on_its_way);
            assert!(!how.words || !on_its_way, "the words of {item} would be typed a second time");
            assert!(
                how.words || !words.contains('\r') || on_its_way,
                "Enter for {item} before its words, or before `sending` was done"
            );
            row = self.waits.iter().position(|one| one.item == *item).filter(|_| how.words);
        }
        let mut typed = self.next_typed.pop_front().unwrap_or(Typed::Read);
        if let Some(row) = row.filter(|_| !matches!(typed, Typed::No { .. })) {
            self.waits[row].stands = Stands::Sent;
        }
        if typed == Typed::Read {
            let (bytes, unless) = match how.words {
                true => (self.as_words(&tail, how.by_hand), &how.unless[..]),
                false => (tail, &[][..]),
            };
            let all = bytes.len();
            let read = self.press_bytes(bytes, how.on.clone(), unless);
            if read < all {
                typed = Typed::Part { read: read as u32 };
            }
        }
        typed
    }

    /// Only text goes in as words, with one Enter at its end. Several lines go in as one paste if the
    /// program takes that.
    fn as_words(&self, tail: &[u8], by_hand: bool) -> Vec<u8> {
        let words = String::from_utf8_lossy(tail);
        let (words, enter) = words.strip_suffix('\r').map_or((&*words, ""), |words| (words, "\r"));
        let words = words.replace("\r\n", "\n").replace('\r', "\n");
        let words = words.replace(|c: char| c.is_control() && c != '\n' && c != '\t', "");
        let words = if by_hand {
            words
        } else if self.screen.paste && words.contains(['\n', '\t']) {
            format!("\x1b[200~{words}\x1b[201~")
        } else {
            words.replace('\n', "\r")
        };
        (words + enter).into_bytes()
    }

    /// The program reads this, and draws. Where a dialog could open meanwhile, it reads piece by
    /// piece, until one of these words is on the screen that wasn't there before. How much it read.
    fn press_bytes(&mut self, mut bytes: Vec<u8>, on: On, unless: &[String]) -> usize {
        if bytes.is_empty() || self.program.front.is_none() {
            return bytes.len();
        }
        let before = self.screen.clone();
        let opens: Vec<&String> = unless.iter().filter(|words| !has(&before, words)).collect();
        let mut read = 0;
        while read < bytes.len() && !opens.iter().any(|words| has(&self.screen, words)) {
            let left = &bytes[read..];
            let piece = if opens.is_empty() { left } else { piece(left) };
            (self.on_type)(&mut self.screen, piece);
            read += piece.len();
        }
        bytes.truncate(read);
        self.typed.push(Typing { bytes, on });
        if before != self.screen {
            self.send_screen();
        }
        read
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
        if !self.refused.is_empty() {
            writeln!(f, "not in `config` or `above` of [allow]: {:?}", self.refused)?;
        }
        write!(f, "interface: {INTERFACE}")
    }
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// Whether these words are on the screen, however its rows break them.
fn has(screen: &Screen, words: &str) -> bool {
    let packed = |text: &str| -> String {
        text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
    };
    let rows: String = screen.rows.values().map(|row| packed(&row.text)).collect();
    rows.contains(&packed(words))
}

/// So much of the words goes in at once. It never ends in the middle of a letter.
fn piece(left: &[u8]) -> &[u8] {
    let most = left.len().min(256);
    let letter = |at: &usize| left.get(*at).is_none_or(|byte| byte & 0xc0 != 0x80);
    &left[..(1..=most).rev().find(letter).unwrap_or(most)]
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

/// Whether an address is one of this computer, which is all that a plugin may speak to.
fn is_here(url: &str) -> bool {
    let Some(place) = url.strip_prefix("http://") else { return false };
    let mut names = ["127.0.0.1", "[::1]", "localhost"].into_iter();
    let rest = names.find_map(|name| place.strip_prefix(name));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/', '?', '#']))
}

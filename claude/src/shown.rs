// SPDX-License-Identifier: Apache-2.0

//! The screen of Claude Code as it is now, and its keyboard.

use crate::limit::Menu;
use crate::screen::{self, Agents, Vim};
use crate::{pane, say};
use kr_plugin::api::Did;
pub use kr_plugin::api::On;
use kr_plugin::api::talk::Why;
use kr_plugin::api::{Desk, Not, Only, Os, Type, Typed};
use kr_plugin::sync::{Mutex, OwnedMutexGuard, watch};
use kr_plugin::time::{Duration, Instant, now, sleep, timeout};
use kr_plugin::{Cx, Done, Keyboard, View, path};
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

/// How long what is typed may wait for the keyboard.
const TURN: Duration = Duration::from_secs(30);
/// Before the phone gives up, this much is left to close what was opened for it and to say so: no key
/// goes in for it after that.
const SPARE: Duration = Duration::from_secs(1);
/// The time between two pictures of the screen.
pub const PICTURE: Duration = Duration::from_millis(40);
/// How long a key waits for a moment in which the rows that it is for stand still.
const STILL: Duration = Duration::from_secs(2);
/// The same for a key that stops it: after that `kr` presses it without a look.
const STOPS: Duration = Duration::from_millis(500);
/// How long Claude Code may take to draw a key that somebody pressed at the desk, in milliseconds.
const DRAWS: u64 = 250;
/// The same where a key costs money if the screen shows less than what was typed.
const QUIET: Duration = Duration::from_secs(2);
/// How many keys may lead back from one of the agents: there can be many.
const STEPS: usize = 100;
/// How long Claude Code may take to draw a long conversation anew.
const DRAWN: Duration = Duration::from_secs(5);
/// How long Claude Code may take to draw a dialog.
const COMES_UP: Duration = Duration::from_millis(700);
/// How long the way back from one of the agents may take while somebody moves there at the desk.
const LEADS: Duration = Duration::from_secs(8);
/// So long an agent that was just opened may take to show the list below its prompt.
const LISTS: Duration = Duration::from_millis(400);
/// The same for a conversation that is drawn anew. It is there but where the last agent has ended.
const LISTED: Duration = Duration::from_secs(2);
/// Nobody has typed at the desk for so many milliseconds before the key that would be wrong if
/// theirs isn't drawn yet.
const QUIET_DESK: u64 = 1000;
/// So long nothing moves in the list of the agents once it has followed the last key.
const RESTS: Duration = Duration::from_millis(150);
/// How long Down may take to leave the prompt, if it stands in the last row of what is there.
const ROW: Duration = Duration::from_millis(400);
/// Words up to this length go in at one go, so that a key at the desk comes before or after them.
const AT_ONCE: usize = 64;

/// What a person wishes: what is typed is typed for this, and somebody waits to hear of it.
pub struct Wished {
    pub person: u64,
    /// So long the phone waits.
    pub by: Instant,
    done: Done,
}

impl Wished {
    pub fn new(person: u64, by: Instant, done: Done) -> Wished {
        Wished { person, by, done }
    }

    pub fn say(self, did: Did) {
        self.done.send(did);
    }
}

#[derive(Clone)]
pub struct Screen {
    cx: Cx,
    /// The rows of the last picture that was looked at, by its number.
    rows: Rc<RefCell<(u64, Rc<Vec<String>>)>>,
    /// The last message, as `screen::prompt` read it when Enter was pressed on it.
    pub last: Rc<RefCell<Option<String>>>,
    /// What was said since Claude last answered or did something, each by its item. After a Stop
    /// Claude Code puts all of it back into its prompt.
    pub unheard: Rc<RefCell<Vec<(String, String)>>>,
    /// How many messages Claude Code has said that it took, and the last of them.
    submitted: Rc<RefCell<(u64, String)>>,
    /// Claude Code has ended.
    pub ended: Rc<Cell<bool>>,
    /// How often a person has stopped it. What was being typed then lets go of the keyboard.
    pub halts: Rc<Cell<u64>>,
    /// Held while something is typed, so that two things never mix.
    typing: Arc<Mutex<()>>,
    /// The menu at a limit as it stood when a key of ours went into it, while that key doesn't show:
    /// it may still move the cursor, and so nothing is confirmed.
    pub lost: Rc<RefCell<Option<Menu>>>,
    /// How often somebody has typed at the desk or in Terminal, and since when nobody has since.
    still: Rc<Cell<(u64, Instant)>>,
    /// The key that led back last, while the screen doesn't show it: when, and what it was for.
    led: Rc<Cell<Option<(Instant, Agents, bool)>>>,
    /// What stands in the rule above the prompt of the conversation itself, once that is known.
    main: Rc<RefCell<Option<String>>>,
    /// The terminal's cursor has been seen in the prompt, so it isn't hidden all the time.
    shows_cursor: Rc<Cell<bool>>,
    /// When we last let a subagent ask at the desk.
    lets_ask: Rc<Cell<Option<Instant>>>,
    /// What the last picture says of Vim keys.
    vim: Rc<Cell<Option<Vim>>>,
    /// The person uses Vim keys: only that tells NORMAL from a prompt without them.
    pub has_vim: Rc<Cell<bool>>,
}

impl Screen {
    pub fn new(cx: Cx) -> Screen {
        Screen {
            cx,
            rows: Rc::default(),
            last: Rc::default(),
            unheard: Rc::default(),
            submitted: Rc::default(),
            ended: Rc::default(),
            halts: Rc::default(),
            typing: Arc::default(),
            lost: Rc::default(),
            still: Rc::new(Cell::new((0, Instant::now()))),
            led: Rc::default(),
            main: Rc::default(),
            shows_cursor: Rc::default(),
            lets_ask: Rc::default(),
            vim: Rc::default(),
            has_vim: Rc::default(),
        }
    }

    /// How often somebody has typed, and for how long nobody has as far as we have looked. The time
    /// that `kr` gives is only of the desk's window, and of a clock that can be put back.
    pub fn is_still(&self) -> (u64, Duration) {
        let keys = self.cx.desk().keys;
        if self.still.get().0 != keys {
            self.still.set((keys, Instant::now()));
        }
        (keys, self.still.get().1.elapsed())
    }

    /// The menu that is on the screen now, or that the prompt is. The key may have come through only
    /// where the cursor is on another row.
    pub fn finds(&self, menu: Option<&Menu>, input: bool) {
        let mut lost = self.lost.borrow_mut();
        let moved = |was: &Menu| menu.is_some_and(|menu| menu.at != was.at);
        if input || lost.as_ref().is_some_and(moved) {
            *lost = None;
        }
    }

    pub fn rows(&self) -> Rc<Vec<String>> {
        let view = self.cx.screen();
        let mut last = self.rows.borrow_mut();
        if last.0 != view.picture() {
            let mut rows = pane::left_out(&view).unwrap_or_else(|| view.text_rows());
            if path::here().0 == Os::Windows {
                screen::usual_signs(&mut rows);
            }
            let vim = screen::take_vim(&mut rows);
            if !screen::reads_paste(&rows) {
                self.vim.set(vim);
            }
            self.has_vim.set(self.has_vim.get() || vim.is_some());
            if view.cursor_shown()
                && screen::mode(&rows).is_some()
                && screen::prompt(&rows).is_some()
            {
                self.shows_cursor.set(true);
            }
            *last = (view.picture(), Rc::new(rows));
        }
        Rc::clone(&last.1)
    }

    /// What Claude Code says of Vim keys now: nothing in NORMAL, or without them.
    pub fn vim(&self) -> Option<Vim> {
        self.rows();
        self.vim.get()
    }

    /// Whether the prompt takes letters as words. In NORMAL each one is a command.
    pub fn takes_words(&self) -> bool {
        self.vim() == Some(Vim::Insert) || self.vim().is_none() && !self.has_vim.get()
    }

    /// Whether the footer can't say that a turn runs. In INSERT it never does.
    pub fn is_silent(&self) -> bool {
        self.vim().is_some() || say::is_silent(&self.rows())
    }

    /// Claude Code says that it took this message.
    pub fn submits(&self, message: &str) {
        let mut submitted = self.submitted.borrow_mut();
        *submitted = (submitted.0 + 1, say::packed(message));
    }

    pub fn submitted(&self) -> u64 {
        self.submitted.borrow().0
    }

    /// Whether it took one that ends like this since then.
    pub fn has_submitted(&self, end: &str, since: u64) -> bool {
        let submitted = self.submitted.borrow();
        submitted.0 > since && !end.is_empty() && submitted.1.ends_with(end)
    }

    /// Our hook ends, and Claude Code draws its dialog for what a subagent asks.
    pub fn lets_ask(&self) {
        self.lets_ask.set(Some(Instant::now()));
    }

    /// A subagent asks something there, or is about to: a key may answer it before it shows.
    pub fn helper_asks(&self, rows: &[String]) -> bool {
        let coming = self.lets_ask.get().is_some_and(|at| at.elapsed() < COMES_UP);
        coming || screen::helper_asks(rows)
    }

    pub fn in_front(&self) -> bool {
        self.cx.front().is_some()
    }

    pub fn desk(&self) -> Desk {
        self.cx.desk()
    }

    pub fn picture(&self) -> u64 {
        self.cx.screen().picture()
    }

    pub fn cols(&self) -> usize {
        self.cx.screen().cols()
    }

    pub fn paste(&self) -> bool {
        self.cx.screen().bracketed_paste()
    }

    /// Where the link to a sign-in page leads, if one is on the screen.
    pub fn link(&self) -> Option<String> {
        self.cx.screen().link("/oauth/")
    }

    /// Something is being typed, so what is on the screen may be our doing.
    pub fn is_typing(&self) -> bool {
        self.typing.try_lock().is_err()
    }

    /// Somebody at the desk looks into an agent of Claude Code's. What is typed there goes to that
    /// one, and Esc stops it.
    pub fn is_in_agent(&self) -> bool {
        in_agent(&self.rows())
    }

    /// The same, or their cursor is in the list of the agents.
    pub fn is_in_agents(&self) -> bool {
        self.in_agents(&self.rows())
    }

    fn in_agents(&self, rows: &[String]) -> bool {
        let is_out = screen::agents(rows).is_some_and(|it| it.opened || it.cursor.is_some());
        (is_out || self.on_tasks(rows)) && screen::input(rows)
    }

    /// Whether the cursor is on the tasks. A narrow terminal has no room for the words that say so,
    /// but there too the prompt is without its cursor then.
    fn on_tasks(&self, rows: &[String]) -> bool {
        let hidden = || self.shows_cursor.get() && !self.cx.screen().cursor_shown();
        let in_list = || screen::agents(rows).is_some_and(|it| it.opened || it.cursor.is_some());
        screen::on_tasks(rows) || screen::may_be_on_tasks(rows) && hidden() && !in_list()
    }

    /// Why a person's wish got no turn, and so nothing of it was typed.
    pub fn no_turn(&self) -> Did {
        let why = match self.is_in_agent() {
            true => "Not sent: a subagent is open in Terminal. Choose \"main\" there first.",
            false => "Claude Code is busy. Try again.",
        };
        Did::No { why: Why::NotNow, text: why.to_owned() }
    }

    /// Waits until nothing else types. None if that takes too long, or if an agent stays open on the
    /// screen.
    pub async fn turn(&self, on: On) -> Option<Turn> {
        self.turn_by(on, None).await
    }

    /// The same for what a person wishes, while their phone waits.
    pub async fn turn_for(&self, wished: &Wished) -> Option<Turn> {
        self.turn_by(On::Person { person: wished.person }, Some(wished.by)).await
    }

    /// The same for a message that has a row, which a Stop ends too.
    pub async fn turn_with(&self, item: &str, wished: &Wished) -> Option<Turn> {
        // The way back from an agent takes an Enter, which a message has only after its words.
        let turn = self.turn_for(wished).await?;
        Some(Turn { on: On::Message { item: item.to_owned() }, ..turn })
    }

    async fn turn_by(&self, on: On, by: Option<Instant>) -> Option<Turn> {
        let halts = self.halts.get();
        let ours = Arc::clone(&self.typing).lock_owned().await;
        let left = by.map_or(TURN, |by| by.saturating_duration_since(Instant::now()).min(TURN));
        let keyboard = self.cx.keyboard(left).await?;
        let (screen, keyboard) = (self.clone(), RefCell::new(Some((keyboard, ours))));
        let turn = Turn { screen, on, by, halts, stops: false, keyboard };
        turn.leaves_agents().await.then_some(turn)
    }
}

/// The keyboard is ours for as long as this is kept.
pub struct Turn {
    screen: Screen,
    on: On,
    by: Option<Instant>,
    /// How often it had been stopped when this was asked for.
    halts: u64,
    /// These keys stop Claude Code, and wait for nobody.
    stops: bool,
    keyboard: RefCell<Option<(Keyboard, OwnedMutexGuard<()>)>>,
}

impl Deref for Turn {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        &self.screen
    }
}

impl Turn {
    /// For keys that stop Claude Code.
    pub fn at_once(self) -> Turn {
        Turn { stops: true, ..self }
    }

    /// A person has pressed Stop since, and that one waits for the keyboard.
    pub fn is_stopped(&self) -> bool {
        !self.stops && self.halts != self.screen.halts.get()
    }

    /// Leads from an agent that somebody at the desk looks into back to the conversation itself, and
    /// from the list of the agents, or from the tasks above it, to the prompt. What stands in the
    /// prompt stays there. False where that takes too long.
    pub async fn leaves_agents(&self) -> bool {
        // In front of a dialog these keys mean something else.
        let at = |rows: &[String]| {
            let agents = screen::agents(rows).unwrap_or(Agents { opened: false, cursor: None });
            screen::input(rows).then(|| (agents, self.on_tasks(rows)))
        };
        let begun = Instant::now();
        // Its name stands in the rule above the prompt. A picture that is only half drawn can lack
        // the list for a moment, but then that name is still there.
        let mut name = None;
        // A key of ours has led to another conversation, and that may still be drawn.
        let mut led = self.led.get().is_some_and(|(typed, ..)| typed.elapsed() < DRAWN);
        let mut downs = 0;
        let end = Instant::now() + LEADS;
        // A Stop can come while a message is on its way back. The same key once more would go past
        // where the first one leads.
        if let Some((typed, seen, on_tasks)) = self.led.get() {
            let left = say::DRAW.saturating_sub(typed.elapsed());
            self.until(left, |rows| at(rows) != Some((seen, on_tasks))).await;
        }
        for _ in 0..STEPS {
            if self.is_stopped() {
                return false;
            }
            if led {
                led = false;
                let (blank, keys) = (at(&self.rows()).is_none(), self.cx.desk().keys);
                // Outside the full screen all that was said is drawn anew. In a long conversation the
                // prompt stays away for a while, and the list, with the cursor in it, comes last.
                let drawn = self.until(DRAWN, |rows| at(rows).is_some()).await;
                let lists = |rows: &[String]| screen::agents(rows).is_some();
                // A Stop that comes meanwhile has to wait for the list too.
                if drawn && (self.until(LISTED, lists).await || !self.is_stopped()) {
                    self.led.set(None);
                }
                // Unseen, somebody at the desk can have gone on to another conversation.
                if blank && !self.stops && self.cx.desk().keys != keys {
                    return false;
                }
                continue;
            }
            let rows = self.rows();
            let Some((seen, on_tasks)) = at(&rows) else { return true };
            // `kr` lets no Enter through for a message before its words, and only Esc for a Stop
            // that nobody waits for.
            let is_bound = matches!(self.on, On::Message { .. } | On::Stop);
            if seen.opened && (is_bound || screen::is_bare(&rows)) {
                return false;
            }
            let leaves: &[u8] = if self.on == On::Stop { b"\x1b" } else { b"\x1b[A" };
            if seen.opened {
                name = screen::above(&rows).map(str::to_owned);
                // It wasn't the conversation itself after all.
                self.main.borrow_mut().take_if(|main| {
                    screen::named(&rows).is_some_and(|name| screen::same_name(name, main))
                });
            }
            let (key, most): (&[u8], _) = match (seen.opened, seen.cursor) {
                (false, None) if on_tasks => (leaves, say::DRAW),
                // Nobody sees how far Up would go there, and Esc goes to the prompt at once.
                (_, Some(screen::BELOW)) => (b"\x1b", say::DRAW),
                (false, None) => {
                    // An agent that was opened just now shows its name a moment before the list.
                    let called = screen::named(&rows).filter(|_| screen::agents(&rows).is_none());
                    let new = |called: &&str| {
                        let main = self.main.borrow();
                        name.is_none()
                            && !main.as_deref().is_some_and(|main| screen::same_name(main, called))
                    };
                    if let Some(called) = called.filter(new) {
                        if screen::is_bare(&rows) {
                            return false;
                        }
                        if begun.elapsed() < LISTS {
                            sleep(PICTURE).await;
                            continue;
                        }
                        *self.main.borrow_mut() = Some(called.to_owned());
                    }
                    let left = |rows: &[String]| {
                        name.is_none() || !in_agent(rows) && screen::above(rows) != name.as_deref()
                    };
                    if !self.until(say::DRAW, left).await {
                        return false;
                    }
                    if !self.is_in_agents() {
                        return true;
                    }
                    name = None;
                    continue;
                }
                // Down leads out of the prompt, from the last row of what stands in it.
                (true, None) => {
                    let held = screen::box_of(&rows).map_or(1, |(top, bottom)| bottom - top - 1);
                    if downs > held {
                        return false;
                    }
                    (b"\x1b[B", ROW)
                }
                (true, Some(0)) => (b"\r", say::DRAW),
                (_, Some(_)) => (leaves, say::DRAW),
            };
            let same = |rows: &[String]| at(rows) == Some((seen, on_tasks));
            // The list also moves by itself, when an agent ends. One key more than it takes would
            // be in the prompt, where Enter sends a draft: so not before the picture rests.
            let last = matches!(seen.cursor, Some(0 | screen::BELOW)) || on_tasks;
            if last && self.on != On::Stop {
                if typed_within(self.cx.desk(), QUIET_DESK) {
                    sleep(PICTURE).await;
                    continue;
                }
                if self.until(RESTS, |rows| !same(rows)).await {
                    continue;
                }
            }
            // The phone hears of it in time, and nothing goes in after that.
            if Instant::now() > end || self.by.is_some_and(|by| Instant::now() + SPARE > by) {
                return false;
            }
            let cursor = self.cx.screen().cursor();
            // Esc would stop an agent that is being opened.
            let quiet = if last || self.on == On::Stop { QUIET_DESK } else { DRAWS };
            // The only keys that may go in there.
            let typed = self.type_anywhere(key, &Type::default(), quiet, same).await;
            match typed {
                Typed::Read => {}
                // Somebody moves in the list at the desk, or one of the agents has ended.
                Typed::No { why: Not::Screen | Not::Desk } => continue,
                _ => return false,
            }
            self.led.set(Some((Instant::now(), seen, on_tasks)));
            led = key == b"\r";
            // In a draft only the terminal's cursor shows that it went down a row.
            let moves = |rows: &[String]| !same(rows) || self.cx.screen().cursor() != cursor;
            let in_draft = seen.cursor.is_none() && !on_tasks;
            let follows = match in_draft {
                true => self.until(most, moves).await,
                false => self.until(most, |rows| !same(rows)).await,
            };
            downs += usize::from(!follows);
            if !follows && !in_draft {
                return false;
            }
            if !led {
                self.led.set(None);
            }
        }
        false
    }

    /// Lets a Stop have the keyboard, where nothing more is typed for this one.
    pub fn let_go(&self) {
        self.keyboard.take();
    }

    /// Waits until the screen shows what somebody has typed at the desk so far, or goes on after a
    /// while where they don't pause.
    pub async fn drawn(&self) {
        let end = Instant::now() + STILL;
        while !is_drawn(self.cx.desk()) && Instant::now() < end && !self.is_stopped() {
            sleep(PICTURE).await;
        }
    }

    /// Looks at the screen until it says something, and gives that. For no longer than `most`, and
    /// never so long that nothing could be typed after it, or that a Stop waits for it.
    pub async fn seen<T>(
        &self,
        most: Duration,
        look: impl Fn(&[String]) -> Option<T>,
    ) -> Option<T> {
        let most = Instant::now() + most;
        let end = self.by.map_or(most, |by| most.min(by - SPARE));
        loop {
            if let Some(found) = look(&self.rows()) {
                return Some(found);
            }
            if Instant::now() > end || self.is_stopped() {
                return None;
            }
            sleep(PICTURE).await;
        }
    }

    /// The same for what is so or isn't.
    pub async fn until(&self, most: Duration, so: impl Fn(&[String]) -> bool) -> bool {
        self.seen(most, |rows| so(rows).then_some(())).await.is_some()
    }

    /// Types keys for this Claude Code and nothing else, for what it shows now. False once it reads
    /// no more: what it hadn't read is gone then, and no shell behind it gets it.
    pub async fn press(&self, keys: &[u8]) -> bool {
        self.press_as_seen(keys).await.is_ok()
    }

    /// The same, with why it wasn't typed.
    pub async fn press_as_seen(&self, keys: &[u8]) -> Result<(), Not> {
        // One key at the desk opens the list of conversations, where these mean something else.
        let list = screen::list(&self.rows());
        self.press_on(keys, |rows| screen::list(rows) == list).await
    }

    /// The same, as long as this is so. It is looked at once more in the step in which the key is
    /// typed: by the rows that say what would take it.
    pub async fn press_on(&self, keys: &[u8], so: impl Fn(&[String]) -> bool) -> Result<(), Not> {
        told(self.press_told(keys, so).await)
    }

    /// The same for the Enter after a message. Somebody at the desk may have gone down to the list of
    /// the agents a moment ago, where it opens one, and the screen may not show that yet.
    pub async fn press_calmly(
        &self,
        key: &[u8],
        so: impl Fn(&[String]) -> bool,
    ) -> Result<(), Not> {
        let rows = self.rows();
        let list = screen::list(&rows);
        let quiet = if screen::agents(&rows).is_some() { QUIET_DESK } else { DRAWS };
        let so = |rows: &[String]| screen::list(rows) == list && !self.in_agents(rows) && so(rows);
        told(self.type_anywhere(key, &Type::default(), quiet, so).await)
    }

    /// The same, with all that is known about whether it was read.
    pub async fn press_told(&self, keys: &[u8], so: impl Fn(&[String]) -> bool) -> Typed {
        self.type_as(keys, &Type::default(), so).await
    }

    /// How often somebody has typed at the desk, once nobody has for a moment: so all of it shows.
    pub async fn quiet_desk(&self) -> Option<u64> {
        let end = Instant::now() + QUIET + STILL;
        loop {
            let (keys, since) = self.is_still();
            if since >= QUIET {
                return Some(keys);
            }
            if Instant::now() > end || self.is_stopped() {
                return None;
            }
            sleep(PICTURE).await;
        }
    }

    /// One key where a wrong one costs money: never without the very picture that this is so of, and
    /// never once somebody has typed at the desk since `desk`.
    pub async fn press_surely(
        &self,
        key: &[u8],
        desk: u64,
        so: impl Fn(&[String]) -> bool,
    ) -> Typed {
        let mut screens = self.cx.screens();
        let end = Instant::now() + STILL;
        loop {
            if self.is_stopped() {
                return Typed::No { why: Not::Stopped };
            }
            screens.mark_unchanged();
            let rows = self.rows();
            if !so(&rows) {
                return Typed::No { why: Not::Screen };
            }
            let mut only = self.stands(&rows);
            (only.desk, only.picture) = (Some(desk), Some(self.picture()));
            let how = Type { on: self.on.clone(), only, ..Type::default() };
            match self.cx.type_if(key, how).await {
                Typed::No { why: Not::Screen } if Instant::now() < end => {
                    comes(&mut screens, end).await;
                }
                typed => return typed,
            }
        }
    }

    /// Types words into the prompt, as long as this is so. A dialog that opens meanwhile ends it.
    pub async fn write(
        &self,
        words: &str,
        unless: Vec<String>,
        so: impl Fn(&[String]) -> bool,
    ) -> Typed {
        let how = Type { words: true, by_hand: true, unless, ..Type::default() };
        self.type_as(words.as_bytes(), &how, so).await
    }

    /// Types it in a moment in which the screen shows all that somebody has typed at the desk: what
    /// was looked at would be something else otherwise. And only for the very picture that was looked
    /// at: a dialog can open above a prompt that stays as it is.
    ///
    /// Never into an agent that somebody has just opened, nor while they are in the list of them,
    /// where Enter opens one.
    async fn type_as(&self, bytes: &[u8], how: &Type, so: impl Fn(&[String]) -> bool) -> Typed {
        self.type_anywhere(bytes, how, DRAWS, |rows| !self.in_agents(rows) && so(rows)).await
    }

    /// `quiet`: for so many milliseconds nobody has typed at the desk.
    async fn type_anywhere(
        &self,
        bytes: &[u8],
        how: &Type,
        quiet: u64,
        so: impl Fn(&[String]) -> bool,
    ) -> Typed {
        // The keys that lead back wait also for a Stop: one too many would send a draft.
        let stops = self.stops && quiet == DRAWS;
        let mut screens = self.cx.screens();
        let begun = Instant::now();
        let mut before = None;
        loop {
            if self.is_stopped() {
                return Typed::No { why: Not::Stopped };
            }
            screens.mark_unchanged();
            let desk = self.cx.desk();
            let rows = self.rows();
            if !so(&rows) {
                return Typed::No { why: Not::Screen };
            }
            let mut only = self.stands(&rows);
            // Somebody may be opening an agent, and Esc would stop that one. Nothing goes in then.
            let opens = stops && screen::agents(&rows).is_some();
            let stops = stops && !opens;
            let drawn = !typed_within(desk, if opens { QUIET_DESK } else { quiet });
            let end = begun + if stops { STOPS } else { STILL };
            let last = Instant::now() >= end;
            // A mouse that moves counts as typed too. It has changed nothing here in all this time.
            let still = *before.get_or_insert_with(|| only.rows.clone()) == only.rows;
            let calm = last && still && !opens;
            if !stops && !drawn && !calm {
                if last {
                    return Typed::No { why: Not::Desk };
                }
                sleep(PICTURE).await;
                continue;
            }
            // The Esc of a Stop waits for nobody. What it empties before that can be somebody's.
            let esc = stops && bytes == b"\x1b";
            let guarded = !esc && !calm && (!how.words || bytes.len() <= AT_ONCE);
            only.desk = guarded.then_some(desk.keys);
            // Where Claude Code draws faster than this computer looks, the rows have to do at last.
            only.picture = (!self.stops && !last).then(|| self.picture());
            let how = Type { on: self.on.clone(), only, ..how.clone() };
            match self.cx.type_if(bytes, how).await {
                Typed::No { why: Not::Desk } if !last => sleep(PICTURE).await,
                Typed::No { why: Not::Screen } if !last => comes(&mut screens, end).await,
                typed => return typed,
            }
        }
    }

    /// The rows that say what takes a key now, as they stand on the screen itself.
    fn stands(&self, rows: &[String]) -> Only {
        let at = screen::takes_keys(rows).into_iter().filter_map(|at| u16::try_from(at).ok());
        self.cx.screen().only(at)
    }
}

fn told(typed: Typed) -> Result<(), Not> {
    match typed {
        Typed::Read => Ok(()),
        Typed::No { why } => Err(why),
        Typed::Part { .. } | Typed::Unknown => Err(Not::Late),
    }
}

/// While a dialog is in front, that takes the keys.
fn in_agent(rows: &[String]) -> bool {
    screen::agents(rows).is_some_and(|agents| agents.opened) && screen::input(rows)
}

/// Whether the screen shows the last key of the desk by now.
fn is_drawn(desk: Desk) -> bool {
    !typed_within(desk, DRAWS)
}

fn typed_within(desk: Desk, millis: u64) -> bool {
    // None: the clock was put back since.
    let since = desk.last.and_then(|last| now().checked_sub(last));
    since.is_some_and(|since| since < millis)
}

/// The screen isn't as it was when a key was asked for, so a newer picture is on its way.
async fn comes(screens: &mut watch::Receiver<Arc<View>>, end: Instant) {
    let left = end.saturating_duration_since(Instant::now());
    if !matches!(timeout(left, screens.changed()).await, Ok(Ok(()))) {
        sleep(PICTURE).await;
    }
}

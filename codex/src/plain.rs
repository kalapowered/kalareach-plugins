// SPDX-License-Identifier: Apache-2.0

//! A Codex that runs without `kr codex`: with options that keep it to itself, or where ours gave
//! up. The phones have its screen, a card for each menu, and can type a message into its box while
//! it rests.

use crate::{args, menus, page, palette};
use kr_plugin::api::talk::{FileRef, What, Why};
use kr_plugin::api::{Did, Not, On, Program, Shown, Type, Typed, Wish};
use kr_plugin::sync::watch;
use kr_plugin::text::with_files;
use kr_plugin::time::{Duration, Instant, sleep, timeout_at};
use kr_plugin::{Cx, Event, Events, View, no, path, spawn};
use std::cell::RefCell;
use std::rc::Rc;

/// How long after typed words their Enter follows at the earliest. Codex takes one that comes right
/// after what it was given for a line of it.
const BEFORE_ENTER: Duration = Duration::from_millis(200);
/// How long Codex may take to show the words.
const SHOWS: Duration = Duration::from_secs(2);

/// What it does, as far as words from a phone go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Now {
    /// Starting, or something other than its box for a message is up.
    Asks,
    /// A page that the person opened is up.
    Reads,
    Updates,
    Works,
    /// Something is typed in its box.
    Holds,
    Rests,
}

impl Now {
    /// Why words can't be typed into it.
    fn why_not(self) -> Option<&'static str> {
        match self {
            Now::Asks => {
                Some("Codex is starting or asks something. Look in Terminal, then send this again.")
            }
            Now::Reads => Some("A page of Codex is open. Close it first."),
            Now::Works => Some("Codex is working. Send this when it is done."),
            Now::Holds => Some(
                "Something is typed in Codex's box already. Send or clear it in Terminal, then \
                 send this again.",
            ),
            Now::Updates => {
                Some("Codex is updating itself. Start it again when it says it is done.")
            }
            Now::Rests => None,
        }
    }
}

struct Plain {
    cx: Cx,
    says: &'static str,
    state: RefCell<State>,
    typing: kr_plugin::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    /// Its start is over.
    up: bool,
    /// The picture that the phones have, and what its card is called if it has one.
    shown: Option<u64>,
    card: Option<(u64, &'static str)>,
    /// Words that weren't sent and couldn't be taken back, with what the desk had typed by then.
    left: Option<(String, u64)>,
}

/// Runs until it has ended. `says`: what a phone shows below its screen.
pub async fn run(cx: &Cx, events: &mut Events, program: &Program, says: &'static str) {
    if let Some(option) = args::alone_for(&program.process.args) {
        // It says nothing of this itself, and a phone would take its silence for idleness.
        let text = format!(
            "With {option}, Codex shows only in Terminal. When it asks something, its screen \
             comes up here."
        );
        cx.put(format!("codex-alone-{}", cx.process().pid), What::Note { text, bad: false });
    }
    cx.commands(palette::unfollowed());
    cx.can_queue(false);
    cx.takes_files(true);
    let plain = Rc::new(Plain {
        cx: cx.clone(),
        says,
        state: RefCell::default(),
        typing: kr_plugin::sync::Mutex::new(()),
    });
    plain.look();
    while let Some(event) = events.next().await {
        match event {
            Event::Person { id, wish, done, .. } => {
                let plain = plain.clone();
                spawn(async move {
                    done.send(plain.act(id, &wish).await);
                });
            }
            Event::Screen | Event::Front => plain.look(),
            Event::Ended => return,
            _ => {}
        }
    }
}

impl Plain {
    /// Shows the screen, and what of it waits for a key.
    fn look(&self) {
        let (cx, view) = (&self.cx, self.cx.screen());
        let rows = view.text_rows();
        let mut state = self.state.borrow_mut();
        if state.shown.replace(view.picture()) != Some(view.picture()) {
            cx.shows(Shown::Rows {
                picture: view.picture(),
                first: 0,
                last: view.lines().saturating_sub(1),
                margin: 0,
                cursor: false,
                wraps: true,
                title: String::new(),
                status: self.says.to_owned(),
            });
        }
        state.up |= menus::is_up(&rows, cursor_row(&view));
        let page = page::card(&view);
        let asks = || menus::asks(&rows, view.cursor_shown());
        let waits = page.as_ref().map(|_| "").or_else(asks);
        // Words for it needn't wait any longer, if only to be refused.
        if state.up || waits.is_some() || menus::updating(&rows) {
            cx.ready(true);
        }
        let waits = waits.map(|waits| (view.picture(), waits));
        if waits != state.card {
            state.card = waits;
            cx.card(page.or_else(|| menus::card(&view, waits?.1)));
        }
    }

    /// Before its box is there, or while it works, Enter may answer what a person has to.
    fn now(&self, view: &View) -> Now {
        let (rows, cursor) = (view.text_rows(), cursor_row(view));
        if menus::updating(&rows) {
            Now::Updates
        } else if page::card(view).is_some() {
            Now::Reads
        } else if !self.state.borrow().up || !menus::takes_words(&rows, cursor) {
            Now::Asks
        } else if menus::works(&rows, cursor, view.title()) {
            Now::Works
        } else if !box_is_empty(view) {
            Now::Holds
        } else {
            Now::Rests
        }
    }

    async fn act(&self, person: u64, wish: &Wish) -> Did {
        match wish {
            Wish::Say { text, files, .. } => {
                let _typing = self.typing.lock().await;
                self.say(On::Person { person }, text, files).await
            }
            Wish::Run { button, .. } => match button.as_str() {
                "escape" => self.press(person, b"\x1b").await,
                "quit" => match self.now(&self.cx.screen()) {
                    Now::Rests => self.press(person, b"\x04").await,
                    _ => no(Why::NotNow, "Stop Codex first, or clear what is typed in its box."),
                },
                _ => no(
                    Why::Unsupported,
                    "Nothing was sent. This Codex shows only in Terminal: \
                    type it there.",
                ),
            },
            // A message from when it was followed.
            Wish::SendHeld { item, .. } => {
                self.cx.hold(item);
                no(
                    Why::NotNow,
                    "Nothing was sent. This Codex shows only in Terminal: type it \
                    there.",
                )
            }
            _ => Did::Plain,
        }
    }

    async fn press(&self, person: u64, key: &[u8]) -> Did {
        // It spins while it works, so all that has to be as it was is the line with the cursor.
        let view = self.cx.screen();
        let only = view.only([view.cursor().0]);
        let how = Type { on: On::Person { person }, only, ..Type::default() };
        typed(self.cx.type_if(key, how).await)
    }

    /// Words are typed only while it rests, so that no approval can come before their Enter, and
    /// Enter follows once its box still holds just them.
    async fn say(&self, on: On, text: &str, files: &[FileRef]) -> Did {
        let words = match self.words(text, files) {
            Ok(words) => words,
            Err(why) => return self.refuse(Why::Unsupported, why),
        };
        let view = match self.free_box(&on).await {
            Ok(view) => view,
            Err(now) => return self.refuse(Why::NotNow, now.why_not().unwrap_or_default()),
        };
        if words.contains(['\n', '\t']) && !view.bracketed_paste() {
            // Its first line would go by itself.
            return self.refuse(Why::Unsupported, "This Codex takes only one line at a time.");
        }
        let desk = self.cx.desk().keys;
        let mut only = the_box(&view);
        only.desk = Some(desk);
        let how = Type { on: on.clone(), words: true, only, ..Type::default() };
        match self.cx.type_if(words.as_bytes(), how).await {
            Typed::Read => {}
            Typed::No { why } => return not_typed(why),
            Typed::Part { .. } | Typed::Unknown => {
                self.state.borrow_mut().left = Some((words, desk));
                let text = "Codex got only a part of your words, and no Enter. Look in Terminal.";
                return Did::Unsure { text: text.to_owned() };
            }
        }
        self.enter(on, words, desk).await
    }

    /// The Enter after the words. Words that aren't sent are taken out of its box, as the next
    /// message would be typed behind them.
    async fn enter(&self, on: On, words: String, desk: u64) -> Did {
        let holds = |view: &View| {
            let row = cursor_row(view);
            // Its box isn't empty: it holds the words.
            let there = self.now(view) == Now::Holds;
            there && row.is_some_and(|row| menus::box_holds(&view.text_rows(), row, &words))
        };
        sleep(BEFORE_ENTER).await;
        let mut screens = self.cx.screens();
        let until = Instant::now() + SHOWS;
        let shows = async {
            while !holds(&screens.borrow_and_update()) {
                if screens.changed().await.is_err() {
                    return;
                }
            }
            sleep(BEFORE_ENTER).await;
        };
        let _ = timeout_at(until, shows).await;
        let view = self.cx.screen();
        let mut only = the_box(&view);
        only.desk = Some(desk);
        if holds(&view) {
            let how = Type { on: on.clone(), only, ..Type::default() };
            match self.cx.type_if(b"\r", how).await {
                Typed::Read => return Did::Done,
                Typed::No { why: Not::Screen } => {}
                Typed::No { why: Not::Desk } => return desk_typed(),
                Typed::No { why } => {
                    self.state.borrow_mut().left = Some((words, desk));
                    return not_typed(why);
                }
                Typed::Part { .. } | Typed::Unknown => {
                    let text = "Your words are in Codex's box. It may not have read Enter.";
                    return Did::Unsure { text: text.to_owned() };
                }
            }
        }
        // What somebody typed meanwhile can't be told from ours.
        if self.cx.desk().keys != desk {
            return desk_typed();
        }
        match self.now(&self.cx.screen()) {
            // A key now would answer whatever stands in the box's place.
            Now::Asks | Now::Reads | Now::Updates => {
                self.state.borrow_mut().left = Some((words, desk))
            }
            _ => self.erase(&on, &words, desk).await,
        }
        no(Why::NotNow, "Not sent: Codex showed something else before Enter. Send it again.")
    }

    /// Its box, empty. What we left there before is taken out, if nobody has typed since.
    async fn free_box(&self, on: &On) -> Result<std::sync::Arc<View>, Now> {
        let view = self.cx.screen();
        let now = self.now(&view);
        let left = self.state.borrow().left.clone();
        let Some((words, desk)) = left.filter(|_| now == Now::Holds) else {
            return if now == Now::Rests { Ok(view) } else { Err(now) };
        };
        let ours = cursor_row(&view)
            .is_some_and(|row| menus::box_holds(&view.text_rows(), row, &words))
            && self.cx.desk().keys == desk;
        self.state.borrow_mut().left = None;
        if !ours {
            return Err(now);
        }
        self.erase(on, &words, desk).await;
        let mut screens: watch::Receiver<_> = self.cx.screens();
        let until = Instant::now() + SHOWS;
        loop {
            let view = screens.borrow_and_update().clone();
            if self.now(&view) == Now::Rests {
                return Ok(view);
            }
            if !matches!(timeout_at(until, screens.changed()).await, Ok(Ok(()))) {
                return Err(self.now(&self.cx.screen()));
            }
        }
    }

    /// Ctrl+U, Codex's key to delete back to the start of a line, for each line that was typed and
    /// each break between them. It takes only what stands before the cursor, and nothing where
    /// nothing does.
    async fn erase(&self, on: &On, words: &str, desk: u64) {
        let keys = vec![0x15; 2 * words.split(['\n', '\r']).count()];
        let mut only = the_box(&self.cx.screen());
        only.desk = Some(desk);
        let how = Type { on: on.clone(), only, ..Type::default() };
        if self.cx.type_if(&keys, how).await != Typed::Read {
            self.state.borrow_mut().left = Some((words.to_owned(), desk));
        }
    }

    /// What to type. Codex reads the paths that it is given, so it gets those that the words don't
    /// name too.
    fn words(&self, text: &str, files: &[FileRef]) -> Result<String, &'static str> {
        let several = self.cx.screen().bracketed_paste();
        if files.iter().any(|file| file.path.contains(['\n', '\r', '\x1b'])) {
            return Err("A file with that name can't be typed. Rename it first.");
        }
        let mut words = with_files(text, files, |file| quoted(&file.path));
        for file in files {
            let quoted = quoted(&file.path);
            if !words.contains(&quoted) {
                if !words.is_empty() {
                    // Without pastes a new line would send each on its own.
                    words.push(if several { '\n' } else { ' ' });
                }
                words.push_str(&quoted);
            }
        }
        let mut words = words.trim_end().to_owned();
        if let Some(why) = menus::cant_type(&words) {
            return Err(why);
        }
        // Over a last word that names a file or a skill, Codex opens a list, and Enter picks
        // from it. A space closes the list.
        if words.split_whitespace().next_back().is_some_and(|last| last.starts_with(['@', '$'])) {
            words.push(' ');
        }
        Ok(words)
    }

    fn refuse(&self, why: Why, text: &str) -> Did {
        no(why, text)
    }
}

/// A path as it stands among words: in quotes where it has a space or more.
fn quoted(path: &str) -> String {
    let plain = |letter: char| letter.is_alphanumeric() || "/\\._-:~+@%,".contains(letter);
    match path.chars().all(plain) {
        true => path.to_owned(),
        false if path::here().0 == kr_plugin::api::Os::Windows => format!("\"{path}\""),
        false => format!("'{}'", path.replace('\'', "'\\''")),
    }
}

fn typed(typed: Typed) -> Did {
    match typed {
        Typed::Read => Did::Done,
        Typed::No { why } => not_typed(why),
        Typed::Part { .. } | Typed::Unknown => {
            Did::Unsure { text: "Codex may not have read that key.".to_owned() }
        }
    }
}

fn not_typed(why: Not) -> Did {
    match why {
        Not::Gone => no(Why::Gone, "Codex isn't in front any more."),
        Not::Desk => desk_typed(),
        Not::Stopped => no(Why::NotNow, "You stopped Codex before this was sent."),
        Not::Never => no(Why::Unsupported, "Do that at the computer."),
        _ => no(Why::NotNow, "The screen changed. Try again."),
    }
}

fn desk_typed() -> Did {
    let why = "Not sent: something was typed at the computer just then. Your words may be in \
               Codex's box there.";
    no(Why::NotNow, why)
}

/// The rows of its box: that with the cursor is enough, as all else may change while it rests.
fn the_box(view: &View) -> kr_plugin::api::Only {
    view.only([view.cursor().0])
}

/// The row of the cursor, where it shows.
fn cursor_row(view: &View) -> Option<usize> {
    view.cursor_shown().then(|| view.cursor().0.into())
}

fn box_is_empty(view: &View) -> bool {
    let (row, column) = view.cursor();
    let at = (row.into(), column.into());
    view.cursor_shown() && menus::box_is_empty(&view.text_rows(), at, view.faint_from(row, column))
}

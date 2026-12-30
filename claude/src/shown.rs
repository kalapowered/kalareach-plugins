// SPDX-License-Identifier: Apache-2.0

//! The screen of Claude Code as it is now, and its keyboard.

use crate::screen;
use kr_plugin::api::{Not, Only, Os, Type, Typed};
use kr_plugin::sync::{Mutex, OwnedMutexGuard};
use kr_plugin::time::{Duration, Instant, sleep};
use kr_plugin::{Cx, Keyboard, path};
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

/// How long what is typed may wait for the keyboard. A person's wish has 40 seconds in all.
const TURN: Duration = Duration::from_secs(30);
/// The time between two pictures of the screen.
pub const PICTURE: Duration = Duration::from_millis(40);
/// How long a key waits for a moment in which the rows that it is for stand still.
const STILL: Duration = Duration::from_secs(2);

/// What is typed is for this, and ends with it.
#[derive(Clone, Debug)]
pub enum On {
    /// A person's wish.
    Person { person: u64 },
    /// The answer to a question.
    Answer { ask: String },
    /// The person's last Stop, until they wish or type something: only the key that stops.
    Stop,
}

#[derive(Clone)]
pub struct Screen {
    cx: Cx,
    /// The rows of the last picture that was looked at, by its number.
    rows: Rc<RefCell<(u64, Rc<Vec<String>>)>>,
    /// The last message, as `screen::prompt` read it when Enter was pressed on it.
    pub last: Rc<RefCell<Option<String>>>,
    /// Claude Code has ended.
    pub ended: Rc<Cell<bool>>,
    /// Held while something is typed, so that two things never mix.
    typing: Arc<Mutex<()>>,
}

impl Screen {
    pub fn new(cx: Cx) -> Screen {
        Screen {
            cx,
            rows: Rc::default(),
            last: Rc::default(),
            ended: Rc::default(),
            typing: Arc::default(),
        }
    }

    pub fn rows(&self) -> Rc<Vec<String>> {
        let view = self.cx.screen();
        let mut last = self.rows.borrow_mut();
        if last.0 != view.picture() {
            let mut rows = view.text_rows();
            if path::here().0 == Os::Windows {
                screen::usual_signs(&mut rows);
            }
            *last = (view.picture(), Rc::new(rows));
        }
        Rc::clone(&last.1)
    }

    pub fn picture(&self) -> u64 {
        self.cx.screen().picture()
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

    /// Waits until nothing else types. None if that takes too long.
    pub async fn turn(&self, on: On) -> Option<Turn> {
        let ours = Arc::clone(&self.typing).lock_owned().await;
        let keyboard = self.cx.keyboard(TURN).await?;
        Some(Turn { screen: self.clone(), on, _keyboard: keyboard, _ours: ours })
    }
}

/// The keyboard is ours for as long as this is kept.
pub struct Turn {
    screen: Screen,
    on: On,
    _keyboard: Keyboard,
    _ours: OwnedMutexGuard<()>,
}

impl Deref for Turn {
    type Target = Screen;

    fn deref(&self) -> &Screen {
        &self.screen
    }
}

impl Turn {
    /// Types keys for this Claude Code and nothing else, for what it shows now. False once it reads
    /// no more: what it hadn't read is gone then, and no shell behind it gets it.
    pub async fn press(&self, keys: &[u8]) -> bool {
        self.press_on(keys, |_| true).await.is_ok()
    }

    /// The same, as long as this is so. It is looked at once more in the step in which the key is
    /// typed: by the rows that say what would take it.
    pub async fn press_on(&self, keys: &[u8], so: impl Fn(&[String]) -> bool) -> Result<(), Not> {
        let end = Instant::now() + STILL;
        loop {
            let rows = self.rows();
            if !so(&rows) {
                return Err(Not::Screen);
            }
            match self.type_as(keys, Type { only: self.stands(&rows), ..Type::default() }).await {
                Typed::Read => return Ok(()),
                Typed::No { why: Not::Screen } if Instant::now() < end => sleep(PICTURE).await,
                Typed::No { why } => return Err(why),
                Typed::Part { .. } | Typed::Unknown => return Err(Not::Late),
            }
        }
    }

    /// Types words into the prompt that these rows show. A dialog that opens meanwhile ends it.
    pub async fn write(&self, words: &str, unless: Vec<String>) -> Typed {
        let end = Instant::now() + STILL;
        loop {
            let only = self.stands(&self.rows());
            let unless = unless.clone();
            let how = Type { words: true, by_hand: true, only, unless, ..Type::default() };
            match self.type_as(words.as_bytes(), how).await {
                Typed::No { why: Not::Screen } if Instant::now() < end => sleep(PICTURE).await,
                typed => return typed,
            }
        }
    }

    async fn type_as(&self, bytes: &[u8], how: Type) -> Typed {
        let person = match &self.on {
            On::Person { person } => Some(*person),
            On::Answer { .. } | On::Stop => None,
        };
        self.cx.type_if(bytes, Type { person, ..how }).await
    }

    /// The rows that say what takes a key now, as they stand on the screen itself.
    fn stands(&self, rows: &[String]) -> Only {
        let view = self.cx.screen();
        let at = screen::takes_keys(rows).into_iter().filter_map(|at| u16::try_from(at).ok());
        Only { rows: at.map(|at| (at, view.row(at).to_owned())).collect(), ..Only::default() }
    }
}

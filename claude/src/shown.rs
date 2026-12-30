// SPDX-License-Identifier: Apache-2.0

//! The screen of Claude Code as it is now, and its keyboard.

use crate::screen;
use kr_plugin::api::{Not, Os, Type, Typed};
use kr_plugin::sync::Mutex;
use kr_plugin::{Cx, Keyboard, path};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// How long what is typed may wait for the keyboard. A person's wish has 40 seconds in all.
const TURN: Duration = Duration::from_secs(30);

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

/// The keyboard is ours for as long as this is kept.
pub struct Turn {
    _ours: kr_plugin::sync::OwnedMutexGuard<()>,
    _keyboard: Keyboard,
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
    pub async fn turn(&self) -> Option<Turn> {
        let ours = Arc::clone(&self.typing).lock_owned().await;
        let keyboard = self.cx.keyboard(TURN).await?;
        Some(Turn { _ours: ours, _keyboard: keyboard })
    }

    /// Types keys for this Claude Code and nothing else. False once it reads no more: what it
    /// hadn't read is gone then, and no shell behind it gets it.
    pub async fn press(&self, keys: &[u8]) -> bool {
        self.type_as(keys, Type::default()).await.is_ok()
    }

    /// The same for more than keys, or with a guard. Says why nothing more was typed.
    pub async fn type_as(&self, bytes: &[u8], how: Type) -> Result<(), Not> {
        match self.cx.type_if(bytes, how).await {
            Typed::Read => Ok(()),
            Typed::No { why } => Err(why),
            Typed::Part { .. } | Typed::Unknown => Err(Not::Late),
        }
    }
}

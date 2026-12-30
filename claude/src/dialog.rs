// SPDX-License-Identifier: Apache-2.0

//! Something on the screen that waits for a key, and no hook says what. `kr` shows a phone that
//! piece of the screen once it has stood still, and types the key that a person presses on it.

use crate::first_start;
use kr_plugin::Cx;
use kr_plugin::api::Card;
use kr_plugin::text::dialog_keys;
use kr_plugin::time::{Duration, Instant};

/// How long `kr` lets it stand before a phone hears of it: a program draws a screen in pieces.
const STANDS: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub struct Dialog {
    since: Option<Instant>,
    /// What `kr` has of it: the picture, its rows and words, and whether only Esc is offered.
    told: Option<(u64, String, bool)>,
}

impl Dialog {
    /// Something waits, whether or not a phone has it yet.
    pub fn waits(&self) -> bool {
        self.since.is_some()
    }

    /// A phone has it by now.
    pub fn up(&self) -> bool {
        self.since.is_some_and(|since| since.elapsed() >= STANDS)
    }

    /// Its card comes when it has waited a moment.
    pub fn coming(&self) -> bool {
        self.waits() && !self.up()
    }

    /// `cut`: the top of what waits has left the screen, so nothing may be said yes to.
    pub fn look(&mut self, cx: &Cx, picture: u64, rows: &[String], text: &str, cut: bool) {
        self.since.get_or_insert_with(Instant::now);
        let new = (picture, text.to_owned(), cut);
        if self.told.as_ref() == Some(&new) {
            return;
        }
        let shown = first_start::card(rows);
        if shown.is_empty() {
            return;
        }
        let texts: Vec<_> = shown.iter().map(|at| rows[*at].as_str()).collect();
        let keys = dialog_keys(&texts);
        let rows = shown.into_iter().filter_map(|at| u16::try_from(at).ok()).collect();
        cx.card(Some(Card { picture, rows, text: text.to_owned(), keys, only_back: cut }));
        self.told = Some(new);
    }

    /// Nothing waits any more.
    pub fn close(&mut self, cx: &Cx) {
        self.since = None;
        if self.told.take().is_some() {
            cx.card(None);
        }
    }
}

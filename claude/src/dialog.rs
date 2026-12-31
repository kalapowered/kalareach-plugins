// SPDX-License-Identifier: Apache-2.0

//! Something on the screen that waits for a key, and no hook says what, or a page that the person
//! opened. `kr` shows a phone that piece of the screen once it has stood still, and types the key that
//! a person presses on it.

use crate::page::Page;
use crate::{first_start, pane, screen};
use kr_plugin::Cx;
use kr_plugin::api::Card;
use kr_plugin::text::dialog_keys;
use kr_plugin::time::{Duration, Instant};
use std::collections::BTreeMap;

/// How long `kr` lets it stand before a phone hears of it: a program draws a screen in pieces.
pub const STANDS: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub struct Dialog {
    since: Option<Instant>,
    /// What `kr` has of it: the picture, its rows and words, and whether only Esc is offered.
    told: Option<(u64, String, bool)>,
    /// The name of the page that it is, where nothing waits.
    page: Option<&'static str>,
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

    /// Why nothing else can be typed while it is there.
    pub fn why(&self) -> &'static str {
        if self.page.is_some() {
            "A page of Claude Code is open. Close it first."
        } else {
            "Claude Code asks something in Terminal. Answer that first."
        }
    }

    pub fn page(&self) -> Option<&'static str> {
        self.page
    }

    /// A phone has the page of this picture.
    pub fn reads_on(&self, picture: u64) -> bool {
        self.page.is_some() && self.told.as_ref().is_some_and(|(told, ..)| *told == picture)
    }

    /// The person reads a page.
    pub fn reads(&mut self, cx: &Cx, picture: u64, page: Page) {
        self.since.get_or_insert_with(Instant::now);
        self.page = Some(page.name);
        let new = (picture, page.name.to_owned(), false);
        if self.told.as_ref() != Some(&new) {
            let Page { name, rows, lines, more } = page;
            cx.card(Some(kr_plugin::page::card(picture, name, rows, lines, &more)));
            self.told = Some(new);
        }
    }

    /// `cut`: the top of what waits has left the screen, so nothing may be said yes to.
    pub fn look(&mut self, cx: &Cx, picture: u64, rows: &[String], text: &str, cut: bool) {
        self.since.get_or_insert_with(Instant::now);
        self.page = None;
        let new = (picture, text.to_owned(), cut);
        if self.told.as_ref() == Some(&new) {
            return;
        }
        // `kr` types a key only while the rows of the card read as they did.
        let mut shown = first_start::card(rows);
        shown.retain(|at| !screen::turns(&rows[*at]));
        if shown.is_empty() {
            return;
        }
        let texts: Vec<_> = shown.iter().map(|at| rows[*at].as_str()).collect();
        let mut keys = dialog_keys(&texts);
        // `kr` would show the rows as they are, with the changes in the pane between the words.
        let left = pane::left_out(&cx.screen()).unwrap_or_default();
        let mut says: Vec<_> = shown.iter().filter_map(|at| left.get(*at).cloned()).collect();
        let mut types = BTreeMap::new();
        let read = || texts.iter().map(|row| (*row).to_owned()).collect();
        let over = if says.is_empty() { read() } else { says.clone() };
        let of_helper = || helper_asks(&over).unwrap_or_default();
        let text = if text.is_empty() { of_helper() } else { text.to_owned() };
        if let Some((over, can_go)) = over_draft(over) {
            says = over;
            keys.retain(|key| key == "esc" || key == "enter" && can_go);
            types.extend(can_go.then(|| ("enter".to_owned(), vec!["ctrl+s".to_owned()])));
        }
        let rows = shown.into_iter().filter_map(|at| u16::try_from(at).ok()).collect();
        let (only_back, page) = (cut, None);
        cx.card(Some(Card { picture, rows, says, text, keys, types, only_back, page }));
        self.told = Some(new);
    }

    /// Nothing waits any more.
    pub fn close(&mut self, cx: &Cx) {
        self.since = None;
        self.page = None;
        if self.told.take().is_some() {
            cx.card(None);
        }
    }
}

/// What a subagent asks for in its dialog, in a line for the lock screen: the title says that it is a
/// subagent's.
fn helper_asks(rows: &[String]) -> Option<String> {
    let mut rows = rows.iter().map(|row| row.trim()).filter(|row| !row.is_empty());
    let (title, _) = rows.next()?.split_once(" · from the ")?;
    let title = title.trim();
    let is_rule = |row: &&str| row.starts_with('╌');
    if !title.ends_with("command") && title != "Monitor" {
        // A file stands right above its change, below why a hook of the person's own asks.
        let below: Vec<_> = rows.collect();
        let of = match below.iter().position(is_rule) {
            Some(rule) => below[..rule].last(),
            None => below.first(),
        };
        return Some(match of {
            Some(of) => format!("A subagent asks: {title}, {of}"),
            None => format!("A subagent asks: {title}"),
        });
    }
    // The command stands between two rules, below what the model says that it does.
    let mut command = rows.skip_while(|row| !is_rule(row)).skip(1).take_while(|row| !is_rule(row));
    let first = command.next()?;
    let more = if command.next().is_some() { " …" } else { "" };
    Some(format!("A subagent wants to run: {first}{more}"))
}

/// A dialog over a message that somebody has half typed at the desk. Claude Code adds every key to that
/// message, and Enter sends it: only Esc and Ctrl-S do something for the dialog. What a phone reads,
/// and whether the message can be put aside: one can be at a time.
fn over_draft(mut rows: Vec<String>) -> Option<(Vec<String>, bool)> {
    let at = rows.iter().rposition(|row| row.trim_start().starts_with("Send or clear your"))?;
    let words = rows[at..].join(" ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // A command can say some of this too, but there the choices follow.
    if !words.starts_with("Send or clear your message to answer")
        || !words.ends_with("esc to decline")
    {
        return None;
    }
    let can_go = words.contains("ctrl+s to stash");
    rows.truncate(at);
    let says = match can_go {
        true => " A half-typed message is in the way. Enter puts it aside, Esc says no.",
        false => " A half-typed message is in the way. Answer at the computer. Esc says no.",
    };
    rows.push(says.to_owned());
    Some((rows, can_go))
}

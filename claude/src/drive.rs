// SPDX-License-Identifier: Apache-2.0

//! Changes the mode, the model, the effort or Ultracode by the keys that a person would press, and
//! looks at the screen after each. The model and effort pickers can change one session only;
//! `/model name` would change the person's saved choice.

use crate::say::{self, How, Said};
use crate::screen;
use crate::shown::Turn;
use kr_plugin::time::{Duration, sleep};

const SHIFT_TAB: &[u8] = b"\x1b[Z";
const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const RIGHT: &[u8] = b"\x1b[C";
const LEFT: &[u8] = b"\x1b[D";
const ESC: &[u8] = b"\x1b";
/// How long the screen may take to show what a key did.
const DRAW: Duration = Duration::from_secs(3);

/// Only as long as this is so: what comes up meanwhile can take the same key for a yes.
async fn press(screen: &Turn, key: &[u8], so: impl Fn(&[String]) -> bool) -> Option<()> {
    // A picture that is only half drawn doesn't have it.
    screen.until(DRAW, &so).await.then_some(())?;
    screen.press_on(key, so).await.ok()?;
    // One key at a time, or Claude Code takes them for a paste.
    sleep(Duration::from_millis(30)).await;
    Some(())
}

/// Goes round the modes until the footer shows the one that is wanted. Gives the one that was on.
pub async fn mode(screen: &Turn, want: &str) -> Option<&'static str> {
    let from = screen.seen(DRAW, screen::mode).await?;
    let mut now = from;
    for _ in 0..screen::MODES.len() {
        if now == want {
            return Some(from);
        }
        // In a question about an edit this key is "yes, and don't ask again".
        let is_on = |rows: &[String]| screen::mode(rows) == Some(now) && screen::input(rows);
        press(screen, SHIFT_TAB, is_on).await?;
        now = screen.seen(DRAW, |rows| screen::mode(rows).filter(|mode| *mode != now)).await?;
    }
    None
}

/// Whatever went wrong in a picker, it is closed again: a person's next words would go into it. Not
/// what may have come in its place, where Esc is a no.
async fn closed(
    screen: &Turn,
    worked: Option<()>,
    is_open: impl Fn(&[String]) -> bool,
) -> Option<()> {
    if worked.is_none() {
        let is_open = |rows: &[String]| is_open(rows) || screen::asks_to_switch(rows);
        let _ = screen.press_on(ESC, is_open).await;
    }
    worked
}

/// Opens a picker by its command.
async fn open(screen: &Turn, command: &str, at: How) -> Option<()> {
    let said = say::message(screen, None, command, &[], at).await;
    matches!(said, Said::Sent).then_some(())
}

/// Picks the model with this name, for this session.
pub async fn model(screen: &Turn, name: &str, at: How) -> Option<()> {
    open(screen, "/model", at).await?;
    let picked = pick_model(screen, name).await;
    closed(screen, picked, |rows| screen::models(rows).is_some()).await
}

async fn pick_model(screen: &Turn, name: &str) -> Option<()> {
    let (names, at) = screen.seen(DRAW, screen::models).await?;
    let want = names.iter().position(|row| row == name)?;
    let key = if want > at { DOWN } else { UP };
    // A question in its place has numbered rows too.
    let offers = |rows: &[String]| {
        screen::models(rows).is_some_and(|(names, _)| names.iter().any(|row| row == name))
    };
    for _ in 0..want.abs_diff(at) {
        press(screen, key, offers).await?;
    }
    let is_on = |rows: &[String]| screen::models(rows).is_some_and(|(names, at)| names[at] == name);
    for_this_session(screen, is_on).await
}

/// Takes what the picker stands on, for this session. With a conversation that has to be read
/// again for it, Claude Code asks whether it really should, and the person has said so.
async fn for_this_session(screen: &Turn, is_on: impl Fn(&[String]) -> bool) -> Option<()> {
    screen.until(DRAW, &is_on).await.then_some(())?;
    press(screen, b"s", is_on).await?;
    let asks = screen
        .seen(DRAW, |rows| {
            if screen::asks_to_switch(rows) {
                return Some(true);
            }
            screen::mode(rows).map(|_| false)
        })
        .await?;
    if asks {
        // Whatever else may have come over it, such as what to do at a limit.
        screen.press_on(b"\r", screen::asks_to_switch).await.ok()?;
        screen.seen(DRAW, screen::mode).await?;
    }
    Some(())
}

/// Turns Ultracode on or off, for this session. Claude Code takes this while it works, too.
pub async fn ultracode(screen: &Turn, on: bool, at: How) -> Option<()> {
    let command = if on { "/effort ultracode" } else { "/effort ultracode off" };
    open(screen, command, at).await?;
    let did = |rows: &[String]| {
        let is = screen::ultracode(rows) == Some(on);
        if is { Some(true) } else { screen::no_ultracode(rows).map(|_| false) }
    };
    screen.seen(DRAW, did).await?.then_some(())
}

/// Picks the effort, for this session.
pub async fn effort(screen: &Turn, level: &str, at: How) -> Option<()> {
    let want = screen::EFFORTS.iter().position(|one| *one == level)?;
    open(screen, "/effort", at).await?;
    let picked = pick_effort(screen, want).await;
    closed(screen, picked, |rows| screen::effort(rows).is_some()).await
}

async fn pick_effort(screen: &Turn, want: usize) -> Option<()> {
    let at = screen.seen(DRAW, screen::effort).await?;
    let key = if want > at { RIGHT } else { LEFT };
    for _ in 0..want.abs_diff(at) {
        press(screen, key, |rows| screen::effort(rows).is_some()).await?;
    }
    for_this_session(screen, |rows| screen::effort(rows) == Some(want)).await
}

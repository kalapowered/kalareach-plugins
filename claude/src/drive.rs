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

async fn press(screen: &Turn, key: &[u8]) -> Option<()> {
    screen.press(key).await.then_some(())?;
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
        press(screen, SHIFT_TAB).await?;
        now = screen.seen(DRAW, |rows| screen::mode(rows).filter(|mode| *mode != now)).await?;
    }
    None
}

/// Whatever went wrong in a picker, it is closed again: a person's next words would go into it.
async fn closed(screen: &Turn, worked: Option<()>) -> Option<()> {
    if worked.is_none() && screen::panel(&screen.rows()).is_some() {
        press(screen, ESC).await;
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
    closed(screen, pick_model(screen, name).await).await
}

async fn pick_model(screen: &Turn, name: &str) -> Option<()> {
    let (names, at) = screen.seen(DRAW, screen::models).await?;
    let want = names.iter().position(|row| row == name)?;
    let key = if want > at { DOWN } else { UP };
    for _ in 0..want.abs_diff(at) {
        press(screen, key).await?;
    }
    screen.seen(DRAW, |rows| screen::models(rows).filter(|(_, at)| *at == want)).await?;
    for_this_session(screen).await
}

/// Takes what the picker stands on, for this session. With a conversation that has to be read
/// again for it, Claude Code asks whether it really should, and the person has said so.
async fn for_this_session(screen: &Turn) -> Option<()> {
    press(screen, b"s").await?;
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
    closed(screen, pick_effort(screen, want).await).await
}

async fn pick_effort(screen: &Turn, want: usize) -> Option<()> {
    let at = screen.seen(DRAW, screen::effort).await?;
    let key = if want > at { RIGHT } else { LEFT };
    for _ in 0..want.abs_diff(at) {
        press(screen, key).await?;
    }
    screen.seen(DRAW, |rows| screen::effort(rows).filter(|at| *at == want)).await?;
    for_this_session(screen).await
}

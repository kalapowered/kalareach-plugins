// SPDX-License-Identifier: Apache-2.0

//! Changes the mode, the model, the effort or Ultracode by the keys that a person would press, and
//! looks at the screen after each. The model and effort pickers can change one session only;
//! `/model name` would change the person's saved choice.

use crate::say::{self, How, Said};
use crate::screen;
use crate::shown::Screen;
use kr_plugin::time::{Duration, Instant, sleep};

const SHIFT_TAB: &[u8] = b"\x1b[Z";
const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const RIGHT: &[u8] = b"\x1b[C";
const LEFT: &[u8] = b"\x1b[D";
const ESC: &[u8] = b"\x1b";
/// How long the screen may take to show what a key did.
const DRAW: Duration = Duration::from_secs(3);

/// Looks until the screen says something, and gives that.
async fn seen<T>(screen: &Screen, look: impl Fn(&[String]) -> Option<T>) -> Option<T> {
    let end = Instant::now() + DRAW;
    loop {
        if let Some(found) = look(&screen.rows()) {
            return Some(found);
        }
        if Instant::now() > end {
            return None;
        }
        sleep(Duration::from_millis(40)).await;
    }
}

async fn press(screen: &Screen, key: &[u8]) -> Option<()> {
    screen.press(key).await.then_some(())?;
    // One key at a time, or Claude Code takes them for a paste.
    sleep(Duration::from_millis(30)).await;
    Some(())
}

/// Goes round the modes until the footer shows the one that is wanted. Gives the one that was on.
pub async fn mode(screen: &Screen, want: &str) -> Option<&'static str> {
    let from = seen(screen, screen::mode).await?;
    let mut now = from;
    for _ in 0..screen::MODES.len() {
        if now == want {
            return Some(from);
        }
        press(screen, SHIFT_TAB).await?;
        now = seen(screen, |rows| screen::mode(rows).filter(|mode| *mode != now)).await?;
    }
    None
}

/// Opens a picker by its command.
async fn open(screen: &Screen, command: &str, at: How) -> Option<()> {
    let said = say::message(screen, command, &[], at).await;
    matches!(said, Said::Sent).then_some(())
}

/// Picks the model with this name, for this session.
pub async fn model(screen: &Screen, name: &str, at: How) -> Option<()> {
    open(screen, "/model", at).await?;
    let (names, at) = seen(screen, screen::models).await?;
    let Some(want) = names.iter().position(|row| row == name) else {
        press(screen, ESC).await?;
        return None;
    };
    let key = if want > at { DOWN } else { UP };
    for _ in 0..want.abs_diff(at) {
        press(screen, key).await?;
    }
    let there = seen(screen, |rows| screen::models(rows).filter(|(_, at)| *at == want)).await;
    if there.is_none() {
        press(screen, ESC).await?;
        return None;
    }
    for_this_session(screen).await
}

/// Takes what the picker stands on, for this session. With a conversation that has to be read
/// again for it, Claude Code asks whether it really should, and the person has said so.
async fn for_this_session(screen: &Screen) -> Option<()> {
    press(screen, b"s").await?;
    let asks = seen(screen, |rows| {
        if screen::asks_to_switch(rows) {
            return Some(true);
        }
        screen::mode(rows).map(|_| false)
    })
    .await?;
    if asks {
        press(screen, b"\r").await?;
        seen(screen, screen::mode).await?;
    }
    Some(())
}

/// Turns Ultracode on or off, for this session. Claude Code takes this while it works, too.
pub async fn ultracode(screen: &Screen, on: bool, at: How) -> Option<()> {
    let command = if on { "/effort ultracode" } else { "/effort ultracode off" };
    open(screen, command, at).await?;
    seen(screen, |rows| screen::ultracode(rows).filter(|is| *is == on)).await.map(|_| ())
}

/// Picks the effort, for this session.
pub async fn effort(screen: &Screen, level: &str, at: How) -> Option<()> {
    let want = screen::EFFORTS.iter().position(|one| *one == level)?;
    open(screen, "/effort", at).await?;
    let at = seen(screen, screen::effort).await?;
    let key = if want > at { RIGHT } else { LEFT };
    for _ in 0..want.abs_diff(at) {
        press(screen, key).await?;
    }
    let there = seen(screen, |rows| screen::effort(rows).filter(|at| *at == want)).await;
    if there.is_none() {
        press(screen, ESC).await?;
        return None;
    }
    for_this_session(screen).await
}

// SPDX-License-Identifier: Apache-2.0

//! An OpenCode that we can't follow: another version, or one that runs without our part.

use crate::palette;
use crate::screen;
use kr_plugin::api::talk::Why;
use kr_plugin::api::{Card, Did, On, Type, Typed, Wish};
use kr_plugin::time::{Duration, sleep};
use kr_plugin::{Cx, Event, Events, no};
use std::collections::BTreeMap;

/// Between two of the same key, so that OpenCode reads both.
const BETWEEN: Duration = Duration::from_millis(150);

/// Runs until it has ended.
pub async fn run(cx: &Cx, events: &mut Events) {
    cx.commands(palette::unfollowed());
    cx.can_queue(false);
    cx.takes_files(false);
    // Words for it needn't wait any longer to be refused.
    cx.ready(true);
    let mut shown = false;
    look(cx, &mut shown);
    while let Some(event) = events.next().await {
        match event {
            Event::Person { id, wish, done, .. } => {
                done.send(act(cx, id, &wish).await);
            }
            Event::Screen => look(cx, &mut shown),
            Event::Ended => return,
            _ => {}
        }
    }
}

/// `shown`: whether a phone has a card.
fn look(cx: &Cx, shown: &mut bool) {
    let card = dialog(cx);
    if std::mem::replace(shown, card.is_some()) || *shown {
        cx.card(card);
    }
}

/// A question of it, which nothing but the screen says. Which choice is taken shows in colour
/// alone, and a card has none: from there it can only be dismissed.
pub fn dialog(cx: &Cx) -> Option<Card> {
    let view = cx.screen();
    let rows = view.text_rows();
    let rows = screen::dialog(&rows, view.cursor_shown())?;
    Some(Card {
        picture: view.picture(),
        rows: rows.filter_map(|row| u16::try_from(row).ok()).collect(),
        text: "Answer this one in the terminal.".to_owned(),
        keys: vec!["esc".to_owned()],
        only_back: true,
        says: Vec::new(),
        types: BTreeMap::new(),
    })
}

async fn act(cx: &Cx, person: u64, wish: &Wish) -> Did {
    // OpenCode asks for a second Esc before it stops a turn. Ctrl+C would do too, but where nothing
    // runs any more it ends OpenCode.
    let mut twice = false;
    let keys: &[u8] = match wish {
        Wish::Stop => {
            twice = true;
            b"\x1b"
        }
        Wish::Run { button, .. } => match button.as_str() {
            "escape" => b"\x1b",
            "stop" => {
                twice = true;
                b"\x1b"
            }
            "quit" => b"\x04",
            _ => return only_in_the_terminal(),
        },
        Wish::Say { .. } | Wish::SendHeld { .. } => {
            if let Wish::SendHeld { item, .. } = wish {
                cx.hold(item);
            }
            return only_in_the_terminal();
        }
        _ => return Did::Plain,
    };
    // Whatever `kr` says to that, it has pressed nothing: our manifest names no key.
    cx.on_it(person).await;
    let first = press(cx, person, keys).await;
    if !twice || !matches!(first, Did::Done) {
        return first;
    }
    // Two at once would be another key.
    sleep(BETWEEN).await;
    match press(cx, person, keys).await {
        // One alone may have closed a dialog, and stops nothing.
        Did::No { .. } => {
            Did::Unsure { text: "OpenCode may go on. Look at the terminal.".to_owned() }
        }
        second => second,
    }
}

async fn press(cx: &Cx, person: u64, keys: &[u8]) -> Did {
    // It spins while it works, so all that has to be as it was is the line with the cursor.
    let view = cx.screen();
    let only = view.only([view.cursor().0]);
    match cx.type_if(keys, Type { on: On::Person { person }, only, ..Type::default() }).await {
        Typed::Read => Did::Done,
        Typed::No { .. } => no(Why::NotNow, "The screen changed. Try again."),
        Typed::Part { .. } | Typed::Unknown => {
            Did::Unsure { text: "OpenCode may not have read that key.".to_owned() }
        }
    }
}

fn only_in_the_terminal() -> Did {
    let why = "Nothing was sent: KalaReach can't follow this OpenCode. Type it in the terminal.";
    no(Why::Unsupported, why)
}

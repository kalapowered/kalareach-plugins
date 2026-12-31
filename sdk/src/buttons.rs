// SPDX-License-Identifier: Apache-2.0

//! The buttons of a program on the phone, for [`Cx::commands`](crate::Cx::commands).

use crate::api::Did;
use crate::api::talk::{Choice, Does, PaletteCommand, Why};
use crate::no;

/// A button. `hint`: what it is in the terminal, "/model".
pub fn button(id: &str, name: &str, hint: &str, icon: &str) -> PaletteCommand {
    let [id, name, hint, icon] = [id, name, hint, icon].map(str::to_owned);
    PaletteCommand { id, name, hint, icon, does: Does::Run, order: 0 }
}

/// A button that asks for a line of text first.
pub fn fill(id: &str, name: &str, hint: &str, icon: &str, ask: &str) -> PaletteCommand {
    PaletteCommand { does: Does::Fill { hint: ask.to_owned() }, ..button(id, name, hint, icon) }
}

/// A button that shows choices first.
pub fn pick(id: &str, name: &str, hint: &str, icon: &str, choices: Vec<Choice>) -> PaletteCommand {
    PaletteCommand { does: Does::Pick { choices, now: None }, ..button(id, name, hint, icon) }
}

/// One of the choices of such a button.
pub fn choice(value: &str) -> Choice {
    Choice { id: value.to_owned(), name: value.to_owned(), detail: String::new() }
}

/// The choice of [`new_conversation`].
pub const START: &str = "start";

/// "New conversation" where something was said in this one. It stands right above the message field,
/// so one tap that went astray must not take the conversation away. `left`: how the person gets back
/// to it.
pub fn new_conversation(hint: &str, left: &str) -> PaletteCommand {
    let start = Choice {
        id: START.to_owned(),
        name: "Start a new conversation".to_owned(),
        detail: left.to_owned(),
    };
    pick("new", "New conversation", hint, "new", vec![start])
}

/// The answer to a tap on it that made no choice: that phone still shows the button of before.
pub fn asks_first() -> Did {
    no(Why::NotNow, "Tap New conversation again.")
}

/// The buttons in the order they are given.
pub fn numbered(mut all: Vec<PaletteCommand>) -> Vec<PaletteCommand> {
    for (order, command) in (0..).zip(&mut all) {
        command.order = order;
    }
    all
}

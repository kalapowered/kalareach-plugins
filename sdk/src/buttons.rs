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

/// The choice of a button that [`asks_first`].
pub const START: &str = "start";

/// The button with one choice, and so with a second tap: the row of buttons stands right above the
/// message field, where one tap that went astray must not cost the person anything. `name` and
/// `detail`: the choice, and what it does to the conversation.
pub fn asks_first(button: PaletteCommand, name: &str, detail: &str) -> PaletteCommand {
    let start = Choice { id: START.to_owned(), name: name.to_owned(), detail: detail.to_owned() };
    PaletteCommand { does: Does::Pick { choices: vec![start], now: None }, ..button }
}

/// The answer to a tap on it that made no choice: that phone still shows the button of before.
/// `name`: the button's.
pub fn tap_again(name: &str) -> Did {
    no(Why::NotNow, format!("Tap {name} again."))
}

/// "New conversation" where something was said in this one. `left`: how the person gets back to it.
pub fn new_conversation(hint: &str, left: &str) -> PaletteCommand {
    let new = button("new", "New conversation", hint, "new");
    asks_first(new, "Start a new conversation", left)
}

/// "Summarise" where something was said. `program`: whose conversation it is.
pub fn summarise(program: &str) -> PaletteCommand {
    let detail =
        format!("{program} goes on with a summary only. You can still read everything here.");
    let summarise = button("compact", "Summarise", "/compact", "compact");
    asks_first(summarise, "Summarise the conversation", &detail)
}

/// The buttons in the order they are given.
pub fn numbered(mut all: Vec<PaletteCommand>) -> Vec<PaletteCommand> {
    for (order, command) in (0..).zip(&mut all) {
        command.order = order;
    }
    all
}

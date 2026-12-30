// SPDX-License-Identifier: Apache-2.0

//! The buttons of a program on the phone, for [`Cx::commands`](crate::Cx::commands).

use crate::api::talk::{Choice, Does, PaletteCommand};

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

/// The buttons in the order they are given.
pub fn numbered(mut all: Vec<PaletteCommand>) -> Vec<PaletteCommand> {
    for (order, command) in (0..).zip(&mut all) {
        command.order = order;
    }
    all
}

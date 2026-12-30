// SPDX-License-Identifier: Apache-2.0

//! The buttons for what nano waits for, and their keys.

use crate::screen::{Nano, Prompt};
use kr_plugin::api::talk::PaletteCommand;
use kr_plugin::buttons::{button, fill, numbered};
use kr_plugin::keys;

/// `waits`: a file is to be opened once the open one is saved.
pub fn of(nano: &Nano, waits: bool) -> Vec<PaletteCommand> {
    let cancel = button("cancel", "Cancel", "^C", "");
    numbered(match nano.prompt {
        Prompt::Text => {
            let mut all = vec![
                button("save", "Save", "^O", "save"),
                button("exit", "Exit", "^X", "exit"),
                fill("find", "Find", "^W", "search", "Text to find"),
                button("cut", "Cut line", "^K", ""),
                button("paste", "Paste", "^U", "paste"),
                button("page-up", "Page up", "^Y", ""),
                button("page-down", "Page down", "^V", ""),
                button("justify", "Justify", "^J", ""),
                fill("insert", "Read file", "^R", "", "File name"),
                button("position", "Cursor position", "^C", ""),
                button("spell", "Check spelling", "^T", ""),
                button("help", "Help", "^G", "help"),
                button("up", "Up", "↑", ""),
                button("down", "Down", "↓", ""),
                button("left", "Left", "←", ""),
                button("right", "Right", "→", ""),
                button("word-left", "Word left", "^←", ""),
                button("word-right", "Word right", "^→", ""),
            ];
            if !nano.pico {
                all.insert(7, fill("line", "Go to line", "^_", "", "Line number"));
            }
            if waits {
                all.insert(0, button("save-open", "Save and open", "", "save"));
            }
            all
        }
        Prompt::YesNo => {
            vec![button("yes", "Yes", "Y", "save"), button("no", "No", "N", ""), cancel]
        }
        Prompt::Name => vec![button("ok", "Save", "Enter", "save"), cancel],
        Prompt::Help => vec![
            button("close", "Close help", "^X", "exit"),
            button("page-up", "Page up", "^Y", ""),
            button("page-down", "Page down", "^V", ""),
        ],
        Prompt::Line => vec![button("ok", "OK", "Enter", ""), cancel],
        Prompt::Command => vec![cancel],
    })
}

/// What to type for a button.
pub fn keys(button: &str, value: &str, nano: &Nano, app_cursor: bool) -> Option<Vec<u8>> {
    // What a person wrote is a line for nano to read, and no keys.
    let value: String = value.chars().filter(|letter| !letter.is_control()).collect();
    let typed = |key: &str| key.as_bytes().to_vec();
    Some(match button {
        "save" if !nano.title.is_empty() => typed("\x0f\r"),
        "save" => typed("\x0f"),
        "exit" | "close" => typed("\x18"),
        "find" => typed(&format!("\x17{value}\r")),
        "cut" => typed("\x0b"),
        "paste" => typed("\x15"),
        "page-up" => typed("\x19"),
        "page-down" => typed("\x16"),
        "line" => typed(&format!("\x1f{value}\r")),
        "justify" => typed("\x0a"),
        // pico reads it into the open file. nano does too, unless it was asked for a new one.
        "insert" => typed(&format!("\x12{value}\r")),
        "position" => typed("\x03"),
        "spell" if nano.menu => typed("\x14\x14"),
        "spell" => typed("\x14"),
        "help" => typed("\x07"),
        "word-left" => typed("\x1b[1;5D"),
        "word-right" => typed("\x1b[1;5C"),
        "yes" => typed("y"),
        "no" => typed("n"),
        "cancel" => typed("\x03"),
        "ok" => typed("\r"),
        key @ ("up" | "down" | "left" | "right") => keys::bytes(key, app_cursor)?,
        _ => return None,
    })
}

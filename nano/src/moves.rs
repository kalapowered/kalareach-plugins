// SPDX-License-Identifier: Apache-2.0

//! The keys that take the cursor where a person tapped, and those that turn the page.

use crate::screen::{Nano, Prompt};
use kr_plugin::{View, keys};

/// From the cursor to this row and column of the screen, with arrow keys.
pub fn to(nano: &Nano, view: &View, row: u16, column: u16) -> Option<Vec<u8>> {
    let (from, _) = nano.cursor?;
    let row = row.clamp(nano.first, nano.last);
    let mut bytes = arrow(view, "up", from.saturating_sub(row).into());
    bytes.extend(arrow(view, "down", row.saturating_sub(from).into()));
    let column = column.min(view.row_end(row));
    if !nano.pico && may_hold_tab(view.row(row), column) {
        // A tab is one step over several columns, and on a screen it looks like spaces. GNU nano can
        // be told the column itself: Ctrl+_ and ",9".
        bytes.extend(format!("\x1f,{}\r", column + 1).into_bytes());
    } else {
        // Home, then right. Not past the end of the line, where nano goes on to the next one. pico has
        // no other way, so a tab puts its cursor further along.
        bytes.push(0x01);
        bytes.extend(arrow(view, "right", view.chars(row, 0, column)));
    }
    Some(bytes)
}

/// Fewer than no rows show what comes before.
pub fn scroll(nano: &Nano, view: &View, rows: i16) -> Vec<u8> {
    let (back, count) = (rows < 0, usize::from(rows.unsigned_abs()));
    let page = count >= usize::from(view.lines()) / 2;
    // pico has no key that moves the text by a line, so a pull turns its page. A drag in the Terminal
    // view asks line by line, and those stay arrows.
    if page || nano.pico && count > 1 || nano.prompt == Prompt::Help {
        (if back { "\x19" } else { "\x16" }).into()
    } else if nano.pico {
        arrow(view, if back { "up" } else { "down" }, count)
    } else {
        (if back { "\x1b-" } else { "\x1b=" }).repeat(count).into()
    }
}

fn arrow(view: &View, key: &str, times: usize) -> Vec<u8> {
    keys::bytes(key, view.app_cursor()).unwrap_or_default().repeat(times)
}

/// A tab ends at every fourth column or every eighth, as it is set up, and shows as spaces. One space
/// is too common to count, and going by the column is wrong where long lines are wrapped.
fn may_hold_tab(row: &str, column: u16) -> bool {
    let before: Vec<char> = row.chars().take(column.into()).collect();
    before.chunks_exact(4).any(|four| four[2..] == [' ', ' '])
}

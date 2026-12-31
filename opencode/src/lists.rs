// SPDX-License-Identifier: Apache-2.0

//! OpenCode's own lists, such as those of /models and /sessions. Which row Enter takes shows only as
//! a bar at the list's left edge and in colour. A phone has no colour and takes the bar for a frame,
//! so the row gets the sign there that a phone knows.

use kr_plugin::View;

/// The columns that a list keeps free on both sides of its words. The bar is in the first of them,
/// and what is in use has its dot in the third. A notice, a sign-in or a field keeps one less.
const BESIDE: u16 = 4;
/// How wide its dialogs are where the screen has the room, and two columns more.
const WIDE: [u16; 3] = [60, 88, 116];

pub struct List {
    /// Its rows on the screen.
    pub rows: Vec<u16>,
    /// What a phone shows for them, without what stands beside the list.
    pub says: Vec<String>,
    /// The row that Enter takes is among them. An older look of OpenCode has it in colour alone.
    pub marked: bool,
}

/// The list that is open.
pub fn open(view: &View) -> Option<List> {
    let (top, words) = (0..view.lines()).find_map(|row| Some((row, title(view, row)?)))?;
    let cols = u16::try_from(view.cols()).ok()?;
    let mut list = List { rows: Vec::new(), says: Vec::new(), marked: false };
    let mut marks = 0;
    for row in top..view.lines() {
        let beside: Vec<char> =
            part(view, row, words.start - BESIDE, words.start).chars().collect();
        let free = |at: usize| beside.get(at).is_none_or(|c| *c == ' ');
        let bar = beside.first() == Some(&'┃');
        let text = part(view, row, words.start, cols - (words.start - BESIDE));
        let text = text.trim_end();
        let empty = text.is_empty();
        // Below the list, what stands behind it goes on.
        if !(free(0) || bar) || !free(1) || !free(3) || bar && empty {
            break;
        }
        if empty {
            continue;
        }
        marks += usize::from(bar);
        // Its dot says which one is in use.
        let used = beside.get(2).filter(|c| **c != ' ').map(|c| format!("{c} "));
        let (sign, used) = (if bar { "› " } else { "  " }, used.unwrap_or_default());
        list.rows.push(row);
        list.says.push(format!("{sign}{used}{text}"));
    }
    list.marked = marks == 1;
    let wide = words.end - words.start + 2 * BESIDE;
    let is_one = marks > 0 || WIDE.iter().any(|most| wide == (*most).min(cols - 2));
    is_one.then_some(list)
}

/// The columns from the title of a dialog to the end of the "esc" on the same row. A dialog stands
/// in the middle of the screen, whatever is behind it on both sides.
fn title(view: &View, row: u16) -> Option<std::ops::Range<u16>> {
    let cols = u16::try_from(view.cols()).ok()?;
    let blank = |from: u16, to: u16| part(view, row, from, to).trim().is_empty();
    (BESIDE..cols.saturating_sub(BESIDE)).rev().find_map(|end| {
        let ends = end >= 4 && part(view, row, end - 4, end) == " esc" && blank(end, end + 3);
        // An odd column is left over at one of the sides.
        let mut starts = (cols - end).saturating_sub(1)..=cols - end + 1;
        let start = starts.find(|&start| {
            (BESIDE..end - 4).contains(&start)
                && blank(start - 3, start)
                && !blank(start, start + 1)
        });
        start.filter(|_| ends).map(|start| start..end)
    })
}

/// What stands between two columns of a row.
fn part(view: &View, row: u16, from: u16, to: u16) -> String {
    let before = view.chars(row, 0, from);
    view.row(row).chars().skip(before).take(view.chars(row, from, to)).collect()
}

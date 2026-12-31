// SPDX-License-Identifier: Apache-2.0

//! OpenCode's own lists, such as those of /models and /sessions. Which row Enter takes shows only as
//! a bar at the list's left edge and in colour. A phone has no colour and takes the bar for a frame,
//! so the row gets the sign there that a phone knows.

use kr_plugin::View;

/// The columns that a list keeps free on both sides of its words. The bar is in the first of them,
/// and what is in use has its dot in the third. A page, a notice, a sign-in or a field
/// keeps one less.
const BESIDE: u16 = 4;
const NEXT: u16 = BESIDE - 1;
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

/// The pages that a person opens to read, by their titles. They wait for nothing.
const PAGES: [&str; 3] = ["Status", "Usage", "Help"];

pub struct Page {
    pub name: &'static str,
    /// Its rows on the screen.
    pub rows: Vec<u16>,
    /// What stands on them below its title.
    pub says: Vec<String>,
    /// How wide it is.
    pub cols: usize,
}

/// The page that is open. `before`: the screen before it was. The same rows go on below the page.
pub fn page(view: &View, before: &[String]) -> Option<Page> {
    let titled =
        |row| title(view, row, NEXT, " esc").or_else(|| title(view, row, NEXT, " esc/enter"));
    let mut titles = (0..view.lines()).filter_map(|row| Some((row, titled(row)?)));
    // Where there are two, one of them is said in the conversation, and the other may wait.
    let (Some((top, words)), None) = (titles.next(), titles.next()) else { return None };
    let head = part(view, top, words.start, words.end);
    let name = PAGES.into_iter().find(|name| head.split("  ").next() == Some(name))?;
    let mut page =
        Page { name, rows: vec![top], says: Vec::new(), cols: (words.end - words.start).into() };
    for row in top + 1..view.lines() {
        let beside = [(words.start - NEXT, words.start), (words.end, words.end + NEXT)];
        let free = beside.iter().all(|(from, to)| part(view, row, *from, *to).trim().is_empty());
        let whole = view.row(row);
        let behind = before.get(usize::from(row)).is_some_and(|before| before == whole);
        if !free || behind && !whole.trim().is_empty() {
            break;
        }
        let says = part(view, row, words.start, words.end);
        // The button of its own is ours to press, with Esc.
        if says.trim() == "ok enter" {
            break;
        }
        page.rows.push(row);
        // The name of the program, in large letters behind it.
        if says.trim().is_empty() || says.contains(char::is_alphanumeric) {
            page.says.push(says);
        }
    }
    Some(page)
}

/// The list that is open. What reads like its title in the conversation has none below.
pub fn open(view: &View) -> Option<List> {
    (0..view.lines()).find_map(|top| below(view, top))
}

fn below(view: &View, top: u16) -> Option<List> {
    let words = title(view, top, BESIDE, " esc")?;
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

/// The columns from the title of a dialog to the end of the keys that close it on the same row. A
/// dialog stands in the middle of the screen, whatever is behind it on both sides.
fn title(view: &View, row: u16, beside: u16, keys: &str) -> Option<std::ops::Range<u16>> {
    if !view.row(row).contains(keys) {
        return None;
    }
    let cols = u16::try_from(view.cols()).ok()?;
    let wide = keys.len() as u16;
    let blank = |from: u16, to: u16| part(view, row, from, to).trim().is_empty();
    (beside..cols.saturating_sub(beside)).rev().find_map(|end| {
        if end < wide || part(view, row, end - wide, end) != keys || !blank(end, end + 3) {
            return None;
        }
        // An odd column is left over at one of the sides.
        let mut starts = (cols - end).saturating_sub(1)..=cols - end + 1;
        let start = starts.find(|&start| {
            (beside..end - wide).contains(&start)
                && blank(start - 3, start)
                && !blank(start, start + 1)
        });
        Some(start?..end)
    })
}

/// What stands between two columns of a row.
fn part(view: &View, row: u16, from: u16, to: u16) -> String {
    let before = view.chars(row, 0, from);
    view.row(row).chars().skip(before).take(view.chars(row, from, to)).collect()
}

// SPDX-License-Identifier: Apache-2.0

//! What nano's screen says: its text without its own title and key rows, and what it asks.

use kr_plugin::View;
use kr_plugin::api::{Only, Shown};
use std::cell::Cell;

/// What nano waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prompt {
    /// Nothing: the person edits the text.
    #[default]
    Text,
    /// "Save modified buffer?" and other questions with yes and no.
    YesNo,
    /// The name to write the file as.
    Name,
    /// A search, a line number and the like.
    Line,
    /// It shows its own help.
    Help,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nano {
    pub pico: bool,
    /// ^T opens a menu to run a command, and spelling is in there: GNU nano 5 and later.
    pub menu: bool,
    pub prompt: Prompt,
    /// The file's own name: a path, as of a file sent from a phone, is too long for a title. Empty: it
    /// has none, and saving asks for one.
    pub title: String,
    /// The title says that there are changes to save.
    pub modified: bool,
    pub status: String,
    /// The rows of the screen with the text.
    pub first: u16,
    pub last: u16,
    /// The row and the column of the cursor, if it is in the text.
    pub cursor: Option<(u16, u16)>,
    /// The row of its question or message.
    bottom: u16,
}

/// Reads what one process draws.
pub struct Reader {
    /// It is nano's own process, and not one that it is started in.
    own: bool,
    /// Whether it is older than version 5. None: it hasn't said yet what it is.
    old: Cell<Option<bool>>,
}

impl Reader {
    pub fn new(own: bool) -> Reader {
        Reader { own, old: Cell::new(None) }
    }

    /// Nothing for a screen that neither nano nor pico drew.
    pub fn read(&self, view: &View) -> Option<Nano> {
        let rows = view.text_rows();
        let head = rows.first()?.trim();
        let pico = head.starts_with("UW PICO");
        if let Some(help) = help_of(&rows) {
            return Some(Nano { pico, ..help });
        }
        let says = head.strip_prefix(if pico { "UW PICO" } else { "GNU nano" });
        let name = match says.map(str::trim_start) {
            Some(says) => {
                let (version, name) = says.split_once(' ').unwrap_or((says, ""));
                let major = version.split('.').next().and_then(|major| major.parse::<u32>().ok());
                self.old.set(Some(pico || major.is_some_and(|major| major < 5)));
                name
            }
            None if !has_keys(&rows) => return None,
            // With more than one file it says which one shows, and beside a long name nothing.
            None => match which(head) {
                Some(name) => name,
                None if self.own && self.old.get().is_some() => head,
                None => return None,
            },
        };
        Some(text(view, &rows, pico, self.old.get().unwrap_or(false), name))
    }
}

/// The two rows at the bottom name keys.
fn has_keys(rows: &[String]) -> bool {
    let keys = |row: &String| {
        let row = row.trim_start();
        ["^", "M-", "Y ", "N "].iter().any(|start| row.starts_with(start))
    };
    rows.len() >= 8 && rows[rows.len() - 2..].iter().any(keys)
}

/// What stands behind `[2/3]`.
fn which(head: &str) -> Option<&str> {
    let (which, name) = head.strip_prefix('[')?.split_once(']')?;
    let (one, all) = which.split_once('/')?;
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (number(one) && number(all)).then_some(name)
}

fn text(view: &View, rows: &[String], pico: bool, old: bool, name: &str) -> Nano {
    let name = name.trim().trim_start_matches("File:").trim_start();
    // Set apart from the name, so that a file called `lastModified` isn't taken for a changed one.
    let modified = name == "Modified" || name.ends_with(" Modified") || name.ends_with('*');
    let name = match modified {
        true => name.trim_end_matches("Modified").trim_end_matches('*').trim_end(),
        false => name,
    };
    let name = if name == "New Buffer" { "" } else { name };

    // pico and nano before version 5 leave a row empty under the title.
    let first = 1 + usize::from(old && rows.get(1).is_some_and(String::is_empty));
    let height = rows.len();
    let help = has_keys(rows);
    let message = rows.last().is_some_and(|row| row.trim_start().starts_with("[ "));
    let bottom = if help { height - 3 } else { height - usize::from(message) };
    let line = rows.get(bottom).map_or("", String::as_str);
    // A message is centred in brackets. A question starts at the left.
    let asks = !line.is_empty() && !line.starts_with([' ', '[']) && (help || message);
    let status = line.trim().trim_start_matches("[ ").trim_end_matches(" ]").to_owned();
    let prompt = match () {
        () if !asks => Prompt::Text,
        () if status.starts_with("Save modified buffer") || status.contains("this instance?") => {
            Prompt::YesNo
        }
        () if status.starts_with("File Name to") || status.starts_with("Write Selection") => {
            Prompt::Name
        }
        () => Prompt::Line,
    };

    let (row, column) = view.cursor();
    let cursor = (first..bottom).contains(&row.into()).then_some((row, column));
    let used = (first..bottom).rev().find(|&row| view.row_end(row as u16) > 0).unwrap_or(first);
    let last = used.max(cursor.map_or(0, |(row, _)| row.into()));
    let title = name.rsplit('/').find(|part| !part.is_empty()).unwrap_or_default().to_owned();
    let (first, last) = (first as u16, last as u16);
    let bottom = bottom.min(height - 1) as u16;
    Nano { pico, menu: !old, prompt, title, modified, status, first, last, cursor, bottom }
}

/// nano's help has a title of its own, pico's keeps the title of the file. Both say at the bottom
/// how to leave it.
fn help_of(rows: &[String]) -> Option<Nano> {
    let head = rows.first()?.trim();
    let end = rows.len().checked_sub(2)?;
    let bottom = |wanted| rows[end..].iter().any(|row| row.contains(wanted));
    let nano = head.to_ascii_lowercase().ends_with("help text") && bottom("^X Close");
    if !(nano || head.starts_with("UW PICO") && bottom("^X Exit Help")) {
        return None;
    }
    let first = (1..end).find(|&row| !rows[row].is_empty())?;
    let last = (first..end).rev().find(|&row| !rows[row].is_empty())?;
    let (first, last, bottom) = (first as u16, last as u16, end as u16);
    let title = "Help".to_owned();
    Some(Nano { prompt: Prompt::Help, title, first, last, bottom, ..Nano::default() })
}

impl Nano {
    pub fn shown(&self, picture: u64) -> Shown {
        Shown::Rows {
            picture,
            first: self.first,
            last: self.last,
            margin: 0,
            cursor: self.cursor.is_some(),
            // nano marks its own long lines, and none of its rows runs on.
            wraps: false,
            title: self.title.clone(),
            status: self.status.clone(),
        }
    }

    /// Keys go in only while nano still asks what they answer.
    pub fn only(&self, view: &View) -> Only {
        view.only([0, self.bottom])
    }
}

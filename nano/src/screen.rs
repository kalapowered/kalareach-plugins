// SPDX-License-Identifier: Apache-2.0

//! What nano's screen says: its text without its own title and key rows, and what it asks.

use kr_plugin::View;
use kr_plugin::api::{Only, Shown};
use std::cell::Cell;

/// How its questions with yes and no begin, for one that shows no keys and a screen too narrow for the
/// question mark.
const YES_NO: [&str; 6] = [
    "Save modified buffer",
    "Replace this instance",
    "File \"",
    "File exists",
    "File was modified",
    "Save file under",
];
/// And those for the name of the file, which stands behind them already.
const NAMES: [&str; 3] = ["File Name to", "Write to File", "Write Selection"];
/// And the one for a command of the shell. Only there Meta and a backslash make a pipe, in every
/// language.
const COMMAND: &str = "Command to execute";
const PIPE: &str = "M-\\ ";

/// What nano waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prompt {
    /// Nothing: the person edits the text.
    #[default]
    Text,
    /// "Save modified buffer?" and all else that one key answers.
    YesNo,
    /// The name to write the file as.
    Name,
    /// A search, a line number and the like.
    Line,
    /// A command for the shell.
    Command,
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
    /// Its first row, which tells two open files of one name apart.
    pub head: String,
    /// The text has nothing in it, or only the numbers of its lines.
    pub blank: bool,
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
        let rows = self.own_rows(view);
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
            // With more than one file it says which one shows, and beside a long name nothing.
            None => match (which(head), has_keys(&rows), self.old.get().is_some()) {
                (Some(name), keys, known) if keys || known => name,
                (None, true, true) if self.own => head,
                _ => return None,
            },
        };
        let nano = text(view, &rows, pico, self.old.get().unwrap_or(false), name);
        Some(Nano { head: head.to_owned(), ..nano })
    }

    /// Without a last row that another program keeps for itself, as tmux does on another computer.
    fn own_rows(&self, view: &View) -> Vec<String> {
        let mut rows = view.text_rows();
        let Some((last, above)) = rows.split_last().filter(|_| !self.own) else { return rows };
        // Without its key rows, nano has nothing in its last one but a message in brackets, or a
        // question with the cursor behind it.
        let nanos = last.is_empty()
            || last.trim_start().starts_with("[ ")
            || usize::from(view.cursor().0) == above.len();
        if !has_keys(&rows) && (has_keys(above) || !nanos) {
            rows.pop();
        }
        rows
    }
}

/// The two rows at the bottom name keys. A row of the file can begin like one of them.
fn has_keys(rows: &[String]) -> bool {
    let [.., above, last] = rows else { return false };
    rows.len() >= 8 && (names_key(above) && names_key(last) || names_letters(rows))
}

/// `^G Help`, `M-D DOS Format`, `F1 Help`
fn names_key(row: &str) -> bool {
    let key = row.trim_start().split(' ').next().unwrap_or_default();
    let is = |start: &str| key.strip_prefix(start).is_some_and(|key| !key.is_empty());
    let number = key.strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok());
    key.len() <= 6 && (is("^") || is("M-") || number)
}

/// In every language a question with yes and no has a letter for each in these rows.
fn names_letters(rows: &[String]) -> bool {
    let [.., yes, no] = rows else { return false };
    let mut yes = yes.trim_start().chars();
    yes.next().is_some_and(char::is_alphabetic) && yes.next() == Some(' ') && no.contains("^C")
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
    // Set up without its key rows, it asks and tells in the last one.
    let help = has_keys(rows);
    let bottom = height - if help { 3 } else { 1 };
    let line = rows.get(bottom).map_or("", String::as_str);
    let status = line.trim().trim_start_matches("[ ").trim_end_matches(" ]").to_owned();
    let (row, column) = view.cursor();
    let begins = |with: &[&str]| with.iter().any(|ask| status.starts_with(ask));
    let pipes = || rows[bottom + 1..].iter().any(|row| row.contains(PIPE));
    let prompt = match () {
        () if help && names_letters(rows) => Prompt::YesNo,
        // A question begins at the left, and the cursor waits behind it. A message is centred in
        // brackets, or a long one begins at the left too.
        () if line.is_empty() || line.starts_with([' ', '[']) => Prompt::Text,
        () if usize::from(row) != bottom => Prompt::Text,
        () if begins(&NAMES) => Prompt::Name,
        () if begins(&[COMMAND]) || help && pipes() => Prompt::Command,
        () if begins(&YES_NO) || !help && status.ends_with(['?', '？']) => Prompt::YesNo,
        () => Prompt::Line,
    };

    let cursor = (first..bottom).contains(&row.into()).then_some((row, column));
    let used = (first..bottom).rev().find(|&row| view.row_end(row as u16) > 0).unwrap_or(first);
    let last = used.max(cursor.map_or(0, |(row, _)| row.into()));
    let title = name.rsplit('/').find(|part| !part.is_empty()).unwrap_or_default().to_owned();
    let (first, last) = (first as u16, last as u16);
    let bottom = bottom.min(height - 1) as u16;
    let nothing = |row: &String| row.chars().all(|c| c.is_whitespace() || c.is_ascii_digit());
    let blank = rows[usize::from(first)..=usize::from(last)].iter().all(nothing);
    let head = String::new();
    let menu = !old;
    Nano { pico, menu, prompt, title, modified, head, blank, status, first, last, cursor, bottom }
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

    /// What stands behind its question already.
    pub fn answer(&self) -> &str {
        self.status.split_once(": ").map_or("", |(_, answer)| answer)
    }

    /// Keys go in only while nano still asks what they answer.
    pub fn only(&self, view: &View) -> Only {
        view.only([0, self.bottom])
    }
}

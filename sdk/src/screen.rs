// SPDX-License-Identifier: Apache-2.0

//! The terminal of the session as it is now. `kr` sends the rows that changed, and this keeps the
//! whole, so that a look at it takes no time and shows one consistent picture.

use crate::api::{Only, Reads, Row, Screen};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Debug, Default)]
pub struct View {
    /// Everything but the rows.
    about: Screen,
    rows: Vec<Row>,
}

impl View {
    /// The whole of one screen, for a test.
    pub fn of(screen: Screen) -> View {
        let mut view = View::default();
        view.draw(screen);
        view
    }

    /// Draws what changed over what was there.
    pub(crate) fn draw(&mut self, mut new: Screen) {
        let changed = std::mem::take(&mut new.rows);
        // After a new size every row comes anew.
        if (new.cols, new.lines) != (self.about.cols, self.about.lines) {
            self.rows.clear();
        }
        self.rows.resize_with(new.lines.into(), Row::default);
        for (at, row) in changed {
            if let Some(place) = self.rows.get_mut(usize::from(at)) {
                *place = row;
            }
        }
        self.about = new;
    }

    /// The number of this picture, for [`crate::api::Only::picture`].
    pub fn picture(&self) -> u64 {
        self.about.picture
    }

    /// Everything that was printed before this place is in it, for [`crate::api::Only::printed`].
    pub fn offset(&self) -> u64 {
        self.about.printed
    }

    /// These rows as they are now, for [`crate::api::Type::only`]: what is typed then goes in only
    /// while they look like that.
    pub fn only(&self, rows: impl IntoIterator<Item = u16>) -> Only {
        let rows = rows.into_iter().map(|at| (at, self.row(at).to_owned())).collect();
        Only { rows, ..Only::default() }
    }

    /// The rows as plain text, without the spaces at their ends.
    pub fn text_rows(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.text.clone()).collect()
    }

    pub fn row(&self, at: u16) -> &str {
        self.rows.get(usize::from(at)).map_or("", |row| &row.text)
    }

    /// The rows whose line goes on in the next one.
    pub fn wraps(&self) -> Vec<u32> {
        (0u32..).zip(&self.rows).filter(|(_, row)| row.wraps).map(|(at, _)| at).collect()
    }

    /// How many rows it has.
    pub fn lines(&self) -> u16 {
        self.about.lines
    }

    pub fn cols(&self) -> usize {
        self.about.cols.into()
    }

    /// Row and column, from zero.
    pub fn cursor(&self) -> (u16, u16) {
        self.about.cursor
    }

    /// The program hasn't hidden the cursor.
    pub fn cursor_shown(&self) -> bool {
        self.about.cursor_shown
    }

    pub fn full_screen(&self) -> bool {
        self.about.full
    }

    /// The arrow keys are to be typed as this program wants them, see [`crate::keys::bytes`].
    pub fn app_cursor(&self) -> bool {
        self.about.app_cursor
    }

    /// It takes several lines as one paste.
    pub fn bracketed_paste(&self) -> bool {
        self.about.paste
    }

    /// It wants to hear about the wheel.
    pub fn mouse(&self) -> bool {
        self.about.mouse
    }

    /// None: nobody can say, as on Windows.
    pub fn reads(&self) -> Option<Reads> {
        self.about.reads
    }

    pub fn title(&self) -> Option<&str> {
        Some(self.about.title.as_str()).filter(|title| !title.is_empty())
    }

    /// Where the last link on it leads that has `part` in it: what waits now stands below what was
    /// there before.
    pub fn link(&self, part: &str) -> Option<String> {
        let mut links = self.rows.iter().flat_map(|row| &row.links).map(|(.., to)| to);
        links.rfind(|to| to.contains(part)).cloned()
    }

    /// Whether the letters of a row from a column on are all faint, and there are some.
    pub fn faint_from(&self, row: u16, column: u16) -> bool {
        let Some(row) = self.rows.get(usize::from(row)) else { return false };
        let letters =
            columns(&row.text).any(|(at, letter)| at >= column && letter.is_alphanumeric());
        letters && row.faint.is_some_and(|faint| faint <= first_letter(&row.text, column))
    }

    /// The column after the last character on a row, or after the spaces that somebody typed there.
    pub fn row_end(&self, row: u16) -> u16 {
        let row = self.rows.get(usize::from(row));
        row.map_or(0, |row| row.end.unwrap_or(row.text.width() as u16))
    }

    /// What stands on a row before a column, and what from there on.
    pub fn split(&self, row: u16, column: u16) -> (&str, &str) {
        let text = self.row(row);
        // What has no width of its own belongs to the one before it.
        let mut letters = text.char_indices().filter(|(_, letter)| letter.width() > Some(0));
        let at = letters.nth(self.chars(row, 0, column)).map_or(text.len(), |(at, _)| at);
        text.split_at(at)
    }

    /// How many characters of a row are between two columns: as often as an arrow key has to be
    /// pressed to get from one to the other.
    pub fn chars(&self, row: u16, from: u16, to: u16) -> usize {
        let to = to.min(self.about.cols);
        let wide = self.rows.get(usize::from(row)).map(|row| row.wide.as_slice());
        let halves = wide.unwrap_or_default().iter().filter(|at| (from..to).contains(at)).count();
        usize::from(to.saturating_sub(from)).saturating_sub(halves)
    }
}

/// The characters of a row with the column where each begins. What has no width of its own belongs
/// to the one before it.
fn columns(text: &str) -> impl Iterator<Item = (u16, char)> {
    let mut at = 0;
    text.chars().filter_map(move |letter| {
        let width = letter.width().unwrap_or(0) as u16;
        let begins = at;
        at += width;
        (width > 0).then_some((begins, letter))
    })
}

fn first_letter(text: &str, column: u16) -> u16 {
    let mut letters =
        columns(text).filter(|(at, letter)| *at >= column && letter.is_alphanumeric());
    letters.next().map_or(u16::MAX, |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn view(rows: &[&str]) -> View {
        let rows =
            (0..).zip(rows).map(|(at, text)| (at, Row { text: (*text).into(), ..Row::default() }));
        let rows: BTreeMap<_, _> = rows.collect();
        let mut view = View::default();
        view.draw(Screen { cols: 20, lines: 4, rows, ..Screen::default() });
        view
    }

    #[test]
    fn only_changed_rows_come() {
        let mut view = view(&["one", "two"]);
        let two = Row { text: "zwei".into(), wraps: true, ..Row::default() };
        view.draw(Screen { cols: 20, lines: 4, rows: [(1, two)].into(), ..Screen::default() });
        assert_eq!(view.text_rows(), ["one", "zwei", "", ""]);
        assert_eq!(view.wraps(), [1]);
        // A new size, and all of them come.
        view.draw(Screen { cols: 10, lines: 2, ..Screen::default() });
        assert_eq!(view.text_rows(), ["", ""]);
    }

    #[test]
    fn wide_characters_are_one_key_and_two_columns() {
        let mut view = view(&["a漢b"]);
        view.rows[0].wide = vec![2];
        assert_eq!(view.row_end(0), 4);
        assert_eq!(view.chars(0, 0, 4), 3);
        assert_eq!(view.chars(0, 3, 6), 3);
        assert_eq!(view.chars(1, 0, 6), 6);
    }

    #[test]
    fn a_hint_is_faint_from_its_first_letter_on() {
        let mut view = view(&["> Try this"]);
        assert!(!view.faint_from(0, 2));
        view.rows[0].faint = Some(2);
        assert!(view.faint_from(0, 1));
        assert!(!view.faint_from(0, 10));
        view.rows[0].faint = Some(6);
        assert!(!view.faint_from(0, 2));
        assert!(view.faint_from(0, 5));
    }
}

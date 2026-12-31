// SPDX-License-Identifier: Apache-2.0

//! The pane that Claude Code opens beside the conversation on a wide full screen, by itself with the
//! first file that it changes. It shows the changes, so any words can stand in it, also those of a
//! question. Whoever reads the screen gets it without the pane.

use kr_plugin::View;

/// The rows of the screen as they would be without the pane, where it is open.
pub fn left_out(view: &View) -> Option<Vec<String>> {
    let mut rows = view.text_rows();
    let (column, end) = find(view, &rows)?;
    for (at, row) in (0..).zip(&mut rows[..end]) {
        let text = view.split(at, column).0.trim_end();
        // A dialog's rule ends at the pane. Elsewhere it is known by going across the screen.
        let reaches = text.chars().count() == usize::from(column);
        *row = match reaches && text.chars().all(|c| c == '─') {
            true => "─".repeat(view.cols()),
            false => text.to_owned(),
        };
    }
    Some(rows)
}

/// Where the pane begins, and the row that it ends above. Its line stands in the same column of each
/// row from the first one on, down to the rule above the prompt, or to the end where a dialog has
/// the place of the prompt, and the first one ends with the sign that closes it. What is in the
/// conversation has no such sign, so a table or a file with such lines is no pane.
fn find(view: &View, rows: &[String]) -> Option<(u16, usize)> {
    if !view.full_screen() || !rows.first()?.trim_end().ends_with('✕') {
        return None;
    }
    let is_line = |at: usize, column: u16| {
        u16::try_from(at).is_ok_and(|at| view.split(at, column).1.starts_with('│'))
    };
    let last = u16::try_from(view.cols()).ok()?;
    let column = (1..last).rev().find(|&column| is_line(0, column))?;
    let end = (0..rows.len()).find(|&at| !is_line(at, column)).unwrap_or(rows.len());
    let below = rows.get(end).is_none_or(|row| row.starts_with("────") || row.starts_with("─── "));
    (end > 1 && below).then_some((column, end))
}

#[cfg(test)]
mod tests {
    use super::left_out;
    use kr_plugin::View;
    use kr_plugin::api::{Row, Screen};

    /// A full screen with 20 columns.
    fn view(rows: &[Row]) -> View {
        let (cols, lines) = (20, rows.len() as u16);
        let rows = (0..).zip(rows.iter().cloned()).collect();
        View::of(Screen { cols, lines, rows, full: true, ..Screen::default() })
    }

    fn row(text: &str) -> Row {
        Row { text: text.to_owned(), ..Row::default() }
    }

    fn left(rows: &[&str]) -> Option<Vec<String>> {
        left_out(&view(&rows.iter().map(|text| row(text)).collect::<Vec<_>>()))
    }

    #[test]
    fn the_pane_goes_down_to_the_prompt_or_to_the_end() {
        let rule = "─".repeat(20);
        let prompt =
            left(&["● one     │        ✕", "          │❯ 1. Yes", "", &rule, "❯ a │ b", &rule]);
        // An empty row without its line: this is no pane.
        assert_eq!(prompt, None);
        let prompt =
            left(&["● one     │        ✕", "          │❯ 1. Yes", &rule, "❯ a │ b", &rule]);
        assert_eq!(prompt.unwrap(), ["● one", "", &rule, "❯ a │ b", &rule]);
        let dialog = left(&["          │        ✕", "──────────│a", " Edit file│b", " esc to   │"]);
        assert_eq!(dialog.unwrap(), ["", &rule, " Edit file", " esc to"]);
    }

    #[test]
    fn what_has_such_lines_itself_stays_whole() {
        let rule = "─".repeat(20);
        let table = ["│ a │ b │ and more", "│ 1 │ 2 │ and more", "", &rule, "❯", &rule];
        assert_eq!(left(&table), None);
        // Also one that is scrolled so that it goes from the first row down to the rule.
        assert_eq!(left(&["│ a │ and more", "│ 1 │ and more", &rule, "❯", &rule]), None);
    }

    #[test]
    fn wide_characters_and_joined_ones_do_not_move_it() {
        let wide = Row { wide: vec![1, 5], ..row("漢 a😀b   │x") };
        let joined = row("e\u{301}         │y");
        let rows = [row("          │        ✕"), wide, joined];
        assert_eq!(left_out(&view(&rows)).unwrap(), ["", "漢 a😀b", "e\u{301}"]);
    }
}

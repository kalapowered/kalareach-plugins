// SPDX-License-Identifier: Apache-2.0

//! What a phone's card shows of the screens before Claude Code's first conversation. Their pictures
//! say nothing on a phone and push what does out of sight. A phone takes Enter only once all of a
//! card was in view, so the question about the theme comes as its choices and the security notes as
//! the notes: the card's headline says the rest.

use crate::screen;
use std::ops::Range;

fn greeting(row: &str) -> bool {
    row.trim_start().starts_with("Welcome to Claude Code")
}

/// True where the greeting of a first start still stands, also below what the shell had printed.
pub fn greets(rows: &[String]) -> bool {
    rows.iter().any(|row| greeting(row))
}

/// The list that the cursor stands in: the drawn rows around the lowest cursor, for an older copy
/// of a question may stand above.
fn choices(rows: &[String]) -> Option<Range<usize>> {
    let at = rows.iter().rposition(|row| row.trim_start().starts_with('\u{276f}'))?;
    let empty = |row: &String| row.trim().is_empty();
    let from = rows[..at].iter().rposition(empty).map_or(0, |above| above + 1);
    let to = rows[at..].iter().position(empty).map_or(rows.len(), |below| at + below);
    Some(from..to)
}

/// What stands below the title of the security notes, without the empty rows and the address to
/// read more at. The last row stays: it tells the numbers of the notes from the choices of a menu.
fn notes(rows: &[String]) -> Option<Vec<usize>> {
    let title = rows.iter().rposition(|row| row.trim() == "Security notes:")?;
    let kept = |row: &str| !row.trim().is_empty() && !row.trim_start().starts_with("Learn more:");
    Some((title + 1..rows.len()).filter(|at| kept(&rows[*at])).collect())
}

/// Which rows of the screen its card shows. Under the greeting of a first start stand its picture
/// and gaps, which would push what matters out of sight.
pub fn card(screen: &[String]) -> Vec<usize> {
    let part = screen::asked_about(screen);
    let rows = &screen[part.clone()];
    let shown: Vec<usize> = if screen::theme(rows)
        && let Some(choices) = choices(rows)
    {
        choices.collect()
    } else if screen::security_notes(rows)
        && let Some(notes) = notes(rows)
    {
        notes
    } else if greets(rows) {
        let top = rows.iter().position(|row| greeting(row)).map_or(0, |at| at + 1);
        let wordless = rows[top..].iter().take_while(|row| !row.contains(char::is_alphanumeric));
        let end = top + wordless.count();
        let block = |c| ('\u{2580}'..='\u{259f}').contains(&c);
        // A card without a row doesn't come up, so a screen that is all picture keeps it.
        let picture = end < rows.len() && rows[top..end].iter().any(|row| row.contains(block));
        let kept = |at: &usize| {
            let row = &rows[*at];
            !(picture && (top..end).contains(at)) && !row.trim().is_empty() && !greeting(row)
        };
        (0..rows.len()).filter(kept).collect()
    } else {
        (0..rows.len()).collect()
    };
    shown.into_iter().map(|at| part.start + at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    /// The rows of its card, as they read.
    fn shown(screen: &[String]) -> Vec<String> {
        card(screen).into_iter().map(|at| screen[at].clone()).collect()
    }

    #[test]
    fn the_security_notes_come_as_the_notes() {
        let screen = rows(
            "Welcome to Claude Code v2.1.358\n\u{2588}\u{2593}\n\n Security notes:\n\n 1. It can err.\n\n \
             2. Trust the code\n    Learn more: https://example.org\n\n Press Enter to continue",
        );
        let notes = " 1. It can err.\n 2. Trust the code\n Press Enter to continue";
        assert_eq!(shown(&screen), rows(notes));
    }

    #[test]
    fn a_card_has_no_pictures_and_only_what_decides() {
        // The question about the theme, below a copy that an earlier stop left on the screen.
        let theme = rows(
            "  \u{2588}\u{2593}\n\n Choose the text style\n\n\u{276f} Old\n\n Choose the text style\n\n\
             \u{276f} Auto\n   Dark mode\n\n\u{254c}\u{254c}\u{254c}\u{254c}\n 1  function greet() {\n\n \
             enter to continue",
        );
        assert_eq!(shown(&theme), rows("\u{276f} Auto\n   Dark mode"));

        // Under the greeting, and a taller terminal keeps the shell's row above it.
        let started = rows(
            "$ claude\nWelcome to Claude Code v2.1.358\n\u{2026}\u{2026}\n  \u{2588}\u{2593}\n\nWARNING",
        );
        assert_eq!(shown(&started), rows("$ claude\nWARNING"));

        // What only looks like the question about the theme keeps what it shows.
        let file = rows(
            " Create file Choose the text style.md\n\u{254c}\u{254c}\u{254c}\u{254c}\n Usage credits\n\
             \u{254c}\u{254c}\u{254c}\u{254c}\n Esc to cancel",
        );
        assert_eq!(shown(&file), file);
    }
}

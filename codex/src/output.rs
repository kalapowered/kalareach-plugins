// SPDX-License-Identifier: Apache-2.0

//! What a command printed, as a person saw it: a line that was written over counts once, as it was
//! last, and colours stay.

use kr_plugin::text::end_of;

/// How much of an output a row carries. The rest is one tap away.
const LINES: usize = 40;
const BYTES: usize = 6000;
/// So much of the end is looked at. All of an output is up to 256 KB, and this is asked for again
/// each time that more of it comes.
const LOOKED_AT: usize = 32 * 1024;

/// The last lines of an output, and whether there is more before them.
pub fn end(raw: &str) -> (String, bool) {
    let mut from = raw.ceil_char_boundary(raw.len().saturating_sub(LOOKED_AT));
    if from > 0 {
        // From where something begins at the left.
        from += raw[from..].find(['\n', '\r']).map_or(0, |at| at + 1);
    }
    let settled = settled(&raw[from..]);
    let (end, more) = end_of(&settled, BYTES, LINES);
    (end.to_owned(), more || from > 0)
}

/// One place on the screen, and the colours it is drawn in, as an index.
type Cell = (char, usize);

/// Codex takes output from pipes, where a new line begins at the left without being told.
fn settled(raw: &str) -> String {
    if !raw.contains(['\r', '\x1b', '\x08']) {
        return raw.to_owned();
    }
    let mut screen = Drawn { rows: vec![Vec::new()], ..Drawn::default() };
    let mut rest = raw.chars();
    while let Some(letter) = rest.next() {
        match letter {
            '\n' => screen.down(1),
            '\r' => screen.column = 0,
            '\x08' => screen.column = screen.column.saturating_sub(1),
            '\t' => screen.column = (screen.column / 8 + 1) * 8,
            '\x1b' => match rest.next() {
                Some('[') => {
                    let mut words = String::new();
                    let end = rest.by_ref().find(|&letter| {
                        let ends = matches!(letter, '\x40'..='\x7e');
                        if !ends {
                            words.push(letter);
                        }
                        ends
                    });
                    screen.control(&words, end);
                }
                // A title or a link's target.
                Some(']') => {
                    let mut last = ' ';
                    rest.by_ref().find(|&letter| {
                        let ends = letter == '\x07' || last == '\x1b' && letter == '\\';
                        last = letter;
                        ends
                    });
                }
                Some('(' | ')') => {
                    rest.next();
                }
                _ => {}
            },
            letter if letter.is_control() => {}
            letter => screen.write(letter),
        }
    }
    screen.text()
}

#[derive(Default)]
struct Drawn {
    rows: Vec<Vec<Cell>>,
    row: usize,
    column: usize,
    /// All colours that were asked for, each as the sequence that sets it. The first is none.
    colours: Vec<String>,
    colour: usize,
}

impl Drawn {
    fn down(&mut self, rows: usize) {
        self.row += rows;
        self.column = 0;
        self.rows.resize_with(self.rows.len().max(self.row + 1), Vec::new);
    }

    fn write(&mut self, letter: char) {
        let row = &mut self.rows[self.row];
        if row.len() <= self.column {
            row.resize(self.column + 1, (' ', 0));
        }
        row[self.column] = (letter, self.colour);
        self.column += 1;
    }

    fn control(&mut self, words: &str, end: Option<char>) {
        let first = words.split(';').next().and_then(|word| word.parse::<usize>().ok());
        let count = first.unwrap_or(1).clamp(1, 1000);
        let row = &mut self.rows[self.row];
        match end {
            Some('m') => self.colours(words),
            Some('K') => match first.unwrap_or(0) {
                0 => row.truncate(self.column),
                1 => row.iter_mut().take(self.column + 1).for_each(|cell| *cell = (' ', 0)),
                _ => row.clear(),
            },
            Some('A') => self.row = self.row.saturating_sub(count),
            Some('B') => {
                let column = self.column;
                self.down(count);
                self.column = column;
            }
            Some('C') => self.column += count,
            Some('D') => self.column = self.column.saturating_sub(count),
            Some('G') => self.column = count - 1,
            Some('J') if first.unwrap_or(0) == 0 => {
                row.truncate(self.column);
                self.rows.truncate(self.row + 1);
            }
            _ => {}
        }
    }

    fn colours(&mut self, words: &str) {
        if self.colours.is_empty() {
            self.colours.push(String::new());
        }
        let now = match words {
            "" | "0" => String::new(),
            _ => match words.strip_prefix("0;") {
                Some(words) => format!("\x1b[{words}m"),
                None => format!("{}\x1b[{words}m", self.colours[self.colour]),
            },
        };
        self.colour = self.colours.iter().position(|one| *one == now).unwrap_or_else(|| {
            self.colours.push(now);
            self.colours.len() - 1
        });
    }

    fn text(&self) -> String {
        let mut text = String::new();
        for (number, row) in self.rows.iter().enumerate() {
            if number > 0 {
                text.push('\n');
            }
            let filled = row.iter().rposition(|(letter, _)| *letter != ' ').map_or(0, |at| at + 1);
            let mut now = 0;
            for &(letter, colour) in &row[..filled] {
                if colour != now {
                    if now != 0 {
                        text.push_str("\x1b[0m");
                    }
                    text.push_str(&self.colours[colour]);
                    now = colour;
                }
                text.push(letter);
            }
            if now != 0 {
                text.push_str("\x1b[0m");
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_as_a_person_saw_it() {
        assert_eq!(settled("one\ntwo\n10%\r100%\n"), "one\ntwo\n100%\n");
        assert_eq!(settled("working\r\x1b[Kdone\r\n"), "done\n");
        assert_eq!(settled("a: 1\nb: 1\n\x1b[2Aa: 2\nb: 2\n"), "a: 2\nb: 2\n");
        assert_eq!(settled("\x1b[1m\x1b[31mred\x1b[0m plain"), "\x1b[1m\x1b[31mred\x1b[0m plain");
        assert_eq!(settled("\x1b]0;a title\x07ls\x08\x08cd"), "cd");
    }

    #[test]
    fn keeps_the_end_of_a_long_output() {
        let output: String = (1..=100).map(|line| format!("{line}\n")).collect();
        let (kept, more) = end(&output);
        assert!(more);
        assert_eq!(kept.lines().count(), LINES);
        assert!(kept.ends_with("100"));
        assert_eq!(end("a\nb\n"), ("a\nb".into(), false));
        // A bar that was drawn anew ten thousand times is one line.
        let bar: String = (0..10_000).map(|step| format!("\r{step} of 10000")).collect();
        assert_eq!(end(&bar), ("9999 of 10000".into(), true));
    }
}

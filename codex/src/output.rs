// SPDX-License-Identifier: Apache-2.0

//! What a command printed, as a person saw it: a line that was written over counts once, as it was
//! last, and colours stay.

use kr_plugin::text::end_of;

/// The most of an output that is kept.
pub const OUTPUT: usize = 256 * 1024;
/// How much of it a row carries. The rest is one tap away.
const LINES: usize = 40;
const BYTES: usize = 6000;
/// So much of the end is looked at, the second only where the first gives too little: a line can be
/// written over many times. All of an output is up to 256 KB, this is asked for again each time that
/// more of it comes, and an old conversation has hundreds of them.
const LOOKED_AT: [usize; 2] = [8 * 1024, 32 * 1024];

/// The last lines of an output, and all of it that is kept if there is more before them.
pub fn end(raw: &str) -> (String, Option<String>) {
    let [first, most] = LOOKED_AT;
    let (mut output, mut more, full) = end_within(raw, first);
    if !full && raw.len() > first {
        (output, more, _) = end_within(raw, most);
    }
    let kept = raw.ceil_char_boundary(raw.len().saturating_sub(OUTPUT));
    (output, more.then(|| raw[kept..].to_owned()))
}

/// The same from so many bytes of it, and whether they gave as much as a row carries.
fn end_within(raw: &str, bytes: usize) -> (String, bool, bool) {
    let mut from = raw.ceil_char_boundary(raw.len().saturating_sub(bytes));
    if from > 0 {
        // From where something begins at the left.
        from += raw[from..].find(['\n', '\r']).map_or(0, |at| at + 1);
    }
    let settled = settled(&raw[from..]);
    let (end, full) = end_of(&settled, BYTES, LINES);
    (end.to_owned(), full || from > 0, full)
}

/// No line that a person reads is longer, and a cursor sent far to the right would fill our memory.
const WIDE: usize = 4096;

/// One place on the screen, and how it is drawn, as an index.
type Cell = (char, usize);

/// How letters are drawn: the numbers that a terminal takes for it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    letters: Option<String>,
    behind: Option<String>,
    /// Bold, underlined and the like.
    marks: Vec<String>,
}

impl Look {
    /// Takes in the words of one `ESC [ ... m`.
    fn takes(&mut self, words: &str) {
        let mut words = words.split(';');
        while let Some(word) = words.next() {
            // "4:3" and "38:2::1:2:3" say it all in one word.
            let number = word.split(':').next().unwrap_or_default();
            let mut whole = || match (word.contains(':'), words.clone().next()) {
                (false, Some("5")) => {
                    let rest = [words.next(), words.next()];
                    format!("{word};{}", rest.map(Option::unwrap_or_default).join(";"))
                }
                (false, Some("2")) => {
                    let rest = [words.next(), words.next(), words.next(), words.next()];
                    format!("{word};{}", rest.map(Option::unwrap_or_default).join(";"))
                }
                _ => word.to_owned(),
            };
            match number.parse::<u8>().unwrap_or(0) {
                0 => *self = Look::default(),
                38 => self.letters = Some(whole()),
                48 => self.behind = Some(whole()),
                30..=37 | 90..=97 => self.letters = Some(word.to_owned()),
                40..=47 | 100..=107 => self.behind = Some(word.to_owned()),
                39 => self.letters = None,
                49 => self.behind = None,
                22 => self.marks.retain(|mark| mark != "1" && mark != "2"),
                off @ 23..=29 => {
                    let mark = (off - 20).to_string();
                    self.marks.retain(|on| on.split(':').next() != Some(&mark));
                }
                1..=9 if !self.marks.iter().any(|on| on == word) => {
                    self.marks.push(word.to_owned());
                }
                _ => {}
            }
        }
    }

    fn sequence(&self) -> String {
        let all = self.marks.iter().chain(&self.letters).chain(&self.behind);
        let all: Vec<&str> = all.map(String::as_str).collect();
        format!("\x1b[{}m", all.join(";"))
    }
}

/// Codex takes output from pipes, where a new line begins at the left without being told.
fn settled(raw: &str) -> String {
    // Most of what comes from a terminal has nothing but its line ends.
    let raw = &*raw.replace("\r\n", "\n");
    if !raw.contains(['\r', '\x1b', '\x08']) {
        return raw.to_owned();
    }
    let looks = vec![Look::default()];
    let mut screen = Drawn { rows: vec![Vec::new()], looks, ..Drawn::default() };
    let mut rest = raw.chars();
    while let Some(letter) = rest.next() {
        match letter {
            '\n' => screen.down(1),
            '\r' => screen.column = 0,
            '\x08' => screen.column = screen.column.saturating_sub(1),
            '\t' => screen.right((screen.column / 8 + 1) * 8 - screen.column),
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
                // The terminal begins anew.
                Some('c') => screen.clear(),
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
    /// All that were asked for. The first is the plain one.
    looks: Vec<Look>,
    look: usize,
}

impl Drawn {
    fn down(&mut self, rows: usize) {
        self.row += rows;
        self.column = 0;
        self.rows.resize_with(self.rows.len().max(self.row + 1), Vec::new);
    }

    fn right(&mut self, columns: usize) {
        self.column = (self.column + columns).min(WIDE);
    }

    fn clear(&mut self) {
        self.rows = vec![Vec::new()];
        (self.row, self.column) = (0, 0);
    }

    fn write(&mut self, letter: char) {
        let row = &mut self.rows[self.row];
        if row.len() <= self.column {
            row.resize(self.column + 1, (' ', 0));
        }
        row[self.column] = (letter, self.look);
        self.column += 1;
    }

    fn control(&mut self, words: &str, end: Option<char>) {
        let first = words.split(';').next().and_then(|word| word.parse::<usize>().ok());
        let count = first.unwrap_or(1).clamp(1, 1000);
        let row = &mut self.rows[self.row];
        match end {
            Some('m') => self.looks(words),
            Some('K') => match first.unwrap_or(0) {
                0 => row.truncate(self.column),
                1 => row.iter_mut().take(self.column + 1).for_each(|cell| *cell = (' ', 0)),
                _ => row.clear(),
            },
            Some('A') => self.row = self.row.saturating_sub(count),
            // It stops at the last line, and adds none.
            Some('B') => self.row = (self.row + count).min(self.rows.len() - 1),
            Some('C') => self.right(count),
            Some('D') => self.column = self.column.saturating_sub(count),
            Some('G') => self.column = count - 1,
            Some('J') if first.unwrap_or(0) == 0 => {
                row.truncate(self.column);
                self.rows.truncate(self.row + 1);
            }
            Some('J') if matches!(first, Some(2 | 3)) => self.clear(),
            _ => {}
        }
    }

    fn looks(&mut self, words: &str) {
        let mut now = self.looks[self.look].clone();
        now.takes(words);
        self.look = self.looks.iter().position(|one| *one == now).unwrap_or_else(|| {
            self.looks.push(now);
            self.looks.len() - 1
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
                    if colour != 0 {
                        text.push_str(&self.looks[colour].sequence());
                    }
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
        assert_eq!(settled("\x1b[1m\x1b[31mred\x1b[0m plain"), "\x1b[1;31mred\x1b[0m plain");
        // The error before is gone for the person, too.
        assert_eq!(settled("error\n\x1b[2J\x1b[3J\x1b[Hall good\n"), "all good\n");
        assert_eq!(settled("\x1b]0;a title\x07ls\x08\x08cd"), "cd");
    }

    #[test]
    fn colours_that_end_one_by_one_leave_nothing_behind() {
        let line = "\x1b[1m\x1b[32mok\x1b[39m\x1b[22m \x1b[38;5;8m3 ms\x1b[39m\n";
        let clean = "\x1b[1;32mok\x1b[0m \x1b[38;5;8m3 ms\x1b[0m\n";
        assert_eq!(settled(&line.repeat(500)), clean.repeat(500));
        assert_eq!(
            settled("\x1b[38;2;1;2;3;44ma\x1b[49mb"),
            "\x1b[38;2;1;2;3;44ma\x1b[0m\x1b[38;2;1;2;3mb\x1b[0m"
        );
    }

    #[test]
    fn a_cursor_sent_far_away_takes_no_memory() {
        let far = settled(&format!("a{}b", "\x1b[1000C\x1b[1000B".repeat(3000)));
        assert!(far.len() < 5000 && !far.contains('\n'));
    }

    #[test]
    fn keeps_the_end_of_a_long_output() {
        let output: String = (1..=100).map(|line| format!("{line}\n")).collect();
        let (kept, whole) = end(&output);
        assert_eq!(whole, Some(output));
        assert_eq!(kept.lines().count(), LINES);
        assert!(kept.ends_with("100"));
        assert_eq!(end("a\nb\n"), ("a\nb".into(), None));
        // A bar that was drawn anew ten thousand times is one line.
        let bar: String = (0..10_000).map(|step| format!("\r{step} of 10000")).collect();
        assert_eq!(end(&bar), ("9999 of 10000".into(), Some(bar)));
    }
}

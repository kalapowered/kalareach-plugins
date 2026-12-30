// SPDX-License-Identifier: Apache-2.0

//! What a text means to cmd: the commands that it runs, and whether the rest of it is still to
//! come.

use kr_plugin::api::call::Words;
use kr_shell::words::Split;
use std::iter::Peekable;
use std::str::Chars;

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
    /// The words of the command so far.
    words: Vec<String>,
    word: Option<String>,
    /// The brackets that are open.
    depth: usize,
    /// The text ends in a `^`.
    joined: bool,
    split: Split,
}

/// A command stands behind them.
const LEADS: [&str; 2] = ["do", "else"];

/// Behind its condition a command can stand, which isn't looked for.
fn conditional(word: &str) -> bool {
    word.eq_ignore_ascii_case("if") || word.eq_ignore_ascii_case("for")
}

/// The commands of a text, and whether the rest of it is still to come. `dir |` and `dir &&` are
/// mistakes here and don't go on.
pub fn read(text: &str) -> (Split, bool) {
    let split = Split { commands: Vec::new(), sure: true };
    let rest = text.chars().peekable();
    let mut reader = Reader { rest, words: Vec::new(), word: None, depth: 0, joined: false, split };
    reader.read();
    (reader.split, reader.joined || reader.depth > 0)
}

impl Reader<'_> {
    fn read(&mut self) {
        while let Some(c) = self.rest.next() {
            match c {
                '\n' | '&' | '|' => self.end_command(),
                '^' => match self.rest.next() {
                    Some('\n') | None => self.joined = self.rest.peek().is_none(),
                    Some(c) => self.push(c),
                },
                '"' => {
                    self.word.get_or_insert_default();
                    while let Some(c) = self.rest.next_if(|c| !"\"\n".contains(*c)) {
                        self.push(c);
                    }
                    self.rest.next_if_eq(&'"');
                }
                '(' if self.begins() => {
                    self.end_command();
                    self.depth += 1;
                }
                ')' if self.depth > 0 => {
                    self.end_command();
                    self.depth -= 1;
                }
                '<' | '>' => {
                    // The number of an output, as in `2>nul`.
                    self.word.take_if(|word| word.chars().all(|c| c.is_ascii_digit()));
                    self.end_word();
                    while self.rest.next_if(|c| "> \t".contains(*c)).is_some() {}
                    while self.rest.next_if(|c| !" \t\n&|<>()".contains(*c)).is_some() {}
                }
                '@' if self.words.is_empty() && self.word.is_none() => {}
                c if c.is_whitespace() => self.end_word(),
                c => self.push(c),
            }
        }
        self.end_command();
    }

    fn push(&mut self, c: char) {
        self.split.sure &= c != '%';
        self.word.get_or_insert_default().push(c);
    }

    /// A bracket holds commands where one can stand, and otherwise it is a letter.
    fn begins(&mut self) -> bool {
        self.word.is_none() && self.words.first().is_none_or(|first| conditional(first))
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else { return };
        let first = self.words.is_empty();
        if first && (word.eq_ignore_ascii_case("rem") || word.starts_with("::")) {
            while self.rest.next_if(|c| *c != '\n').is_some() {}
        } else if !(first && LEADS.iter().any(|name| word.eq_ignore_ascii_case(name))) {
            self.words.push(word);
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        let words = std::mem::take(&mut self.words);
        let Some(first) = words.first() else { return };
        let runs = !conditional(first);
        self.split.sure &= runs;
        let program = words.iter().position(|word| !word.eq_ignore_ascii_case("call"));
        let program = program.filter(|_| runs).and_then(|at| u16::try_from(at).ok());
        self.split.commands.push(Words { words, program });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As cmd answered them itself.
    #[test]
    fn a_bracket_is_open_only_where_a_command_can_stand() {
        for text in [
            "echo a ^\n",
            "(\n",
            "@(\n",
            "((\n",
            "(echo a\n",
            "if 1==1 (\n",
            "if exist x (echo a) else (\n",
            "for %i in (1 2\n",
            "for %i in (1 2) do (\necho %i\n",
            "echo a & (\n",
            "echo a | (\n",
            "echo ^\"a ^\n",
        ] {
            assert!(read(text).1, "{text}");
        }
        for text in [
            "dir |\n",
            "echo a &&\n",
            "echo a^^\n",
            "echo \"a ^\n",
            "echo (\n",
            "echo a (\n",
            "rem (\n",
            ":: (\n",
            "call (\n",
            "set x=(\n",
            "if 1==1\n",
            "for %i in (1 2) do (\necho %i\n)\n",
            "cd C:\\a\\\n",
            "echo \"it\n",
        ] {
            assert!(!read(text).1, "{text}");
        }
    }

    #[test]
    fn each_command_of_a_line_begins_with_a_word() {
        for (line, begins, sure) in [
            ("claude", "claude", true),
            (r"cd /d C:\it's && clc --model opus", "cd clc", true),
            (r#""C:\a b\c.exe" x 2>nul & @echo a>b.txt"#, r"C:\a b\c.exe echo", true),
            ("(cd shop & call clc) > file", "cd clc", true),
            ("claude %1", "claude", false),
            ("if exist x claude", "", false),
        ] {
            let split = read(line).0;
            let names: Vec<_> = split.commands.iter().filter_map(Words::name).collect();
            assert_eq!((names.join(" ").as_str(), split.sure), (begins, sure), "{line}");
        }
    }
}

// SPDX-License-Identifier: Apache-2.0

//! A line as the commands that it holds, each as its words.

use kr_plugin_api::call::{Answer, Words};
use std::iter::Peekable;
use std::str::Chars;

/// What a line would run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    pub commands: Vec<Words>,
    /// False where only the shell can tell what a word becomes, as with `$NAME`. What stands
    /// before a program doesn't count.
    pub sure: bool,
    /// What `<` and `>` read from and write to.
    pub files: Vec<String>,
}

impl From<Split> for Answer {
    fn from(split: Split) -> Answer {
        Answer::Split { commands: split.commands, sure: split.sure, files: split.files }
    }
}

/// Where one stands, only the shell knows what the word becomes.
const UNSURE: &str = "$`*?[{";
/// The same between double quotes.
const UNSURE_IN_DOUBLE: &str = "$`";

/// What differs between these shells.
pub struct Syntax {
    /// `\` means something between single quotes too.
    escape_in_single: bool,
    /// `<<END`.
    documents: bool,
    /// They run the command that follows them.
    own: &'static [&'static str],
}

pub const POSIX: Syntax = Syntax {
    escape_in_single: false,
    documents: true,
    own: &[
        "!",
        "builtin",
        "command",
        "coproc",
        "do",
        "elif",
        "else",
        "exec",
        "if",
        "nocorrect",
        "noglob",
        "then",
        "time",
        "until",
        "while",
    ],
};

pub const FISH: Syntax = Syntax {
    escape_in_single: true,
    documents: false,
    own: &["!", "and", "begin", "builtin", "command", "else", "exec", "if", "not", "or", "time"],
};

/// What the next word is for.
#[derive(PartialEq)]
enum Next {
    Word,
    /// A file that the output goes to.
    File,
    /// The end of a document.
    End,
}

struct Reader<'a> {
    syntax: &'a Syntax,
    chars: Peekable<Chars<'a>>,
    word: Option<String>,
    unsure: bool,
    next: Next,
    /// The words of the command so far, and whether each is what it will be.
    words: Vec<(String, bool)>,
    /// The ends of the documents that begin on the next line.
    documents: Vec<String>,
    all: Split,
}

pub fn split(line: &str, syntax: &Syntax) -> Split {
    let all = Split { sure: true, ..Split::default() };
    let (words, documents) = (Vec::new(), Vec::new());
    let (word, unsure, next) = (None, false, Next::Word);
    let chars = line.chars().peekable();
    let mut reader = Reader { syntax, chars, word, unsure, next, words, documents, all };
    reader.read();
    reader.all
}

impl Reader<'_> {
    fn read(&mut self) {
        while let Some(c) = self.chars.next() {
            match c {
                '"' => self.quoted(c),
                '\'' => self.quoted(c),
                '\\' => match self.chars.next() {
                    None | Some('\n') => {}
                    Some(c) => self.push(c),
                },
                '#' if self.word.is_none() => while self.chars.next_if(|c| *c != '\n').is_some() {},
                '\n' => {
                    self.end_command();
                    let documents = std::mem::take(&mut self.documents);
                    self.skip(documents);
                }
                '&' if self.chars.peek() == Some(&'>') => self.end_word(),
                '<' | '>' => self.redirect(c),
                ';' | '|' | '&' | '(' | ')' => self.end_command(),
                '`' if self.syntax.documents => self.end_command(),
                '{' | '}' if self.word.is_none() => self.end_command(),
                c if c.is_whitespace() => self.end_word(),
                c => {
                    self.unsure |= UNSURE.contains(c);
                    self.push(c);
                }
            }
        }
        self.end_command();
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_default().push(c);
    }

    fn quoted(&mut self, end: char) {
        let double = end == '"';
        let escapes = double || self.syntax.escape_in_single;
        self.word.get_or_insert_default();
        // `"$(cat <<'END'` is how a text of several lines gets into one word. A quote in it ends
        // nothing.
        let (mut runs, mut documents) = (false, Vec::new());
        while let Some(c) = self.chars.next() {
            if c == '\n' && !documents.is_empty() {
                self.skip(std::mem::take(&mut documents));
                continue;
            }
            runs |=
                double && c == '(' && self.word.as_ref().is_some_and(|word| word.ends_with('$'));
            if runs && self.syntax.documents && c == '<' && self.chars.next_if_eq(&'<').is_some() {
                documents.extend(self.end_of_document());
            } else if c == end {
                return;
            } else if escapes && c == '\\' {
                let means =
                    |next: &char| *next == end || *next == '\\' || double && "$`\n".contains(*next);
                match self.chars.next_if(means) {
                    Some('\n') => {}
                    next => self.push(next.unwrap_or(c)),
                }
                continue;
            }
            self.unsure |= double && UNSURE_IN_DOUBLE.contains(c);
            self.push(c);
        }
        // The rest comes with the next line.
        self.unsure = true;
    }

    fn redirect(&mut self, c: char) {
        // The number of an output, as in `2>`.
        self.word.take_if(|word| word.chars().all(|c| c.is_ascii_digit()));
        self.end_word();
        let documents = c == '<' && self.syntax.documents && self.chars.next_if_eq(&'<').is_some();
        self.next = if documents && self.chars.next_if_eq(&'<').is_none() {
            self.chars.next_if_eq(&'-');
            Next::End
        } else {
            while self.chars.next_if(|c| ">&|".contains(*c)).is_some() {}
            Next::File
        };
    }

    fn end_word(&mut self) {
        let unsure = std::mem::take(&mut self.unsure);
        let Some(word) = self.word.take() else { return };
        match std::mem::replace(&mut self.next, Next::Word) {
            Next::Word => self.words.push((word, !unsure)),
            // `2>&1` names no file.
            Next::File if word.chars().all(|c| c.is_ascii_digit()) => {}
            Next::File => self.all.files.push(word),
            Next::End => self.documents.push(word),
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.next = Next::Word;
        let words = std::mem::take(&mut self.words);
        if words.is_empty() {
            return;
        }
        let at = self.program(&words);
        let program = u16::try_from(at).ok().filter(|_| at < words.len());
        self.all.sure &= words[at..].iter().all(|(_, sure)| *sure);
        let words = words.into_iter().map(|(word, _)| word).collect();
        self.all.commands.push(Words { words, program });
    }

    fn program(&self, words: &[(String, bool)]) -> usize {
        let mut at = 0;
        while let Some((word, _)) = words.get(at) {
            let own = self.syntax.own.contains(&word.as_str());
            let options = words[at + 1..].iter().take_while(|(word, _)| word.starts_with('-'));
            let options = if own { options.count() } else { 0 };
            // `command -v name` only says where it is.
            if !(own || sets(word)) || word == "command" && options > 0 {
                break;
            }
            at += 1 + options;
        }
        at
    }

    /// The word that ends one, behind `<<`. None of `<<<`, nor of a number that is shifted.
    fn end_of_document(&mut self) -> Option<String> {
        while self.chars.next_if(|c| "- '\"\\".contains(*c)).is_some() {}
        let mut end = String::new();
        while let Some(c) = self.chars.next_if(|c| c.is_alphanumeric() || *c == '_') {
            end.push(c);
        }
        Some(end).filter(|end| end.starts_with(|c: char| !c.is_ascii_digit()))
    }

    /// Past the text of documents, which is no command.
    fn skip(&mut self, documents: Vec<String>) {
        for end in documents {
            loop {
                let mut line = String::new();
                while let Some(c) = self.chars.next_if(|c| *c != '\n') {
                    line.push(c);
                }
                if self.chars.next().is_none() || line.trim() == end {
                    break;
                }
            }
        }
    }
}

/// `NAME=value`, in front of a command.
fn sets(word: &str) -> bool {
    let name = |name: &str| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    word.split_once('=').is_some_and(|(before, _)| !before.is_empty() && name(before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_of_a_line_begins_with_a_word() {
        let begins = |line: &str, syntax: &Syntax| {
            let split = split(line, syntax);
            split.commands.iter().filter_map(Words::name).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(begins("clc", &POSIX), "clc");
        assert_eq!(begins("cd ~/shop && FOO=1 clc --model opus; date", &POSIX), "cd clc date");
        assert_eq!(begins("(cd ~/shop && clc)", &POSIX), "cd clc");
        let asks = "claude 'Why does make && cc main.c fail?'; date";
        assert_eq!(begins(asks, &POSIX), "claude date");
        assert_eq!(begins(r"cd ~/Sarah\'s\ shop && clc", &POSIX), "cd clc");
        assert_eq!(begins("noglob exec -a x clc", &POSIX), "x");
        assert_eq!(begins("command -v clc", &POSIX), "command");
    }

    #[test]
    fn the_words_are_those_that_the_program_gets() {
        for (line, syntax, words, sure) in [
            (r#"a 'b c' "d e" f\ g"#, &POSIX, "a|b c|d e|f g", true),
            (r"a 'it'\''s'", &POSIX, "a|it's", true),
            (r"a 'it\'s'", &FISH, "a|it's", true),
            ("a > file 2>&1 b", &POSIX, "a|b", true),
            ("a &> file b", &POSIX, "a|b", true),
            ("a 2 > file", &POSIX, "a|2", true),
            ("KEY=\"$HOME/x\" a b", &POSIX, "a|b", true),
            ("a $B", &POSIX, "a|$B", false),
            ("a \"$B\"", &POSIX, "a|$B", false),
            ("a '$B'", &POSIX, "a|$B", true),
            ("a \"b", &POSIX, "a|b", false),
            ("a b # c", &POSIX, "a|b", true),
        ] {
            let split = split(line, syntax);
            assert_eq!(split.commands.len(), 1, "{line}");
            assert_eq!(split.commands[0].command().join("|"), words, "{line}");
            assert_eq!(split.sure, sure, "{line}");
        }
        let programs = |line: &str| {
            let split = split(line, &POSIX);
            split.commands.iter().filter_map(Words::name).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(programs("cat <<'END' && a\nb; c\nEND\nd"), "cat a d");
        let message = "git commit -m \"$(cat <<'END'\n5\" wide\nmake\nEND\n)\" && date";
        assert_eq!(programs(message), "git date");
        assert_eq!(programs("echo \"$((1 << n))\"\nmake"), "echo make");
    }
}

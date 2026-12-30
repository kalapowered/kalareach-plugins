// SPDX-License-Identifier: Apache-2.0

//! What a text means to PowerShell: the commands that it runs, and whether the rest of it is still
//! to come. Its editor keeps a line of which it is.

use kr_plugin::api::call::Words;
use kr_shell::words::Split;
use std::iter::Peekable;
use std::str::Chars;

pub struct Read {
    pub split: Split,
    /// It goes on by design. A quote that isn't closed doesn't count: it is nearly always a slip.
    pub open: bool,
}

pub fn read(text: &str) -> Read {
    let mut reader = Reader {
        rest: text.chars().peekable(),
        line: 0,
        groups: Vec::new(),
        slip: false,
        open: false,
        split: Split { commands: Vec::new(), sure: true },
    };
    reader.statements(None);
    Read { split: reader.split, open: reader.open }
}

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
    line: usize,
    /// The lines on which the brackets that are open now were opened.
    groups: Vec<usize>,
    /// The text ended within quotes.
    slip: bool,
    open: bool,
    split: Split,
}

/// What a statement can't end without.
#[derive(Clone, Copy, Default, PartialEq)]
enum Needs {
    #[default]
    Nothing,
    /// The other side of an operator.
    More,
    Block,
    /// `do { … }` its `while`, and that its condition.
    While,
    Condition,
    /// `try { … }`.
    Catch,
}

#[derive(Default)]
struct Word {
    text: String,
    /// It has a part that only the shell can work out.
    unsure: bool,
    /// Nothing in it stands in quotes or brackets.
    bare: bool,
}

impl Word {
    /// The `2` of `2> file`.
    fn is_output(&self) -> bool {
        self.bare && matches!(self.text.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "*")
    }

    /// It begins a part of a function, with this bracket behind it.
    fn part(&self, bracket: char) -> bool {
        let name = self.text.to_ascii_lowercase();
        let list = (bracket == '(') == (name == "param");
        self.bare && list && PARTS.contains(&name.as_str())
    }
}

#[derive(Default)]
struct Statement {
    words: Vec<Word>,
    word: Option<Word>,
    /// `if`, `do`, `function`.
    keyword: Option<String>,
    needs: Needs,
    /// `&` stands before the first word, which is a program then, also in quotes.
    called: bool,
    /// It gets what the one before it puts out.
    piped: bool,
    /// The next word is a file that output goes to.
    file: bool,
}

/// Groups within groups.
const DEEPEST: usize = 50;
const KEYWORDS: [&str; 16] = [
    "if", "elseif", "else", "while", "for", "foreach", "switch", "do", "try", "catch", "finally",
    "function", "filter", "class", "enum", "trap",
];
/// The parts of a function. Without a bracket behind it, each is a name like any other.
const PARTS: [&str; 6] = ["param", "begin", "process", "end", "clean", "dynamicparam"];
/// They start no program.
const LEAVES: [&str; 4] = ["exit", "throw", "break", "continue"];
/// What was typed behind the name of a function.
const PASSED_ON: [&str; 3] = ["@args", "$args", "@psboundparameters"];

/// PowerShell takes the curly quotes that a phone types for straight ones.
fn single(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}'..='\u{201b}')
}

fn double(c: char) -> bool {
    matches!(c, '"' | '\u{201c}'..='\u{201e}')
}

impl Statement {
    /// It computes something and runs no program, as `$a + 1` or a text in quotes.
    fn computes(&self) -> bool {
        let first = self.words.first().or(self.word.as_ref());
        !self.called
            && first.is_some_and(|word| {
                let starts = |c: char| c.is_ascii_digit() || "$@[(+-!".contains(c);
                !word.bare || word.text.starts_with(starts)
            })
    }

    fn goes_on(&self) -> bool {
        self.needs != Needs::Nothing || self.computes() && self.after_operator()
    }

    fn after_operator(&self) -> bool {
        let Some(last) = self.words.last().filter(|word| word.bare && self.word.is_none()) else {
            return false;
        };
        let text = last.text.as_str();
        let named = text.strip_prefix('-').is_some_and(|name| {
            self.words.len() > 1 && !name.is_empty() && name.chars().all(char::is_alphabetic)
        });
        let sign = text.ends_with(['+', '-', '*', '/', '%', '!'])
            || text.ends_with("..")
            || text.ends_with("??");
        named || sign && !text.ends_with("++") && !text.ends_with("--")
    }

    fn push(&mut self, c: char) {
        self.word().text.push(c);
    }

    fn word(&mut self) -> &mut Word {
        if self.needs == Needs::More {
            self.needs = Needs::Nothing;
        }
        self.word.get_or_insert_with(|| Word { bare: true, ..Word::default() })
    }

    /// A part that isn't read as it stands: in quotes, or a group.
    fn part(&mut self) -> &mut Word {
        let word = self.word();
        word.bare = false;
        word
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else { return };
        if std::mem::take(&mut self.file) {
            return;
        }
        let name = word.text.to_ascii_lowercase();
        let first = self.words.is_empty() && self.keyword.is_none();
        let keyword = word.bare && !self.called && !self.piped && KEYWORDS.contains(&&*name);
        let catches = self.needs == Needs::Catch && (name == "catch" || name == "finally");
        if self.needs == Needs::While && (name == "while" || name == "until") {
            self.needs = Needs::Condition;
        } else if catches || first && keyword {
            (self.keyword, self.needs) = (Some(name), Needs::Block);
        } else if first && word.bare && !self.called && name == "." {
            // It runs the script that follows, in this shell.
            self.called = true;
        } else {
            self.words.push(word);
        }
    }

    /// Behind a group. True once nothing more belongs to it.
    fn grouped(&mut self, end: char) -> bool {
        let keyword = self.keyword.as_deref();
        self.needs = match (self.needs, end) {
            (Needs::Block, '}') if keyword == Some("do") => Needs::While,
            (Needs::Block, '}') if keyword == Some("try") => Needs::Catch,
            (Needs::Block, '}') | (Needs::Condition, ')') => Needs::Nothing,
            (needs, _) => needs,
        };
        self.needs == Needs::Nothing
    }
}

impl Reader<'_> {
    fn next(&mut self) -> Option<char> {
        let c = self.rest.next()?;
        self.line += usize::from(c == '\n');
        Some(c)
    }

    /// Reads up to the bracket that ends the group, or to the end of the text.
    fn statements(&mut self, end: Option<char>) {
        let mut now = Statement::default();
        while let Some(c) = self.next() {
            match c {
                '\n' if now.goes_on()
                    || now.word.is_some() && {
                        now.end_word();
                        now.goes_on()
                    } => {}
                '\n' | ';' => self.finish(&mut now),
                c if c.is_whitespace() => now.end_word(),
                ')' | '}' => {
                    self.finish(&mut now);
                    if Some(c) == end {
                        return;
                    }
                }
                '#' if now.word.is_none() => while self.rest.next_if(|c| *c != '\n').is_some() {},
                '<' if self.rest.peek() == Some(&'#') => self.comment(),
                '`' => match self.next() {
                    None => now.needs = Needs::More,
                    Some('\n') if self.ends_here() => now.needs = Needs::More,
                    Some('\n') => {}
                    Some(c) => now.push(c),
                },
                '@' if self.rest.peek().is_some_and(|c| single(*c) || double(*c)) => {
                    self.document(&mut now);
                }
                '\'' | '\u{2018}'..='\u{201b}' => self.single(&mut now),
                '"' | '\u{201c}'..='\u{201e}' => self.double(&mut now),
                '$' if self.rest.next_if_eq(&'{').is_some() => {
                    now.word().unsure = true;
                    now.push('$');
                    while self.rest.next_if(|c| *c != '}').is_some() {}
                    self.open |= self.next().is_none();
                }
                '(' | '{' => self.group(&mut now, c),
                '|' | '&' => self.joined(&mut now, c),
                // Within a word they are letters. Behind the number of an output they aren't.
                '>' | '<' if now.word.as_ref().is_some_and(|it| it.bare && !it.is_output()) => {
                    now.push(c);
                }
                '>' | '<' => {
                    now.word.take_if(|word| word.is_output());
                    now.end_word();
                    self.rest.next_if_eq(&'>');
                    now.file = self.rest.next_if_eq(&'&').is_none();
                    if !now.file {
                        self.next();
                    }
                }
                // Not a comma of `$a = 1,2`, which has no words for a program either way.
                ',' => {
                    let word = now.word();
                    word.unsure = true;
                    word.text.push(',');
                    now.needs = if self.ends_here() { Needs::More } else { Needs::Nothing };
                }
                '=' if now.computes() => {
                    // What stands before it is a variable, and behind it a new statement begins.
                    now = Statement { needs: Needs::More, ..Statement::default() };
                }
                c => {
                    now.word().unsure |= "$*?".contains(c);
                    now.push(c);
                }
            }
        }
        if self.slip {
            return;
        }
        now.end_word();
        self.open |= end.is_some() || now.goes_on();
        self.finish(&mut now);
    }

    /// Nothing follows but blanks.
    fn ends_here(&self) -> bool {
        self.rest.clone().all(char::is_whitespace)
    }

    fn comment(&mut self) {
        let mut before = ' ';
        while let Some(c) = self.next() {
            if before == '#' && c == '>' {
                return;
            }
            before = c;
        }
        self.open = true;
    }

    fn group(&mut self, now: &mut Statement, begins: char) {
        if self.groups.len() == DEEPEST {
            // Nobody types that. Nothing is decided from it.
            self.split.sure = false;
            while self.rest.next().is_some() {}
            return;
        }
        let end = if begins == '(' { ')' } else { '}' };
        let table = now.word.as_ref().is_some_and(|word| word.text == "@") && begins == '{';
        // What a function does isn't done where it is written down, and a table has names in it that
        // are no commands.
        let kept = self.split.commands.len();
        let defines =
            matches!(now.keyword.as_deref(), Some("function" | "filter" | "class" | "enum"));
        if now.keyword.is_some() && now.words.is_empty() {
            now.end_word();
        }
        if now.keyword.is_none() && begins == '(' && now.needs != Needs::Condition {
            // `if(`, without a blank.
            now.word.take_if(|word| {
                let name = word.text.to_ascii_lowercase();
                let keyword = word.bare && now.words.is_empty() && !now.called && !now.piped;
                let keyword = keyword && KEYWORDS.contains(&&*name);
                if keyword {
                    (now.keyword, now.needs) = (Some(name), Needs::Block);
                }
                keyword
            });
        }
        if now.word.is_some() && now.words.is_empty() && now.keyword.is_none() && !table {
            let part = now.word.as_ref().is_some_and(|word| word.part(begins));
            if part || begins == '{' {
                now.end_word();
            }
        }
        if let [word] = &now.words[..]
            && now.word.is_none()
            && word.part(begins)
        {
            now.words.clear();
            now.keyword = Some(String::new());
            now.needs = if begins == '(' { Needs::Condition } else { Needs::Block };
        }
        self.groups.push(self.line);
        self.statements(Some(end));
        if self.slip {
            return;
        }
        self.groups.pop();
        if table || defines {
            self.split.commands.truncate(kept);
        }
        if now.keyword.is_some() {
            now.end_word();
            if now.grouped(end) {
                *now = Statement::default();
            }
            return;
        }
        let word = now.part();
        word.unsure = true;
        word.text.extend([begins, end]);
    }

    /// `|`, `||`, `&&`, and `&` by itself, which calls what follows it or leaves what stood before
    /// it running.
    fn joined(&mut self, now: &mut Statement, c: char) {
        let twice = self.rest.next_if_eq(&c).is_some();
        now.end_word();
        if c == '&' && !twice {
            let first = now.words.is_empty() && now.keyword.is_none();
            if first {
                now.called = true;
                now.needs = Needs::More;
            } else {
                self.finish(now);
            }
            return;
        }
        self.finish(now);
        now.needs = Needs::More;
        now.piped = !twice;
    }

    fn single(&mut self, now: &mut Statement) {
        let line = self.line;
        let word = now.part();
        while let Some(c) = self.next() {
            if single(c) && self.rest.next_if(|c| single(*c)).is_none() {
                return;
            }
            word.text.push(c);
        }
        self.slipped(line);
    }

    fn double(&mut self, now: &mut Statement) {
        let line = self.line;
        now.part();
        while let Some(c) = self.next() {
            let word = now.part();
            match c {
                c if double(c) => match self.rest.next_if(|c| double(*c)) {
                    Some(c) => word.text.push(c),
                    None => return,
                },
                '`' => match self.next() {
                    Some(c) if c.is_ascii_alphanumeric() => {
                        // `n is a new line, and there are more like it.
                        word.unsure = true;
                        word.text.push(c);
                    }
                    Some(c) => word.text.push(c),
                    None => break,
                },
                '$' if self.rest.next_if_eq(&'(').is_some() => {
                    word.text.push('$');
                    self.group(now, '(');
                    if self.slip {
                        return;
                    }
                }
                c => {
                    let named = |c: &char| c.is_alphanumeric() || "_{?$^:".contains(*c);
                    word.unsure |= c == '$' && self.rest.peek().is_some_and(named);
                    word.text.push(c);
                }
            }
        }
        self.slipped(line);
    }

    /// `@'`, and the text from the next line on up to a line that begins with `'@`.
    fn document(&mut self, now: &mut Statement) {
        let Some(quote) = self.next() else { return };
        let begins = self.rest.clone().find(|c| *c == '\n' || !c.is_whitespace());
        if begins.is_some_and(|c| c != '\n') {
            // An error, and PowerShell says so.
            return if single(quote) { self.single(now) } else { self.double(now) };
        }
        while self.next().is_some_and(|c| c != '\n') {}
        let same = |c: char| if single(quote) { single(c) } else { double(c) };
        let mut text = String::new();
        while self.rest.peek().is_some() {
            let mut line = self.rest.clone();
            if line.next().is_some_and(same) && line.next() == Some('@') {
                self.rest = line;
                let word = now.part();
                word.unsure |= double(quote) && text.contains(['$', '`']);
                word.text.push_str(text.trim_end_matches('\n'));
                return;
            }
            while let Some(c) = self.next() {
                text.push(c);
                if c == '\n' {
                    break;
                }
            }
        }
        self.open = true;
    }

    /// The text ended within quotes that began on this line. What was open before goes on.
    fn slipped(&mut self, line: usize) {
        self.slip = true;
        self.open = self.groups.first().is_some_and(|group| *group < line);
    }

    fn finish(&mut self, now: &mut Statement) {
        now.end_word();
        let computes = now.computes();
        let Statement { words, keyword, called, .. } = std::mem::take(now);
        if keyword.is_some() || words.is_empty() {
            return;
        }
        let passed =
            |word: &Word| word.bare && PASSED_ON.contains(&word.text.to_ascii_lowercase().as_str());
        let mut words: Vec<Word> = words.into_iter().filter(|word| !passed(word)).collect();
        let own = |word: &Word, name: &str| word.bare && word.text.eq_ignore_ascii_case(name);
        if words.first().is_some_and(|word| own(word, "return")) {
            words.remove(0);
        }
        let Some(first) = words.first() else { return };
        if LEAVES.iter().any(|name| own(first, name)) {
            return;
        }
        // `& { … }` runs what is in it, which has been read.
        let block = called && first.text == "{}";
        if computes || block {
            return;
        }
        self.split.sure &= words.iter().all(|word| !word.unsure);
        let words = words.into_iter().map(|word| word.text).collect();
        self.split.commands.push(Words { words, program: Some(0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::text::base64;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    /// A text, whether the rest of it is still to come, and the programs in it.
    const TEXTS: &[(&str, bool, &str)] = &[
        ("ls", false, "ls"),
        ("ls |", true, "ls"),
        ("ls | # note", true, "ls"),
        (r"cd C:\Users\", false, "cd"),
        (r#"cd "C:\a\""#, false, "cd"),
        ("echo a `", true, "echo"),
        ("echo a`\n  b", false, "echo"),
        ("echo a,", true, "echo"),
        ("echo a,b c", false, "echo"),
        ("echo a # {", false, "echo"),
        ("echo a^", false, "echo"),
        ("if ($a)", true, ""),
        ("if($a){", true, ""),
        ("if ($a) {\nls\n}", false, "ls"),
        ("if ($a) { ls } else", true, "ls"),
        ("if ($a) { ls }\nelseif ($b) { cat c }", false, "cat ls"),
        ("foreach ($x in 1..3) {", true, ""),
        ("for ($i = 0; $i -lt 3; $i++) { ls $i }", false, "ls"),
        ("while ($true) { ls; sleep 1 }", false, "ls sleep"),
        ("switch ($a) { 1 { ls } default { cat b } }", false, "cat ls"),
        ("do { ls }", true, "ls"),
        ("do { ls } while ($a)", false, "ls"),
        ("try { ls }", true, "ls"),
        ("try { ls } catch { cat a }", false, "cat ls"),
        ("function f", true, ""),
        ("function f {\n  ls\n}\nf", false, "f"),
        ("param([string]$a = 'x')\nclaude $a", false, "claude"),
        ("begin { ls } process { cat a } end { sort b }", false, "cat ls sort"),
        ("echo @'\nabc", true, "echo"),
        ("echo @'\nit's\n'@", false, "echo"),
        ("echo @'\n'@", false, "echo"),
        ("echo @'\n '@\n'@; ls", false, "echo ls"),
        ("$x = @{", true, ""),
        ("$x = @{ a = 1; b = 'c' }", false, ""),
        ("$x = @(1, 2", true, ""),
        ("$x =", true, ""),
        ("$x = ls -Force", false, "ls"),
        ("$x += ls", false, "ls"),
        ("$x = if ($b) { ls } else { cat c }", false, "cat ls"),
        ("$env:X = '1'; claude --model opus", false, "claude"),
        ("$p = Start-Process a -PassThru; $p.Id", false, "Start-Process"),
        ("1 +", true, ""),
        ("$a -eq", true, ""),
        ("$a -eq 1", false, ""),
        ("$i++", false, ""),
        ("-not $a", false, ""),
        ("[Math]::Max(1,", true, ""),
        ("[Math]::Max(1, 2)", false, ""),
        ("$a.Foo().Bar", false, ""),
        ("(ls).Count", false, "ls"),
        ("echo ${", true, "echo"),
        ("echo $(ls", true, "echo ls"),
        ("echo \"a $(ls -l) b\"", false, "echo ls"),
        ("echo 'it''s'", false, "echo"),
        ("echo \u{201c}a b\u{201d} \u{2018}it\u{2019}", false, "echo"),
        ("<# note", true, ""),
        ("<# note #> ls", false, "ls"),
        ("& 'C:\\a\\x.exe' --a 'b c'", false, "C:\\a\\x.exe"),
        (r". .\a.ps1 x", false, r".\a.ps1"),
        ("& {", true, ""),
        ("ls | where { $_.Name -eq 'a' } | sort", false, "ls sort where"),
        ("ls | foreach { cat $_ }", false, "cat foreach ls"),
        ("1..3 | foreach {", true, "foreach"),
        ("ls >> a.txt b", false, "ls"),
        ("ls 2>$null", false, "ls"),
        ("ls>f a", false, "ls>f"),
        ("return claude", false, "claude"),
        ("ls; exit 1", false, "ls"),
        ("npm i --save-dev @types/node", false, "npm"),
        ("docker run -v ${PWD}:/a b", false, "docker"),
    ];

    fn names(text: &str) -> String {
        let split = read(text).split;
        let mut names: Vec<_> = split.commands.iter().filter_map(Words::name).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.join(" ")
    }

    #[test]
    fn a_text_is_read_as_powershell_reads_it() {
        for (text, open, programs) in TEXTS {
            assert_eq!((read(text).open, names(text).as_str()), (*open, *programs), "{text}");
            // The host gives each line its end.
            assert_eq!(read(&format!("{text}\n")).open, *open, "{text}");
        }
    }

    /// The same of PowerShell's own reader, where there is one.
    #[test]
    fn powershell_itself_agrees() {
        const ASK: &str = r#"
            using namespace System.Management.Automation.Language
            [Console]::InputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
            foreach ($text in [Console]::In.ReadToEnd() -split "`0") {
                $words = $errors = $null
                $read = [Parser]::ParseInput($text, [ref]$words, [ref]$errors)
                $open = [bool]($errors | Where-Object IncompleteInput)
                $names = $read.FindAll({ $args[0] -is [CommandAst] }, $true) | Where-Object {
                    for ($in = $_.Parent; $in -and $in -isnot [FunctionDefinitionAst]; $in = $in.Parent) {}
                    -not $in
                } | ForEach-Object { $_.GetCommandName() } | Where-Object { $_ } | Sort-Object
                "$open $($names -join ' ')".Trim()
            }"#;
        let script: Vec<u8> = ASK.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let asked = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
            .arg(base64(&script))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        let Ok(mut asked) = asked else { return };
        let texts: Vec<_> = TEXTS.iter().map(|(text, ..)| *text).collect();
        asked.stdin.take().unwrap().write_all(texts.join("\0").as_bytes()).unwrap();
        let said = asked.wait_with_output().unwrap().stdout;
        let said = String::from_utf8(said).unwrap();
        let said: Vec<_> = said.lines().collect();
        let mine: Vec<_> = TEXTS
            .iter()
            .map(|(text, open, _)| {
                let open = if *open { "True" } else { "False" };
                format!("{open} {}", names(text)).trim().to_owned()
            })
            .collect();
        assert_eq!(said.len(), mine.len(), "{said:?}");
        for ((text, mine), said) in texts.iter().zip(&mine).zip(&said) {
            assert_eq!(mine, said, "{text}");
        }
    }

    #[test]
    fn a_quote_that_is_not_closed_opens_nothing() {
        for (text, open) in [
            ("echo don't", false),
            ("echo \"it\n", false),
            ("if ($a) { echo \"it\n", false),
            ("if ($a) {\necho \"it\n", true),
        ] {
            assert_eq!(read(text).open, open, "{text}");
        }
    }

    #[test]
    fn the_words_are_those_that_the_program_gets() {
        for (text, words, sure) in [
            ("claude --yolo @args", "claude|--yolo", true),
            ("claude -p 'it''s' \"say \"\"hi\"\"\"", "claude|-p|it's|say \"hi\"", true),
            (r"& 'C:\a b\c.exe' d\ e` f", r"C:\a b\c.exe|d\|e f", true),
            ("claude \"$a\" 2>&1", "claude|$a", false),
            ("claude \"5$ $\"", "claude|5$ $", true),
            ("claude (ls)", "claude|()", false),
        ] {
            let split = read(text).split;
            let words = (words.to_owned(), sure);
            assert_eq!(
                (split.commands.last().unwrap().words.join("|"), split.sure),
                words,
                "{text}"
            );
        }
    }

    /// PowerShell would wait for the rest of a function, and so would every line after it.
    #[test]
    fn a_program_named_like_a_part_of_a_function_is_a_program() {
        for name in PARTS {
            assert_eq!((read(name).open, names(name).as_str()), (false, name));
        }
    }

    #[test]
    fn what_nobody_types_is_read_to_its_end() {
        for text in ["(".repeat(200_000), "echo \"$(".repeat(50_000)] {
            assert!(!read(&text).split.sure);
        }
    }
}

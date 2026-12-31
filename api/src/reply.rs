// SPDX-License-Identifier: Apache-2.0

//! What an agent's reply says: its words without the signs of Markdown, and the question that it ends
//! on. The agent has stopped there and waits for the person, but says so only in its words. Everybody
//! who shows it asks here, so that the line of a session, the list and a notification never differ.

use std::ops::Range;

pub struct Reply {
    /// A line for each one that has words. An item of a list keeps its mark. Code is left out, as it
    /// can hold a key and this can stand on a locked phone, unless there is nothing else: then this is
    /// its first line.
    pub words: String,
    question: Option<Question>,
}

/// Places in [`Reply::words`].
struct Question {
    /// Where what is said before it ends, and where to begin to read it: with the mark of the first
    /// item where more than one of a list asks.
    before: usize,
    from: usize,
    /// Each question, with what is said behind it up to the next one of its paragraph. There is more
    /// than one paragraph only where the items of a list ask.
    asked: Vec<Range<usize>>,
    /// What its paragraph says behind the last one: "Otherwise I stop here."
    remark: Range<usize>,
    /// Whether it wants an answer. "Why was it red? The clock was wrong." has it already, where the
    /// reply begins so. Behind something else a remark is more often one like "Otherwise I stop here."
    open: bool,
}

impl Reply {
    pub fn read(markdown: &str) -> Reply {
        let mut signs = Vec::new();
        let parts = parts(markdown, &mut signs);
        let asks = signs.iter().any(|(sign, own)| *own && ASKS.contains(sign));
        let found = if asks { question(&signs, &parts) } else { None };
        let bytes = |at: usize| signs[..at].iter().map(|(sign, _)| sign.len_utf8()).sum::<usize>();
        let place = |at: &Range<usize>| bytes(at.start)..bytes(at.end);
        let question = found.map(|found| Question {
            before: bytes(found.before),
            from: bytes(found.from),
            asked: found.asked.iter().map(place).collect(),
            remark: place(&found.remark),
            open: found.remark.is_empty()
                || signs[..found.first].iter().any(|(sign, _)| sign.is_alphanumeric()),
        });
        Reply { words: signs.iter().map(|(sign, _)| sign).collect(), question }
    }

    /// The question in one line and without a remark, if it wants an answer.
    pub fn asks(&self) -> Option<String> {
        let question = self.question.as_ref().filter(|question| question.open)?;
        Some(self.line(&question.asked))
    }

    /// All words, with the question and what stands below it before the rest, if it wants an answer.
    pub fn question_first(&self) -> Option<String> {
        let question = self.question.as_ref().filter(|question| question.open)?;
        Some(match self.words[..question.before].trim_end() {
            "" => self.words.clone(),
            before => format!("{}\n{before}", &self.words[question.from..]),
        })
    }

    /// The first words, in at most [`MOST`] characters and "…".
    pub fn first_words(&self) -> String {
        let first = self.words.lines().next().unwrap_or_default();
        short(first.trim_start_matches(['-', '*', ' ']))
    }

    /// What a turn that has finished is told with: the question, else the first words. Whoever is
    /// asked something reads that on the locked phone, not how the report before it began. At most
    /// [`MOST`] characters and "…".
    pub fn closing(&self) -> String {
        let Some(Question { asked, remark, .. }) = &self.question else {
            return self.first_words();
        };
        // All of them, else the last ones that fit together.
        for from in 0..asked.len() {
            let line = self.line(&asked[from..]);
            if from == 0 && line.chars().count() <= MOST {
                let whole: Vec<_> = asked.iter().chain([remark]).cloned().collect();
                return short(&self.line(&whole));
            } else if line.chars().count() <= MOST {
                return format!("…{line}");
            }
        }
        // The end of a question says what is asked.
        let line: Vec<char> = self.line(&asked[asked.len() - 1..]).chars().collect();
        let end = &line[line.len() - MOST..];
        let word = end[..WORD].iter().position(|sign| sign.is_whitespace()).map_or(0, |at| at + 1);
        format!("…{}", end[word..].iter().collect::<String>())
    }

    /// What stands at these places, in one line.
    fn line(&self, places: &[Range<usize>]) -> String {
        let mut line = String::new();
        for (number, place) in places.iter().enumerate() {
            if number > 0 && places[number - 1].end < place.start {
                line.push(' ');
            }
            line.push_str(&self.words[place.clone()].replace('\n', " "));
        }
        line.trim().to_owned()
    }
}

fn short(line: &str) -> String {
    match line.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// How many characters the line of a session has room for.
const MOST: usize = 120;
/// How far a cut moves on to begin with a whole word.
const WORD: usize = 20;

/// A sign of the words, and whether it is one of the agent's own: not of code, nor of a link.
type Sign = (char, bool);

/// Of a longer paragraph only the end is looked at, in signs.
const LOOK: usize = 4000;
/// "Shall I?" says nothing. A question that is shorter than this has the sentence before it with it.
const LEAST: usize = 12;
/// A paragraph of its own behind the question is a remark up to here.
const REMARK: usize = 120;
/// No question has more lists and pieces of code below it.
const PARTS: usize = 20;
/// How long lines are that somebody has wrapped. Behind any other one something new begins.
const WRAPPED: Range<usize> = 60..101;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Words,
    /// The title of what is below it.
    Title,
    List,
    /// Code or a table, which a question can be about.
    Shown,
}

/// Places here count signs.
struct Part {
    kind: Kind,
    /// All of it is bold.
    bold: bool,
    /// The paragraph, or each item of the list without its mark.
    texts: Vec<Range<usize>>,
}

/// Reads all lines into `out`.
fn parts(markdown: &str, out: &mut Vec<Sign>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    // The signs that end the code that a line is in.
    let mut fence = None;
    let mut code = "";
    let mut blank = true;
    for line in markdown.lines() {
        let text = line.trim().trim_start_matches(['>', ' ']);
        let after_blank = std::mem::replace(&mut blank, text.is_empty());
        let last = parts.last().map(|part| part.kind);
        let ticks = text.len() - text.trim_start_matches(['`', '~']).len();
        if let Some(end) = fence {
            if text.starts_with(end) && ticks == text.len() {
                fence = None;
            } else if code.is_empty() {
                code = text;
            }
            continue;
        }
        if ticks >= 3 && !text[ticks..].contains('`') {
            fence = Some(&text[..ticks]);
            if last != Some(Kind::Shown) {
                parts.push(Part { kind: Kind::Shown, bold: false, texts: Vec::new() });
            }
            continue;
        }
        if text.chars().all(|sign| "-*_=|: ".contains(sign)) {
            blank = true;
            continue;
        }
        let (kind, mark, text) = if text.starts_with('|') {
            (Kind::Shown, "", text)
        } else if let Some((mark, item)) = item(text) {
            (Kind::List, mark, item)
        } else if last == Some(Kind::List) && line.starts_with([' ', '\t']) {
            (Kind::List, "", text)
        } else if text.starts_with('#') {
            (Kind::Title, "", text.trim_start_matches(['#', ' ']))
        } else {
            (Kind::Words, "", text)
        };
        let place = add_line(out, mark, |out| read(text, kind != Kind::Shown, out));
        if last != Some(kind) || kind == Kind::Title || kind == Kind::Words && after_blank {
            parts.push(Part { kind, bold: true, texts: Vec::new() });
        }
        let Some(part) = parts.last_mut() else { continue };
        let inside = text.strip_prefix("**").and_then(|text| text.strip_suffix("**"));
        part.bold &= inside.is_some_and(|text| !text.contains("**"));
        match part.texts.last_mut() {
            Some(before) if mark.is_empty() => before.end = place.end,
            _ => part.texts.push(place),
        }
    }
    if out.is_empty() {
        add_line(out, "", |out| add(out, code, false));
    }
    parts
}

/// Puts a line behind the others. Returns the place of what stands behind its mark.
fn add_line(out: &mut Vec<Sign>, mark: &str, text: impl FnOnce(&mut Vec<Sign>)) -> Range<usize> {
    let mut line = Vec::new();
    text(&mut line);
    // A row of spaces reads as one.
    line.dedup_by(|b, a| a.0.is_whitespace() && b.0.is_whitespace());
    let words = line.iter().position(|(sign, _)| !sign.is_whitespace());
    let Some(first) = words else { return out.len()..out.len() };
    if !out.is_empty() {
        out.push(('\n', true));
    }
    if !mark.is_empty() {
        add(out, mark, true);
        out.push((' ', true));
    }
    let start = out.len();
    out.extend(line.drain(first..));
    if out.last().is_some_and(|(sign, _)| sign.is_whitespace()) {
        out.pop();
    }
    start..out.len()
}

fn add(out: &mut Vec<Sign>, text: &str, own: bool) {
    out.extend(text.chars().map(|sign| (sign, own)));
}

/// The mark of an item of a list and what the item says: "-", "1.", "2)", "(a)", and those in bold.
fn item(line: &str) -> Option<(&str, &str)> {
    if ["- ", "* ", "+ ", "• "].iter().any(|mark| line.starts_with(mark)) {
        return line.split_once(' ');
    }
    let bare = line.trim_start_matches("**").trim_start_matches('(');
    let (mark, behind) = bare.split_once(['.', ')'])?;
    let number = mark.len() <= 3 && mark.bytes().all(|sign| sign.is_ascii_digit());
    let letter = mark.len() == 1 && mark.starts_with(|sign: char| sign.is_ascii_alphabetic());
    let item = behind.strip_prefix("**").unwrap_or(behind).strip_prefix(' ')?;
    let from = line.len() - bare.len();
    let from = from - usize::from(line[..from].ends_with('('));
    ((number || letter) && !mark.is_empty()).then(|| (&line[from..line.len() - behind.len()], item))
}

/// Reads a line of Markdown.
fn read(line: &str, own: bool, out: &mut Vec<Sign>) {
    let mut rest = line;
    while let Some(at) = rest.find(['`', '[', '*']) {
        add(out, &rest[..at], own);
        rest = &rest[at..];
        // Code in "``" can have a "`" in it.
        let ticks = rest.len() - rest.trim_start_matches('`').len();
        if let Some((text, behind)) = link(rest) {
            // It is a picture with this sign before it.
            if out.last().is_some_and(|(sign, _)| *sign == '!') {
                out.pop();
            }
            read(text, false, out);
            rest = behind;
        } else if ticks > 0 {
            let (marks, behind) = rest.split_at(ticks);
            rest = behind;
            if let Some((code, behind)) = behind.split_once(marks) {
                add(out, code, false);
                rest = behind;
            }
        } else {
            let bold = rest.starts_with("**");
            if !bold {
                add(out, &rest[..1], own);
            }
            rest = &rest[1 + usize::from(bold)..];
        }
    }
    add(out, rest, own);
}

/// The text of the `[text](address)` that this starts with, and what is behind it.
fn link(from: &str) -> Option<(&str, &str)> {
    let text = within(from, '[', ']')?;
    let address = within(&from[text.len() + 2..], '(', ')')?;
    Some((text, &from[text.len() + address.len() + 4..]))
}

/// What is between the brackets that this starts with. There can be a few more of them inside, but a
/// line can also be all brackets, and nobody has to look for the end of each.
fn within(from: &str, open: char, close: char) -> Option<&str> {
    let mut deep = 0;
    for (at, sign) in from.char_indices() {
        deep += i32::from(sign == open) - i32::from(sign == close);
        if deep <= 0 {
            return from[..at].strip_prefix(open);
        }
        if deep > 4 {
            break;
        }
    }
    None
}

struct Found {
    before: usize,
    from: usize,
    /// Where the first question itself begins, without a sentence that it has with it.
    first: usize,
    asked: Vec<Range<usize>>,
    remark: Range<usize>,
}

fn question(signs: &[Sign], parts: &[Part]) -> Option<Found> {
    // Choices can be questions themselves, but the one above them says more.
    let mut listed = None;
    let mut remark = false;
    for (behind, part) in parts.iter().rev().take(PARTS).enumerate() {
        match part.kind {
            Kind::Shown => continue,
            Kind::Title if behind > 0 => break,
            _ => (),
        }
        // Behind a remark it has to be the question that the remark is about.
        // "**Why did it fail?**" is the title of the paragraph below it.
        let about = |found: &Found| !remark || found.remark.is_empty() && !part.bold;
        let found = asked(signs, part).filter(about);
        if part.kind == Kind::List {
            listed = listed.or(found);
            continue;
        }
        if found.is_some() || listed.is_some() {
            return found.or(listed);
        }
        // "Otherwise I stop here." can be a paragraph of its own.
        let long: usize = part.texts.iter().map(ExactSizeIterator::len).sum();
        if remark || long > REMARK {
            return None;
        }
        remark = true;
    }
    listed
}

/// What a part asks.
fn asked(signs: &[Sign], part: &Part) -> Option<Found> {
    let mut found: Option<Found> = None;
    let mut bytes = 0;
    // Of a long list its end.
    let texts = part.texts.iter().rev().take_while(|text| {
        let more = bytes < LOOK;
        bytes += text.len();
        more
    });
    for text in texts.collect::<Vec<_>>().into_iter().rev() {
        let start = text.start.max(text.end.saturating_sub(LOOK));
        let Some((first, asked, remark)) = sentences(&signs[start..text.end]) else { continue };
        let place = |at: &Range<usize>| start + at.start..start + at.end;
        let asked = asked.iter().map(place);
        match &mut found {
            Some(found) => {
                // With the mark of its item, where another one asks too.
                found.from = line_of(signs, found.from);
                found.asked.extend(asked);
                found.remark = place(&remark);
            }
            None => {
                let asked: Vec<_> = asked.collect();
                let (from, first) = (asked[0].start, start + first);
                // The mark of its item is nothing that is said before it.
                let before = if from == text.start { line_of(signs, from) } else { from };
                found = Some(Found { before, from, first, asked, remark: place(&remark) });
            }
        }
    }
    found
}

/// Where the line of this place begins.
fn line_of(signs: &[Sign], at: usize) -> usize {
    signs[..at].iter().rposition(|(sign, _)| *sign == '\n').map_or(0, |line| line + 1)
}

const ASKS: [char; 4] = ['?', '？', '؟', '‽'];
const ENDS: [char; 9] = ['.', '!', '…', '。', '！', '?', '？', '؟', '‽'];
const CLOSES: [char; 15] =
    [')', ']', '}', '"', '\'', '”', '’', '“', '»', '*', '_', '」', '』', '）', '】'];

/// Where the first question of a paragraph begins, all of them, each up to the next one, and what is
/// said behind the last one.
fn sentences(said: &[Sign]) -> Option<(usize, Vec<Range<usize>>, Range<usize>)> {
    let of =
        |at: usize, signs: &[char]| said.get(at).is_some_and(|(c, own)| *own && signs.contains(c));
    let skip =
        |from: usize, test: &dyn Fn(usize) -> bool| (from..).find(|at| !test(*at)).unwrap_or(from);
    let space = |at: usize| said.get(at).is_some_and(|(c, _)| c.is_whitespace());
    // Where each question begins and ends.
    let mut asked: Vec<(usize, usize)> = Vec::new();
    let mut first = 0;
    // Where this sentence begins, and the one before it, and this line.
    let (mut begins, mut before, mut line) = (0, None, 0);
    let mut at = 0;
    while at < said.len() {
        let small = |next: usize| said.get(next).is_some_and(|(c, _)| c.is_lowercase());
        if said[at].0 == '\n' {
            if !WRAPPED.contains(&(at - line)) && !small(at + 1) && begins <= at {
                (before, begins) = (Some(begins), at + 1);
            }
            line = at + 1;
        }
        if !of(at, &ENDS) {
            at += 1;
            continue;
        }
        let signs = skip(at, &|at| of(at, &ENDS));
        let end = skip(signs, &|at| of(at, &CLOSES));
        let next = skip(end, &space);
        // Chinese and Japanese have no space between two sentences.
        let apart =
            next > end || said.get(end).is_none_or(|(c, _)| wide(*c)) || wide(said[signs - 1].0);
        if apart && (at..signs).any(|at| of(at, &ASKS)) {
            // One in brackets can stand in the middle of a sentence (or not?) that goes on.
            let ends = !(small(next) && end > signs);
            if ends && stands_behind_words(&said[..at]) && !in_quotes(&said[..at]) {
                if asked.is_empty() {
                    first = begins;
                }
                let alone = end - begins >= LEAST;
                asked.push((before.filter(|_| !alone).unwrap_or(begins), end));
                (before, begins) = (None, next);
            }
        } else if apart && !small(next) && !(said[at].0 == '.' && short_form(&said[begins..at])) {
            (before, begins) = (Some(begins), next);
        }
        at = end;
    }
    let end = asked.last()?.1;
    let starts = asked.iter().skip(1).map(|(from, _)| *from).chain([end]);
    let asked = asked.iter().zip(starts).map(|((from, _), to)| *from..to).collect();
    Some((first, asked, end..said.len()))
}

fn wide(sign: char) -> bool {
    ('\u{2e80}'..='\u{ffef}').contains(&sign)
}

/// Whether the words before a "?" are what it asks. It can also be the sign that is talked about, as
/// in "(?)".
fn stands_behind_words(before: &[Sign]) -> bool {
    let mut back = before.iter().rev().map(|(c, _)| *c);
    match back.next() {
        None | Some('(' | '[' | '{' | '‘') => false,
        Some('\'') => back.next().is_some_and(|c| !c.is_whitespace()),
        // In French there is a space before it.
        Some(_) => before.iter().any(|(c, _)| c.is_alphanumeric()),
    }
}

/// Whether quotation marks are still open behind these words: then it is somebody else who asks.
fn in_quotes(before: &[Sign]) -> bool {
    let count = |mark: char| before.iter().filter(|(c, _)| *c == mark).count();
    // In German „ opens and “ closes.
    let (low, high) = (count('„'), count('“'));
    let curly = if low > 0 { low > high } else { high > count('”') };
    curly || count('"') % 2 == 1 || count('«') > count('»') || count('「') > count('」')
}

/// Whether the "." behind these words may belong to them, as in "e.g." and "3.": then a question only
/// begins earlier.
fn short_form(before: &[Sign]) -> bool {
    let word = before.iter().rev().take_while(|(c, own)| *own && !c.is_whitespace());
    let word: Vec<char> = word.map(|(c, _)| *c).collect();
    let word: String = word.iter().rev().collect();
    let word = word.trim_start_matches(['(', '"', '*']);
    let number = word.len() <= 2 && word.bytes().all(|sign| sign.is_ascii_digit());
    let known = ["vs", "No", "Nr", "Dr", "Mr", "Mrs", "Ms", "St", "bzw", "ca", "ggf"];
    // Each letter has its own in "z.B.", but not in a file's name.
    let letters = word.split('.').all(|part| part.chars().count() == 1);
    !word.is_empty() && (number || letters || known.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closing(reply: &str) -> String {
        Reply::read(reply).closing()
    }

    #[test]
    fn a_reply_reads_without_markdown() {
        for (reply, words) in [
            ("", ""),
            ("## **Done.** I made `a.py`.\n\n> More.", "Done. I made a.py.\nMore."),
            ("One:\n\n```sh\nexport KEY=1\n```\n---\n- **Two**\n1. Three", "One:\n- Two\n1. Three"),
            ("```sh\nls  *.py [a](b)\nls\n```", "ls *.py [a](b)"),
            ("**(a)** Red\n**2.** Blue", "(a) Red\n2. Blue"),
            ("![A chart](data:image/png;base64,AAAA) of  tides", "A chart of tides"),
            ("- See [`a.py`](/w/a.py:3), [**b**](b_(1).md \"B\").", "- See a.py, b."),
            ("Task [x] (done), a[0] and [open](never", "Task [x] (done), a[0] and [open](never"),
            ("Use `list[0](x)` or 2 * 3, not `2**3`.", "Use list[0](x) or 2 * 3, not 2**3."),
            ("[[1]](https://a.example/ä) is ü `open", "[1] is ü open"),
        ] {
            assert_eq!(Reply::read(reply).words, words);
        }
    }

    #[test]
    fn a_reply_that_ends_on_a_question_asks_it() {
        for (reply, asks) in [
            ("The build is green.\n\nMay it start at noon?\n", "May it start at noon?"),
            ("Everything is uploaded and signed. May it start at noon?", "May it start at noon?"),
            ("**May it start at *noon* today?**", "May it start at *noon* today?"),
            ("- Or shall I wait (until Monday?)", "Or shall I wait (until Monday?)"),
            ("I can publish it now. Shall I?", "I can publish it now. Shall I?"),
            (
                "Done!\nShould the shop use e.g. Postgres here?",
                "Should the shop use e.g. Postgres here?",
            ),
            ("Is 1.2 Beta the version that you want?", "Is 1.2 Beta the version that you want?"),
            (
                "已经上传。测试版可以在中午十二点开始向所有人发布吗？",
                "测试版可以在中午十二点开始向所有人发布吗？",
            ),
            // More can be said behind it.
            ("Done. Shall I push it? Else I wait.", "Shall I push it?"),
            ("Done. Shall I? Else I wait.", "Done. Shall I?"),
            ("Done.\n\nShall I push it?\n\nElse I wait.", "Shall I push it?"),
            ("**Which one do you want?**\n- A\n- B", "Which one do you want?"),
            // Lines that nobody has wrapped are of their own.
            ("Tests: 5 ok\nBuild: ok\nShall I push it?", "Shall I push it?"),
            (
                "I have read all that you wrote about it. Shall I ask the others and then \nRiley \
                 before I push it?",
                "Shall I ask the others and then Riley before I push it?",
            ),
        ] {
            assert_eq!(Reply::read(reply).asks().as_deref(), Some(asks), "{reply}");
        }
        for reply in [
            "",
            "???",
            "May I?\nI went ahead: all tests pass.",
            "What it does:\n```\nls ?\n```",
            "Why was it red? The clock was wrong.",
            "## What is new?\nThe menu.",
            "Done.\n\n**Why did it fail?**\n\nThe clock was wrong.",
        ] {
            assert_eq!(Reply::read(reply).asks(), None, "{reply}");
        }
    }

    #[test]
    fn the_question_comes_first_with_what_is_below_it() {
        for (reply, first) in [
            (
                "Ünder:\n\nIs it `ü`? I think so. Shall I push it? Else I wait.\n\n- A",
                "Is it ü? I think so. Shall I push it? Else I wait.\n- A\nÜnder:",
            ),
            (
                "Two things:\n1. Shall I push\n   it?\n2. It is red.\n3. Is `main` right?",
                "1. Shall I push\nit?\n2. It is red.\n3. Is main right?\nTwo things:",
            ),
            ("1. One.\n2. Shall I push it?\n3. Three.", "Shall I push it?\n3. Three.\n1. One."),
            ("I ported it to C++\n\nShall I push it?", "Shall I push it?\nI ported it to C++"),
            ("Which one?\n- A?\n- B?", "Which one?\n- A?\n- B?"),
        ] {
            assert_eq!(Reply::read(reply).question_first().as_deref(), Some(first), "{reply}");
        }
        assert!(Reply::read("Done.\n\nWhat is new:\n- A").question_first().is_none());
    }

    #[test]
    fn a_reply_that_ends_on_a_question_is_told_with_it() {
        let report = "I looked at **all** of it. The tests pass.\n\n## What changed?\n\n- `a.py`\n- b.py\n\n";
        for (ending, line) in [
            (
                "The page has its new name, and all of its links work. The pictures are still the old \
                 ones, because nobody has sent any others so far. Shall it go out at noon?",
                "Shall it go out at noon?",
            ),
            (
                "Is it done? I think so. Shall I push it?",
                "Is it done? I think so. Shall I push it?",
            ),
            ("Fine. I can push it now. Shall I?", "I can push it now. Shall I?"),
            // Choices, code and a table can stand below it.
            (
                "Two ways are left. Which one do you want?\n\n1. Red\n2. Blue",
                "Which one do you want?",
            ),
            (
                "Which one do you want?\n- Red, as before\n- Blue\n\n  It is new.",
                "Which one do you want?",
            ),
            ("Which one?\n\n**A)** Red\n\n**B)** Blue?", "Which one?"),
            ("Shall I run this?\n\n```sh\nrm a?\n\n[y/n]?\n```", "Shall I run this?"),
            (
                &format!("Which one?\n\n| | Cost? |\n|---|---|\n{}", "| A | 1 |\n".repeat(50)),
                "Which one?",
            ),
            ("Two things:\n1. Shall I push?\n2. Is `main` right?", "Shall I push? Is main right?"),
            ("Left:\n- Shall I push it?\n- The tests pass.", "Shall I push it?"),
            // A remark can stand behind it.
            (
                "Fine. Shall I go on? Otherwise I stop here.",
                "Shall I go on? Otherwise I stop here.",
            ),
            ("Fine. Shall I go on?\n\nOtherwise I stop here.", "Shall I go on?"),
            ("Which one?\n- Red\n- Blue\n\nI would take red.", "Which one?"),
            // The signs of Markdown, and what a question can end with.
            ("Fine. **Shall I delete `a.py` and [b](/w/b?x)?**", "Shall I delete a.py and b?"),
            ("> ### Shall I go on?", "Shall I go on?"),
            ("Fine. *Shall I go on?*", "*Shall I go on?*"),
            ("It is off (or is it on?)", "It is off (or is it on?)"),
            ("It broke. You did what?! Really‽", "You did what?! Really‽"),
            ("Do you mean \"red\"? \u{1f642}", "Do you mean \"red\"? \u{1f642}"),
            ("Fini. Voulez-vous continuer ?", "Voulez-vous continuer ?"),
            (
                "都好了。做完了。要我继续吗？不然我就停在这里。",
                "做完了。要我继续吗？不然我就停在这里。",
            ),
            // Not every full stop ends a sentence, but one behind a file's name does.
            ("I changed b.py. Shall I push it?", "Shall I push it?"),
            ("I changed `b.py`. Shall I push it?", "Shall I push it?"),
            (
                "Fine. Shall I use e.g. Red vs. Blue on 3. May?",
                "Shall I use e.g. Red vs. Blue on 3. May?",
            ),
            (
                "Shall I open https://a.example/x?b=1 or a.py?",
                "Shall I open https://a.example/x?b=1 or a.py?",
            ),
        ] {
            assert_eq!(closing(&format!("{report}{ending}")), line, "{ending}");
        }
    }

    #[test]
    fn any_other_reply_is_told_with_its_first_words() {
        for ending in [
            "",
            "I pushed it.",
            "What did I do? A lot.\n\nI made a file.\n\nI pushed it.",
            "## What changed?\n\nOne line.",
            "## What changed?\n- One line",
            "Open `a?`, ``b`? ``, [c?](/w/c), /w/d?e and https://a.example/?recursive=1.",
            "The sign (?) and '?' stand for it (or not?) here.",
            "He asked \"why?\" and left. The row \"Remove a? [y/N]\" was cut. It says „Weiter?“",
            "```\nGo on [y/n]?\n```",
            "Shall I go on?\n\nI did, and it was right, so the files are where they were before, the tests \
             pass again on all three systems, and nothing is left to do.",
        ] {
            assert_eq!(
                closing(&format!("Done, all of it.\n\n{ending}")),
                "Done, all of it.",
                "{ending}"
            );
        }
        assert_eq!(closing(""), "");
    }

    #[test]
    fn a_long_question_keeps_its_end() {
        let long = "Shall I take the customers of last year out of the copy on the test server first, or \
                    do you want me to leave all of it as it is until the others have read the report?";
        assert_eq!(
            closing(&format!("Fine. {long} I wait.")),
            "…the copy on the test server first, or do you want me to leave all of it as it is until \
             the others have read the report?"
        );
        // Of several questions the last ones that fit.
        assert_eq!(
            closing(&format!("{long} Is it red? Shall I go on? Else no.")),
            "…Is it red? Shall I go on?"
        );
        // What is cut is what a person reads, so no half of a link is left.
        let line =
            closing(&format!("{} [the name of it](/w/{})", "x".repeat(110), "y".repeat(5000)));
        assert_eq!(line, format!("{} the name …", "x".repeat(110)));
        // Where no word begins soon, and a remark that doesn't fit.
        let line = closing(&format!("{}？", "继续".repeat(100)));
        assert_eq!(line, format!("…续{}？", "继续".repeat(59)));
        let line = closing(&format!("Shall I? {}", "x".repeat(200)));
        assert_eq!(line, format!("Shall I? {}…", "x".repeat(111)));
        // Whatever comes, it ends.
        for sign in ["[", "`", "?", "(", "- ", "?\n", "\"? ", "> ", "- a? b?\n```\n```\n"] {
            assert!(closing(&sign.repeat(20_000)).chars().count() <= MOST + 1, "{sign}");
        }
    }

    #[test]
    fn whatever_comes_ends() {
        for part in
            ["[", "[a](", "[a]](", "`", "?", "(", "- ", "?\n", "\"? ", "> ", "- a? b?\n```\n```\n"]
        {
            Reply::read(&part.repeat(50_000));
        }
    }
}

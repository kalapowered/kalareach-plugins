// SPDX-License-Identifier: Apache-2.0

//! What a turn that has finished is told with. Whoever is asked something reads the question on the
//! locked phone, not how the report before it began.

use super::{FIRST, Sign, first_words, read, short};

/// The question that a reply ends on, else its first words: for the line under a session's name and a
/// push once a turn has finished.
pub fn closing_line(reply: &str) -> String {
    question(reply).unwrap_or_else(|| first_words(reply))
}

/// Of a longer paragraph only the end is looked at, in bytes.
const LOOK: usize = 4000;
/// "Shall I?" says nothing. A question that is shorter than this has the sentence before it with it.
const LEAST: usize = 12;
/// No question has more lists and pieces of code below it.
const PARTS: usize = 20;
/// How far a cut moves on to begin with a whole word.
const WORD: usize = 20;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Words,
    /// The title of what is below it.
    Title,
    List,
    /// Code or a table, which a question can be about.
    Shown,
}

struct Part<'a> {
    kind: Kind,
    lines: Vec<&'a str>,
}

fn question(reply: &str) -> Option<String> {
    if !reply.contains(ASKS) {
        return None;
    }
    let parts = parts(reply);
    // Choices can be questions themselves, but the one above them says more.
    let mut listed = None;
    let mut remark = false;
    for (behind, part) in parts.iter().rev().take(PARTS).enumerate() {
        match part.kind {
            Kind::Shown => continue,
            Kind::Title if behind > 0 => break,
            _ => (),
        }
        let said = signs(part);
        // Behind a remark it has to be the question that the remark is about.
        let asked = asked(&said).filter(|asked| !remark || asked.at_end);
        if part.kind == Kind::List {
            listed = listed.or(asked.map(|asked| asked.line));
            continue;
        }
        if asked.is_some() || listed.is_some() {
            return asked.map(|asked| asked.line).or(listed);
        }
        // "Otherwise I stop here." can be a paragraph of its own.
        if remark || said.len() > FIRST {
            return None;
        }
        remark = true;
    }
    listed
}

fn parts(reply: &str) -> Vec<Part<'_>> {
    let mut parts: Vec<Part> = Vec::new();
    // The signs that end the code that a line is in.
    let mut fence = None;
    let mut blank = true;
    for line in reply.lines() {
        let text = line.trim().trim_start_matches(['>', ' ']);
        let after_blank = std::mem::replace(&mut blank, text.is_empty());
        if let Some(end) = fence {
            if text.starts_with(end) && text.trim_start_matches(['`', '~']).is_empty() {
                fence = None;
            }
            continue;
        }
        let last = parts.last().map(|part| part.kind);
        let marks = text.len() - text.trim_start_matches(['`', '~']).len();
        let (kind, text) = if marks >= 3 && !text[marks..].contains('`') {
            fence = Some(&text[..marks]);
            (Kind::Shown, "")
        } else if text.is_empty() || text.chars().all(|sign| "-*_= ".contains(sign)) {
            blank = true;
            continue;
        } else if text.starts_with('|') {
            (Kind::Shown, "")
        } else if let Some(item) = item(text) {
            (Kind::List, item)
        } else if last == Some(Kind::List) && line.starts_with([' ', '\t']) {
            (Kind::List, text)
        } else if text.starts_with('#') {
            (Kind::Title, text.trim_start_matches(['#', ' ']))
        } else {
            (Kind::Words, text)
        };
        match parts.last_mut() {
            Some(part) if matches!(kind, Kind::List | Kind::Shown) && part.kind == kind => {
                part.lines.push(text);
            }
            Some(part) if kind == Kind::Words && part.kind == kind && !after_blank => {
                part.lines.push(text);
            }
            _ => parts.push(Part { kind, lines: vec![text] }),
        }
    }
    parts
}

/// What an item of a list says, without its mark.
fn item(line: &str) -> Option<&str> {
    if let Some(item) = ["- ", "* ", "+ ", "• "].iter().find_map(|mark| line.strip_prefix(mark)) {
        return Some(item);
    }
    // "1.", "2)", "(a)", and the same in bold.
    let marked = line.trim_start_matches("**").trim_start_matches('(');
    let (mark, item) = marked.split_once(['.', ')'])?;
    let number = mark.len() <= 3 && mark.bytes().all(|sign| sign.is_ascii_digit());
    let letter = mark.len() == 1 && mark.starts_with(|sign: char| sign.is_ascii_alphabetic());
    let item = item.strip_prefix("**").unwrap_or(item);
    ((number || letter) && !mark.is_empty()).then(|| item.strip_prefix(' '))?
}

/// The end of a paragraph as it reads, or of what a list asks.
fn signs(part: &Part) -> Vec<Sign> {
    let mut bytes = 0;
    let lines = part.lines.iter().rev();
    let lines = lines.filter(|line| part.kind != Kind::List || line.contains(ASKS));
    let mut lines: Vec<_> = lines
        .take_while(|line| {
            let more = bytes < LOOK;
            bytes += line.len();
            more
        })
        .collect();
    lines.reverse();
    let mut out = Vec::new();
    for line in lines {
        if !out.is_empty() {
            out.push((' ', true));
        }
        read(
            &line[line.ceil_char_boundary(line.len().saturating_sub(LOOK))..],
            LOOK,
            true,
            &mut out,
        );
    }
    out
}

const ASKS: [char; 4] = ['?', '？', '؟', '‽'];
const ENDS: [char; 9] = ['.', '!', '…', '。', '！', '?', '？', '؟', '‽'];
const CLOSES: [char; 15] =
    [')', ']', '}', '"', '\'', '”', '’', '“', '»', '*', '_', '」', '』', '）', '】'];

struct Asked {
    line: String,
    /// Nothing is said behind it.
    at_end: bool,
}

/// The questions of a paragraph, and what is said behind them.
fn asked(said: &[Sign]) -> Option<Asked> {
    let of =
        |at: usize, signs: &[char]| said.get(at).is_some_and(|(c, own)| *own && signs.contains(c));
    let skip =
        |from: usize, test: &dyn Fn(usize) -> bool| (from..).find(|at| !test(*at)).unwrap_or(from);
    let space = |at: usize| said.get(at).is_some_and(|(c, _)| c.is_whitespace());
    // Where each question begins and ends.
    let mut asked: Vec<(usize, usize)> = Vec::new();
    let (mut begins, mut at) = (0, 0);
    let mut before = None;
    while at < said.len() {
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
        let small = said.get(next).is_some_and(|(c, _)| c.is_lowercase());
        if apart && (at..signs).any(|at| of(at, &ASKS)) {
            // One in brackets can stand in the middle of a sentence (or not?) that goes on.
            let ends = !(small && end > signs);
            if ends && stands_behind_words(&said[..at]) && !in_quotes(&said[..at]) {
                let alone = end - begins >= LEAST;
                asked.push((before.filter(|_| !alone).unwrap_or(begins), end));
                (before, begins) = (None, next);
            }
        } else if apart && !small && !(said[at].0 == '.' && short_form(&said[begins..at])) {
            (before, begins) = (Some(begins), next);
        }
        at = end;
    }
    let &(first, end) =
        asked.first().zip(asked.last()).map(|(first, last)| (first.0, last.1)).as_ref()?;
    let text = |from: usize, to: usize| said[from..to].iter().map(|(c, _)| c).collect::<String>();
    // All of them, else the last ones that fit together.
    let from = asked.iter().map(|(from, _)| *from).find(|from| end - from <= FIRST);
    let line = match from {
        Some(from) if from == first => short(&text(from, said.len()), FIRST),
        Some(from) => format!("…{}", text(from, end)),
        // The end of a question says what is asked.
        None => {
            let from = end - FIRST;
            let word = (from..from + WORD).find(|at| space(*at)).map_or(from, |at| at + 1);
            format!("…{}", text(word, end))
        }
    };
    Some(Asked { line, at_end: end == said.len() })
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
            assert_eq!(closing_line(&format!("{report}{ending}")), line, "{ending}");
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
                closing_line(&format!("Done, all of it.\n\n{ending}")),
                "Done, all of it.",
                "{ending}"
            );
        }
        assert_eq!(closing_line(""), "");
    }

    #[test]
    fn a_long_question_keeps_its_end() {
        let long = "Shall I take the customers of last year out of the copy on the test server first, or \
                    do you want me to leave all of it as it is until the others have read the report?";
        assert_eq!(
            closing_line(&format!("Fine. {long} I wait.")),
            "…the copy on the test server first, or do you want me to leave all of it as it is until \
             the others have read the report?"
        );
        // Of several questions the last ones that fit.
        assert_eq!(
            closing_line(&format!("{long} Is it red? Shall I go on? Else no.")),
            "…Is it red? Shall I go on?"
        );
        // Where no word begins soon, and a remark that doesn't fit.
        let line = closing_line(&format!("{}？", "继续".repeat(100)));
        assert_eq!(line, format!("…续{}？", "继续".repeat(59)));
        let line = closing_line(&format!("Shall I? {}", "x".repeat(200)));
        assert_eq!(line, format!("Shall I? {}…", "x".repeat(111)));
        // Whatever comes, it ends.
        for sign in ["[", "`", "?", "(", "- ", "?\n", "\"? ", "> ", "- a? b?\n```\n```\n"] {
            assert!(closing_line(&sign.repeat(20_000)).chars().count() <= FIRST + 1, "{sign}");
        }
    }
}

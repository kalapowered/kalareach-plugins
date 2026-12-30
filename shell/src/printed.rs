// SPDX-License-Identifier: Apache-2.0

//! What shells print: their aliases, and what they say of a line.

use crate::words::Split;
use kr_plugin_api::call::{Alias, Answer, Words};
use std::borrow::Cow;
use std::collections::HashMap;

/// Whether the shell takes `CC` for the alias `cc`.
#[derive(Clone, Copy, PartialEq)]
pub enum Case {
    Exact,
    Any,
}

impl Case {
    /// The text with its names as they are looked up.
    fn looked_up(self, text: &str) -> Cow<'_, str> {
        match self {
            Case::Exact => Cow::Borrowed(text),
            Case::Any => Cow::Owned(text.to_ascii_lowercase()),
        }
    }
}

/// So much of a history is taken apart, the newest first: a module can't work for long, and this is
/// more than enough to tell what somebody uses.
const COUNTED: usize = 100 * 1024;

/// These names with how often each begins a command among the lines of the history. `split` takes
/// a line apart as the shell does.
pub fn aliases<'a>(
    split: impl Fn(&str) -> Split,
    case: Case,
    defined: impl Iterator<Item = (String, String)>,
    history: impl DoubleEndedIterator<Item = &'a str>,
) -> Answer {
    let defined: HashMap<String, String> = defined.collect();
    let mut used: HashMap<String, u32> =
        defined.keys().map(|name| (case.looked_up(name).into_owned(), 0)).collect();
    let mut left = COUNTED;
    for line in history.rev() {
        let line = case.looked_up(line);
        // Most lines have none of the names in them, and to see that is quick.
        let mut words = line.split(ends).filter(|word| !word.is_empty());
        if line.len() > left || !words.any(|word| used.contains_key(word)) {
            continue;
        }
        left -= line.len();
        for word in split(&line).commands.iter().filter_map(Words::name) {
            if let Some(count) = used.get_mut(word) {
                *count += 1;
            }
        }
    }
    let alias = |(name, means): (&String, &String)| Alias {
        name: name.clone(),
        means: means.clone(),
        used: used.get(&*case.looked_up(name)).copied().unwrap_or(0),
        starts: starts(split(means)),
    };
    Answer::Aliases { aliases: defined.iter().map(alias).collect() }
}

/// Whether a name can't go on with this.
fn ends(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | ';' | '|' | '&' | '(' | ')' | '<' | '>' | '{' | '}' | '`' | '"' | '\'' | '\\'
    )
}

/// Its first command, from the program on.
fn starts(split: Split) -> Vec<String> {
    split.commands.first().map(|first| first.command().to_vec()).unwrap_or_default()
}

/// What sh, zsh and bash say of a line that they didn't run.
pub fn refused(kind: &str, printed: &str) -> Option<String> {
    const REFUSES: [&str; 5] =
        ["syntax error", "parse error", "event not found", "unexpected", "unmatched"];
    said(kind, printed).filter(|why| REFUSES.iter().any(|words| why.contains(words)))
}

/// What the shell of this name said last, as in "bash: syntax error near unexpected token `)'". A
/// login shell signs with a "-" before its name.
pub fn said(kind: &str, printed: &str) -> Option<String> {
    let says = format!("{kind}: ");
    let mut rows = printed.lines().rev();
    let why = rows.find_map(|row| row.trim_start_matches('-').strip_prefix(&says))?.trim();
    (!why.is_empty()).then(|| why.to_owned())
}

/// Names and what they stand for, each ended by a zero byte.
pub fn pairs(printed: &str) -> impl Iterator<Item = (String, String)> {
    let mut parts = printed.split('\0').map(str::to_owned);
    std::iter::from_fn(move || Some((parts.next()?, parts.next()?)))
}

/// The words without their quotes.
pub fn words(text: &str, fish: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(end) if c == end => quote = None,
            // In double quotes, and in the single quotes of fish, `\` keeps the quote and itself.
            Some(end) if c == '\\' && (end == '"' || fish) => {
                let next = chars.next_if(|&next| next == end || next == '\\' || next == '$');
                word.get_or_insert_default().push(next.unwrap_or(c));
            }
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c == '\\' => {
                if let Some(next) = chars.next().filter(|&next| next != '\n') {
                    word.get_or_insert_default().push(next);
                }
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

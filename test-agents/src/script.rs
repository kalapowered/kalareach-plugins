// SPDX-License-Identifier: Apache-2.0

//! What an agent does with a message. A test writes it into the message itself, so that it steers
//! the agent the same way from the desk, from a phone and through a plugin.
//!
//! A line that starts with `do ` is a step. Plain English works too, as far as the rounds with the
//! real agents ask for something: "Run the command: sleep 8. Then reply with exactly one word: PLUM".
//! Any other text is answered with `You said: …`.
//!
//! ```text
//! do say Two words
//! do run seq 1 500
//! do ask touch a.txt
//! do edit note.txt HELLO
//! do change note.txt HELLO > GOODBYE
//! do long 400
//! do tool mcp__some__tool
//! do question Which fruit? Apple | Pear
//! do plan Look at it | Change it
//! do wait 2000
//! do big 50
//! do silent
//! do fail
//! do limit
//! do die
//! do next turn/completed twice
//! ```

use crate::faults::Fault;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Writes this, in several pieces.
    Say(String),
    /// Runs a command that needs no permission.
    Run(String),
    /// Runs a command once the person has allowed it.
    Ask(String),
    /// Writes a file with these lines, once the person has allowed it.
    Edit { path: String, line: String },
    /// Changes the first `old` in a file into `new`, once the person has allowed it.
    Change { path: String, old: String, new: String },
    /// Asks with these choices, and says which one it was, `loud` in capitals.
    Question { text: String, choices: Vec<String>, loud: bool },
    /// Shows what it means to do, and that it is at the first of it.
    Plan(Vec<String>),
    /// Writes so many words, as slowly as a model does.
    Long(usize),
    /// Calls a tool that isn't its own.
    Tool(String),
    /// Works on without a word.
    Wait(Duration),
    /// A command with an output of so many megabytes.
    Big(usize),
    /// Works on without a word until the next message, or until it is stopped.
    Silent,
    /// The turn ends with an error, as when the model can't be reached.
    Fail,
    /// The same because the account's limit is reached, after which Claude Code asks what to do.
    Limit,
    /// The process ends at once.
    Die,
    /// The next message with this name goes wrong.
    Next(String, Fault),
}

/// `first` is what the person said first in this conversation.
pub fn steps(text: &str, first: &str) -> Vec<Step> {
    let steps: Vec<Step> = text.lines().filter_map(|line| step(line.trim())).collect();
    if !steps.is_empty() {
        return steps;
    }
    let steps = english(if text.contains("ask for first") { first } else { text });
    if steps.is_empty() { vec![Step::Say(format!("You said: {}", text.trim()))] } else { steps }
}

/// What a sentence asks for: a question, a plan, files, a command and a word to reply with, in this
/// order.
fn english(text: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    if text.contains("question tool") || text.contains("AskUserQuestion") {
        let quoted = after(text, "'").and_then(|rest| rest.split('\'').next());
        steps.push(Step::Question {
            text: quoted.unwrap_or("Which one?").into(),
            choices: if text.contains("without suggesting") {
                Vec::new()
            } else {
                pair(text).unwrap_or_else(|| list("One | Two"))
            },
            loud: text.contains("in capitals"),
        });
        return steps;
    }
    if text.starts_with("Plan to ") {
        steps.push(Step::Plan(vec![text.split(". ").next().unwrap_or(text).into()]));
    }
    if let Some((path, line)) = file(text) {
        steps.push(Step::Edit { path, line });
    }
    if let Some((old, new)) = after(text, "to change '").and_then(|rest| {
        let mut parts = rest.split('\'');
        Some((parts.next()?, parts.nth(1)?))
    }) && let Some(Step::Edit { path, .. }) = steps.last()
    {
        let (path, old, new) = (path.clone(), old.into(), new.into());
        steps.push(Step::Change { path, old, new });
    }
    if let Some(words) =
        after(text, "Write ").or_else(|| after(text, "write out the numbers from 1 to "))
        && let Some(count) = words.split_whitespace().next().and_then(|word| word.parse().ok())
    {
        steps.push(Step::Long(count));
    }
    if text.starts_with("Write three short paragraphs") {
        steps.push(Step::Long(150));
    }
    if text.starts_with("Write a long story") {
        steps.push(Step::Long(2000));
    }
    if let Some(name) = after(text, "Call the tool ") {
        steps.push(Step::Tool(name.split_whitespace().next().unwrap_or_default().into()));
    }
    let mut rest = text;
    if !text.starts_with("Do not run")
        && let Some(words) = after(text, "Run ").or_else(|| after(text, " run "))
        && let Some((_, words)) = words.split_once(':')
    {
        let words = words.trim_start();
        let ends = [". Then", " . ", ". Reply", "\n"].iter().filter_map(|end| words.find(end));
        let command = &words[..ends.min().unwrap_or(words.len())];
        // The rounds have a rule that this one is asked about.
        let ask = command.starts_with("touch ") || command.starts_with("New-Item ");
        steps.push(if ask { Step::Ask(command.into()) } else { Step::Run(command.into()) });
        rest = &words[command.len()..];
    }
    let mut asks = ["eply with ", "write the word ", "End with the word "].iter();
    if let Some(words) = asks.find_map(|ask| after(rest, ask)) {
        let before = ["exactly ", "one word: ", "the word "];
        let word =
            before.iter().fold(words, |words, word| words.strip_prefix(word).unwrap_or(words));
        let word: String = word.chars().take_while(|one| one.is_alphanumeric()).collect();
        steps.push(Step::Say(word));
    }
    steps
}

fn after<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    text.split_once(words).map(|(_, rest)| rest)
}

/// "Apple or Pear", "Cat and Dog".
fn pair(text: &str) -> Option<Vec<String>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let name = |word: &str| word.starts_with(char::is_uppercase);
    let found = words
        .windows(3)
        .find(|three| matches!(three[1], "or" | "and") && name(three[0]) && name(three[2]))?;
    let plain = |word: &str| word.trim_matches(|one: char| !one.is_alphanumeric()).to_owned();
    Some(vec![plain(found[0]), plain(found[2])])
}

/// The file that is to be made, and what it holds.
fn file(text: &str) -> Option<(String, String)> {
    let rest = after(text, "to create ").or_else(|| after(text, "tool to make "))?;
    let (path, rest) = rest.strip_prefix("a file ").unwrap_or(rest).split_once(' ')?;
    let line = if let Some(rest) = after(rest, "two lines '") {
        let mut quoted = rest.split('\'').step_by(2);
        format!("{}\n{}", quoted.next()?, quoted.next()?)
    } else {
        let mut before = ["single line ", "holds the line ", "holding the word "].iter();
        let rest = before.find_map(|words| after(rest, words))?;
        rest.split(['.', ' ']).next()?.into()
    };
    Some((path.into(), line))
}

/// So many words about the sea, in paragraphs.
pub fn long(words: usize) -> Vec<String> {
    let paragraph = "Tides are the regular rise and fall of the sea. The Moon pulls on the water, \
                     and so does the Sun. Where both pull along one line the water stands higher, \
                     and where they pull across each other it stays lower. Twice a day the beach \
                     grows, and twice a day it goes.";
    vec![paragraph.into(); words.div_ceil(paragraph.split_whitespace().count())]
}

fn step(line: &str) -> Option<Step> {
    let line = line.strip_prefix("do ")?;
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    Some(match word {
        "say" => Step::Say(rest.into()),
        "run" => Step::Run(rest.into()),
        "ask" => Step::Ask(rest.into()),
        "edit" => {
            let (path, line) = rest.split_once(' ').unwrap_or((rest, ""));
            Step::Edit { path: path.into(), line: line.into() }
        }
        "change" => {
            let (path, rest) = rest.split_once(' ')?;
            let (old, new) = rest.split_once(" > ")?;
            Step::Change { path: path.into(), old: old.into(), new: new.into() }
        }
        "long" => Step::Long(rest.parse().ok()?),
        "tool" => Step::Tool(rest.into()),
        "question" => {
            let (text, choices) = rest.split_once("? ").unwrap_or((rest, "Yes | No"));
            Step::Question {
                text: format!("{}?", text.trim_end_matches('?')),
                choices: list(choices),
                loud: false,
            }
        }
        "plan" => Step::Plan(list(rest)),
        "wait" => Step::Wait(Duration::from_millis(rest.parse().ok()?)),
        "big" => Step::Big(rest.parse().ok()?),
        "silent" => Step::Silent,
        "fail" => Step::Fail,
        "limit" => Step::Limit,
        "die" => Step::Die,
        "next" => {
            let (name, fault) = rest.split_once(' ')?;
            Step::Next(name.into(), Fault::read(fault)?)
        }
        _ => return None,
    })
}

fn list(text: &str) -> Vec<String> {
    text.split('|').map(|one| one.trim().to_owned()).collect()
}

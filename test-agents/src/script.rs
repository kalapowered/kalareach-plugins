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
//! do question Which fruit? Apple | Pear
//! do plan Look at it | Change it
//! do wait 2000
//! do big 50
//! do silent
//! do fail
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
    /// Writes a file with this one line, once the person has allowed it.
    Edit { path: String, line: String },
    /// Asks with these choices, and says which one it was.
    Question { text: String, choices: Vec<String> },
    /// Shows what it means to do, and that it is at the first of it.
    Plan(Vec<String>),
    /// Works on without a word.
    Wait(Duration),
    /// A command with an output of so many megabytes.
    Big(usize),
    /// Works on without a word until the next message, or until it is stopped.
    Silent,
    /// The turn ends with an error, as when the model can't be reached.
    Fail,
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

/// A command, a word to reply with, or both.
fn english(text: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut rest = text;
    if let Some((_, after)) = text.split_once("Run ")
        && let Some((_, after)) = after.split_once([':'])
    {
        let after = after.trim_start();
        let end = [". Then", " . ", ". Reply", "\n"].iter().filter_map(|end| after.find(end)).min();
        let command = &after[..end.unwrap_or(after.len())];
        // The rounds have a rule that this one is asked about.
        let ask = command.starts_with("touch ") || command.starts_with("New-Item ");
        steps.push(if ask { Step::Ask(command.into()) } else { Step::Run(command.into()) });
        rest = &after[command.len()..];
    }
    if let Some((_, after)) = rest.split_once("eply with ") {
        let words = ["exactly ", "one word: ", "the word "];
        let word =
            words.iter().fold(after, |after, word| after.strip_prefix(word).unwrap_or(after));
        let word: String = word.chars().take_while(|one| one.is_alphanumeric()).collect();
        steps.push(Step::Say(word));
    }
    steps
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
        "question" => {
            let (text, choices) = rest.split_once("? ").unwrap_or((rest, "Yes | No"));
            Step::Question {
                text: format!("{}?", text.trim_end_matches('?')),
                choices: list(choices),
            }
        }
        "plan" => Step::Plan(list(rest)),
        "wait" => Step::Wait(Duration::from_millis(rest.parse().ok()?)),
        "big" => Step::Big(rest.parse().ok()?),
        "silent" => Step::Silent,
        "fail" => Step::Fail,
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

// SPDX-License-Identifier: Apache-2.0

//! A box with a question that takes the keys and the place of the prompt.

use super::keys::Key;
use super::page::Line;
use super::turn::Nudge;
use std::sync::mpsc::Sender;

pub struct Dialog {
    /// Above the choices.
    pub head: Vec<Line>,
    pub choices: Vec<Choice>,
    /// Below the choices.
    pub foot: Vec<Line>,
    pub at: usize,
    pub look: Look,
    /// Several of them can be ticked.
    pub ticks: Option<Vec<bool>>,
    /// The last choice is an answer in words, and these are the words so far.
    pub typed: Option<String>,
    /// What the process file says that it waits for.
    pub waits_for: &'static str,
    pub about: About,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// ` ❯ 1. Yes`
    Close,
    /// `  ❯ 1. Red`
    Wide,
    /// ` ❯ No, exit`
    Plain,
    /// A line from left to right.
    Slider,
}

pub struct Choice {
    pub label: String,
    pub below: Option<String>,
}

/// Who gets the answer.
pub enum About {
    Turn(Sender<Nudge>),
    Trust,
    Model,
    /// Whether to change to this model, and whether for this session only.
    Switch(String, bool),
    Effort,
    Panel(&'static str),
    Limit,
}

#[derive(Clone, Debug)]
pub enum Outcome {
    /// `only`: with "s", for this session.
    Chosen {
        at: usize,
        only: bool,
        words: String,
    },
    Cancelled,
}

pub fn choices(labels: &[&str]) -> Vec<Choice> {
    labels.iter().map(|label| Choice { label: (*label).to_owned(), below: None }).collect()
}

impl Dialog {
    pub fn key(&mut self, key: &Key) -> Option<Outcome> {
        let last = self.choices.len().saturating_sub(1);
        // Behind the choices that can be ticked there is "Submit".
        let end = if self.ticks.is_some() { last + 1 } else { last };
        let types = self.typed.is_some() && self.at == last;
        match key {
            Key::Esc | Key::Ctrl('c') => return Some(Outcome::Cancelled),
            Key::Up => self.at = self.at.saturating_sub(1),
            Key::Down => self.at = (self.at + 1).min(end),
            Key::Left if self.look == Look::Slider => self.at = self.at.saturating_sub(1),
            Key::Right if self.look == Look::Slider => self.at = (self.at + 1).min(end),
            Key::Back if types => drop(self.typed.as_mut().and_then(String::pop)),
            Key::Text(words) | Key::Paste(words) if types => {
                self.typed.as_mut().expect("words").push_str(words);
            }
            Key::Text(words) if words == " " && self.ticks.is_some() => self.tick(),
            Key::Text(words) if words == "s" => return self.chosen(true),
            Key::Text(words) => {
                let number = words.parse::<usize>().ok()?;
                if self.look == Look::Slider || number == 0 || number > self.choices.len() {
                    return None;
                }
                self.at = number - 1;
                if self.ticks.is_some() {
                    self.tick();
                } else if self.typed.is_none() || self.at != last {
                    return self.chosen(false);
                }
            }
            Key::Enter if self.ticks.is_some() && self.at != end => self.tick(),
            Key::Enter => return self.chosen(false),
            _ => {}
        }
        None
    }

    fn tick(&mut self) {
        if let Some(tick) = self.ticks.as_mut().and_then(|ticks| ticks.get_mut(self.at)) {
            *tick = !*tick;
        }
    }

    fn chosen(&self, only: bool) -> Option<Outcome> {
        if self.choices.is_empty() || only && matches!(self.about, About::Turn(_) | About::Trust) {
            return None;
        }
        let label = |at: usize| self.choices[at].label.clone();
        let words = match (&self.ticks, &self.typed) {
            (Some(ticks), _) => {
                let ticked = ticks.iter().enumerate().filter(|(_, tick)| **tick);
                ticked.map(|(at, _)| label(at)).collect::<Vec<_>>().join(", ")
            }
            (None, Some(typed)) if self.at + 1 == self.choices.len() => typed.clone(),
            _ => label(self.at),
        };
        Some(Outcome::Chosen { at: self.at, only, words })
    }

    pub fn lines(&self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        lines.extend(self.head.iter().cloned());
        if self.look == Look::Slider {
            lines.extend(self.slider());
        } else {
            for (at, choice) in self.choices.iter().enumerate() {
                lines.extend(self.choice(at, choice));
            }
        }
        if self.ticks.is_some() {
            let here = if self.at == self.choices.len() { "❯" } else { " " };
            lines.push(Line::new(&format!("  {here}    "), "Submit"));
        }
        lines.extend(self.foot.iter().cloned());
        lines
    }

    fn choice(&self, at: usize, choice: &Choice) -> Vec<Line> {
        let here = if at == self.at { "❯" } else { " " };
        let mut head = match self.look {
            Look::Close => format!(" {here} {}. ", at + 1),
            Look::Wide => format!("  {here} {}. ", at + 1),
            Look::Plain => format!(" {here} "),
            Look::Slider => unreachable!("has no rows"),
        };
        if let Some(ticks) = &self.ticks {
            head += if ticks[at] { "[✔] " } else { "[ ] " };
        }
        let words =
            self.typed.as_ref().filter(|words| at + 1 == self.choices.len() && !words.is_empty());
        let mut lines = vec![Line::new(&head, words.unwrap_or(&choice.label))];
        if let Some(below) = &choice.below {
            lines.push(Line::new(&" ".repeat(head.chars().count()), below));
        }
        lines
    }

    /// The marks stand above the names: `─▲────` and `low  medium`.
    fn slider(&self) -> Vec<Line> {
        let mut names = String::new();
        let mut place = 0;
        for (at, choice) in self.choices.iter().enumerate() {
            if at == self.at {
                place = names.chars().count() + choice.label.chars().count() / 2;
            }
            names = names + &choice.label + "     ";
        }
        let names = names.trim_end();
        let line: String =
            (0..names.chars().count()).map(|at| if at == place { '▲' } else { '─' }).collect();
        let margin = " ".repeat(19);
        let ends = format!("Faster{}Smarter", " ".repeat(names.len().saturating_sub(13)));
        vec![Line::new(&margin, &ends), Line::new(&margin, &line), Line::new(&margin, names)]
    }
}

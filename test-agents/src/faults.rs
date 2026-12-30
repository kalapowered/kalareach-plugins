// SPDX-License-Identifier: Apache-2.0

//! What a real server never does when a test needs it. Each fault belongs to a message by its
//! name: an answer has the name of its request.
//!
//! `KR_TEST_AGENT_FAULTS` sets them from the start, one after another with a space between:
//! `model/list=silent thread/read=late:12000 turn/completed=twice*1`. A number behind `*` says how
//! many times, otherwise it is every time.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// The message never comes.
    Silent,
    /// It comes, but so much later. The ones after it don't wait.
    Late(Duration),
    /// It comes twice.
    Twice,
    /// An error comes in its place.
    Error,
    /// Half of it comes, and the rest so much later. Nothing can come in between.
    Half(Duration),
    /// Half of it comes, and the process ends.
    Break,
    /// Only the connection ends: in the middle of what OpenCode says by itself, and before a
    /// request reaches it. The others have one connection for all.
    Cut,
    /// It has so many megabytes more than it needs.
    Big(usize),
    /// The process ends in its place.
    Die,
}

impl Fault {
    pub fn read(text: &str) -> Option<Fault> {
        let (word, number) = text.split_once(':').unwrap_or((text, ""));
        let wait = || number.parse().ok().map(Duration::from_millis);
        Some(match word {
            "silent" => Fault::Silent,
            "late" => Fault::Late(wait()?),
            "twice" => Fault::Twice,
            "error" => Fault::Error,
            "half" => Fault::Half(wait()?),
            "break" => Fault::Break,
            "cut" => Fault::Cut,
            "big" => Fault::Big(number.parse().ok()?),
            "die" => Fault::Die,
            _ => return None,
        })
    }
}

struct Entry {
    name: String,
    fault: Fault,
    /// None: every time.
    times: Option<u32>,
}

#[derive(Default)]
pub struct Faults(Mutex<Vec<Entry>>);

impl Faults {
    /// A word that isn't understood ends the process: a test with a typing error would pass
    /// without its fault.
    pub fn from_env() -> Faults {
        let faults = Faults::default();
        for word in std::env::var("KR_TEST_AGENT_FAULTS").unwrap_or_default().split_whitespace() {
            let Some(entry) = entry(word) else {
                eprintln!("KR_TEST_AGENT_FAULTS: \"{word}\" is no fault");
                std::process::exit(2);
            };
            faults.list().push(entry);
        }
        faults
    }

    pub fn next(&self, name: &str, fault: Fault) {
        self.list().push(Entry { name: name.to_owned(), fault, times: Some(1) });
    }

    /// What goes wrong with the message that is sent now.
    pub fn take(&self, name: &str) -> Option<Fault> {
        let mut list = self.list();
        let at = list.iter().position(|entry| entry.name == name)?;
        let fault = list[at].fault;
        if let Some(times) = &mut list[at].times {
            *times -= 1;
            if *times == 0 {
                list.remove(at);
            }
        }
        Some(fault)
    }

    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A fault that this message can't have. A test would pass without it.
pub fn unfit(name: &str, fault: Fault) -> ! {
    eprintln!("KR_TEST_AGENT_FAULTS: \"{name}\" can't have {fault:?}");
    std::process::exit(2);
}

fn entry(word: &str) -> Option<Entry> {
    let (name, rest) = word.split_once('=')?;
    let (fault, times) = match rest.split_once('*') {
        Some((fault, times)) => (fault, Some(times.parse().ok().filter(|times| *times > 0)?)),
        None => (rest, None),
    };
    Some(Entry { name: name.to_owned(), fault: Fault::read(fault)?, times })
}

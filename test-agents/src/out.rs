// SPDX-License-Identifier: Apache-2.0

//! The one way out of a test agent, where its faults are carried out.

use crate::faults::{Fault, Faults, unfit};
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[derive(Clone)]
pub struct Out {
    to: Arc<Mutex<dyn Write + Send>>,
    pub faults: Arc<Faults>,
}

impl Out {
    pub fn new(to: impl Write + Send + 'static, faults: Arc<Faults>) -> Out {
        Out { to: Arc::new(Mutex::new(to)), faults }
    }

    /// Sends a message. `grown` makes it bigger by so many bytes, `error` is what comes in its
    /// place.
    pub fn send(&self, name: &str, text: &str, grown: impl Fn(usize) -> String, error: &str) {
        self.carry_out(name, self.faults.take(name), text, grown, error);
    }

    pub fn carry_out(
        &self,
        name: &str,
        fault: Option<Fault>,
        text: &str,
        grown: impl Fn(usize) -> String,
        error: &str,
    ) {
        match fault {
            None => self.write(&[text], Duration::ZERO),
            Some(Fault::Silent) => {}
            Some(Fault::Twice) => self.write(&[text, text], Duration::ZERO),
            Some(Fault::Error) => self.write(&[error], Duration::ZERO),
            Some(Fault::Big(megabytes)) => {
                self.write(&[&grown(megabytes << 20)], Duration::ZERO);
            }
            Some(Fault::Half(wait)) => {
                let (one, two) = halves(text);
                self.write(&[one, two], wait);
            }
            Some(Fault::Break) => {
                self.write(&[halves(text).0], Duration::ZERO);
                std::process::exit(1);
            }
            Some(Fault::Die) => std::process::exit(1),
            Some(fault @ Fault::Cut) => unfit(name, fault),
            Some(Fault::Late(wait)) => {
                let (out, text) = (self.clone(), text.to_owned());
                std::thread::spawn(move || {
                    std::thread::sleep(wait);
                    out.write(&[&text], Duration::ZERO);
                });
            }
        }
    }

    /// Writes the pieces with a wait between them. Nothing else can come in between.
    fn write(&self, pieces: &[&str], wait: Duration) {
        let mut to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        for (at, piece) in pieces.iter().enumerate() {
            if at > 0 {
                std::thread::sleep(wait);
            }
            // Whoever listened has gone. The end of the input ends this process.
            let _ = to.write_all(piece.as_bytes()).and_then(|()| to.flush());
        }
    }
}

pub fn halves(text: &str) -> (&str, &str) {
    let mut middle = text.len() / 2;
    while !text.is_char_boundary(middle) {
        middle += 1;
    }
    text.split_at(middle)
}

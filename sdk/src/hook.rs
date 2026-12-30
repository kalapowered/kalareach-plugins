// SPDX-License-Identifier: Apache-2.0

//! Hooks: the program starts `kr hook` by itself when something happens in it, and that one waits
//! for a word where it asks for one.

use crate::api::{self, On, Want};
use crate::ask::Reply;
use crate::host;
use crate::instance::{HERE, Over};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

#[derive(Debug)]
pub struct Hook {
    /// Which one, from which process, with which variables.
    pub about: api::Hook,
    /// What the program gave it, as it came.
    pub event: Vec<u8>,
    /// Drop it to print nothing, which means "carry on as if I weren't here".
    pub reply: HookReply,
}

impl Hook {
    /// What the program gave it, if that is JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.event).unwrap_or_default()
    }

    /// It isn't about the process that this instance follows: another one gets it.
    pub fn pass_on(self) {
        self.reply.pass_on();
    }
}

/// The way back to a hook that waits.
#[derive(Debug)]
pub struct HookReply {
    hook: String,
    /// Something is still to be said.
    open: bool,
    over: watch::Receiver<Over>,
}

impl HookReply {
    pub(crate) fn new(about: &api::Hook) -> HookReply {
        let (over, heard) = watch::channel(Over::NotYet);
        if about.waits {
            HERE.with(|here| here.hooks.borrow_mut().insert(about.id.clone(), over));
        }
        HookReply { hook: about.id.clone(), open: about.waits, over: heard }
    }

    /// Gives the hook what to print, as JSON, because of a person's answer to the question of this
    /// hook ([`crate::api::talk::Ask::hook`]). Whether it has printed that, so that the program has
    /// it: false also when the answer had ended by then, None where nobody can say.
    pub async fn send(mut self, answer: &Reply, value: impl Serialize) -> Option<bool> {
        // Dropped as it is, it lets the hook go on without a word.
        let Ok(words) = serde_json::to_vec(&value) else { return Some(false) };
        if !self.open {
            return Some(false);
        }
        self.open = false;
        let (hook, on) = (self.hook.clone(), answer.on());
        // A task of its own, so that it goes on when nobody waits for us any more.
        crate::spawn(async move {
            let printed = host::done(Want::Print { hook: hook.clone(), on }, &words).await;
            // `kr` didn't take it, and the program still waits: it asks at the computer then.
            if printed.is_err() {
                host::tell(Want::Print { hook, on: On::Nobody }, &[]);
            }
        });
        match *self.over.wait_for(|over| *over != Over::NotYet).await.ok()? {
            Over::Now(printed) => printed,
            Over::NotYet => None,
        }
    }

    /// Another instance answers it, and gets all other hooks of that process with it: as
    /// [`Hook::pass_on`], for one that you have asked about already. Take the question back first.
    pub fn pass_on(mut self) {
        self.open = false;
        host::tell(Want::PassOn { hook: self.hook.clone() }, &[]);
    }

    /// Ends when the hook is gone, for example because the person answered at the computer. One that
    /// doesn't wait is gone already.
    pub async fn gone(&mut self) {
        let _ = self.over.wait_for(|over| *over != Over::NotYet).await;
        self.open = false;
    }
}

impl Drop for HookReply {
    fn drop(&mut self) {
        if self.open && *self.over.borrow() == Over::NotYet {
            host::tell(Want::Print { hook: self.hook.clone(), on: On::Nobody }, &[]);
        }
    }
}

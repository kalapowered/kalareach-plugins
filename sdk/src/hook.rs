// SPDX-License-Identifier: Apache-2.0

//! Hooks: the program starts `kr hook` by itself when something happens in it, and that one waits
//! for a word where it asks for one.

use crate::api::{self, Want};
use crate::host;
use crate::instance::HERE;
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
    pub fn pass_on(mut self) {
        self.reply.open = false;
        host::tell(Want::PassOn { hook: self.about.id.clone() }, &[]);
    }
}

/// The way back to a hook that waits.
#[derive(Debug)]
pub struct HookReply {
    hook: String,
    /// Something is still to be said.
    open: bool,
    /// Whether it printed the answer, once it is gone.
    over: watch::Receiver<Option<bool>>,
}

impl HookReply {
    pub(crate) fn new(about: &api::Hook) -> HookReply {
        let (over, heard) = watch::channel(None);
        if about.waits {
            HERE.with(|here| here.hooks.borrow_mut().insert(about.id.clone(), over));
        }
        HookReply { hook: about.id.clone(), open: about.waits, over: heard }
    }

    /// Gives the hook what to print, as JSON. True once it has printed it, so the program has it.
    pub async fn send(self, value: impl Serialize) -> bool {
        match serde_json::to_vec(&value) {
            Ok(words) => self.print(&words).await,
            Err(_) => false,
        }
    }

    /// The same for something that isn't JSON.
    pub async fn print(mut self, words: &[u8]) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        host::tell(Want::Print { hook: self.hook.clone() }, words);
        matches!(self.over.wait_for(Option::is_some).await.map(|over| *over), Ok(Some(true)))
    }

    /// Ends when the hook is gone, for example because the person answered at the computer. One that
    /// doesn't wait is gone already.
    pub async fn gone(&mut self) {
        let _ = self.over.wait_for(Option::is_some).await;
        self.open = false;
    }
}

impl Drop for HookReply {
    fn drop(&mut self) {
        if self.open && self.over.borrow().is_none() {
            host::tell(Want::Print { hook: self.hook.clone() }, &[]);
        }
    }
}

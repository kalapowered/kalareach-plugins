// SPDX-License-Identifier: Apache-2.0

//! Questions to the person, on all their phones.

use crate::api::talk::{Answer, Ask, AskWhat, Files};
use crate::api::{On, Over, Taken, Want};
use crate::host;
use crate::instance::{HERE, OpenAsk, closed};
use std::cell::Cell;
use std::rc::Rc;
use tokio::sync::oneshot;

/// An open question, held by whoever asked. Dropping it takes the question back from every phone.
#[derive(Debug)]
pub struct AskTicket {
    ask: Ask,
    /// The request that asked it last.
    of: u64,
    answer: Option<oneshot::Receiver<Answer>>,
    /// Nothing more is to be said about it.
    over: bool,
    /// What became of a phone's answer is said.
    told: Rc<Cell<bool>>,
}

/// Puts it on the phones, in the place of what it asked before.
fn asks(ask: &Ask) -> (u64, oneshot::Receiver<Answer>) {
    let (answers, answer) = oneshot::channel();
    let of = host::tell(Want::Ask(ask.clone()), &[]);
    HERE.with(|here| here.asks.borrow_mut().insert(ask.id.clone(), OpenAsk { answers, of }));
    (of, answer)
}

impl AskTicket {
    pub(crate) fn new(ask: Ask) -> AskTicket {
        let (of, answer) = asks(&ask);
        AskTicket { ask, of, answer: Some(answer), over: false, told: Rc::default() }
    }

    pub fn id(&self) -> &str {
        &self.ask.id
    }

    /// Waits for the first answer. None if there was one already.
    pub async fn reply(&mut self) -> Option<Reply> {
        let answer = self.answer.as_mut()?.await.ok();
        self.answer = None;
        // From here on its end is told with the answer.
        self.over = answer.is_some();
        let (ask, told) = (self.ask.id.clone(), Rc::clone(&self.told));
        answer.map(|answer| Reply { answer, ask, of: self.of, told })
    }

    /// Asks something else in its place. An answer to what was there before doesn't count, also when
    /// it has come already and you haven't looked.
    pub fn show(&mut self, what: AskWhat, files: Option<Files>) {
        if self.over || (&self.ask.what, &self.ask.files) == (&what, &files) {
            return;
        }
        (self.ask.what, self.ask.files) = (what, files);
        let (of, answer) = asks(&self.ask);
        (self.of, self.answer) = (of, Some(answer));
    }

    /// The person answered in the program itself. When a phone's answer has come too, that one was
    /// too late: every phone hears who was faster, and you need say nothing of the answer.
    pub fn answered_here(mut self, reply: impl Into<String>) {
        let unread = self.answer.take().is_some_and(|mut answer| answer.try_recv().is_ok());
        let came = std::mem::replace(&mut self.over, true) || unread;
        self.take_back(Over::Here { reply: reply.into() }, came);
    }

    fn end(&mut self, how: Over) {
        if std::mem::replace(&mut self.over, true) {
            return;
        }
        // An answer that came and that nobody looked at surely didn't get to the program.
        if self.answer.take().is_some_and(|mut answer| answer.try_recv().is_ok()) {
            let text = "That question isn't open any more.".to_owned();
            let how = Taken::Refused { text, over: true };
            host::tell(Want::Answered { ask: self.ask.id.clone(), how }, &[]);
            return;
        }
        self.take_back(how, false);
    }

    /// `came`: an answer has come, and with it this isn't among the open ones any more.
    fn take_back(&self, how: Over, came: bool) {
        let _ = HERE.try_with(|here| {
            let mut asks = here.asks.borrow_mut();
            let ours = match asks.get_mut(&self.ask.id) {
                // One of the same number may have taken its place.
                Some(open) => open.answers.is_closed(),
                None => came,
            };
            if ours {
                asks.remove(&self.ask.id);
                drop(asks);
                drop(gone);
                let (ask, of) = (self.ask.id.clone(), self.of);
                host::tell(Want::Unask { ask, of, how }, &[]);
            }
        });
    }
}

impl Drop for AskTicket {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        match self.answer.take().is_some_and(|mut answer| answer.try_recv().is_ok()) {
            true => {
                let (ask, of) = (self.ask.id.clone(), self.of);
                host::tell(Want::Answered { ask, of, how: closed() }, &[]);
            }
            false => self.take_back(Over::Gone),
        }
    }
}

/// An answer. Say what became of it: a phone shows "Allowed" only after [`Reply::taken`].
#[derive(Debug)]
pub struct Reply {
    pub answer: Answer,
    ask: String,
    /// The request that asked it.
    of: u64,
    told: Rc<Cell<bool>>,
}

impl Reply {
    /// For what is typed or sent because of this answer, before you say what became of it.
    pub fn on(&self) -> On {
        On::Answer { ask: self.ask.clone(), of: self.of }
    }

    /// What came of it at a hook, see [`crate::HookReply::send`].
    pub fn printed(self, printed: Option<bool>, or_else: impl Into<String>) {
        match printed {
            Some(true) => self.taken(),
            Some(false) => self.refused(or_else),
            None => self.unsure(),
        }
    }

    /// The program really has it.
    pub fn taken(self) {
        self.tell(Taken::Taken);
    }

    /// Nobody knows whether it has it.
    pub fn unsure(self) {
        self.tell(Taken::Unsure);
    }

    /// Why the answer doesn't count. The question is over.
    pub fn refused(self, why: impl Into<String>) {
        self.tell(Taken::Refused { text: why.into(), over: true });
    }

    fn tell(&self, how: Taken) {
        if !self.told.replace(true) {
            host::tell(Want::Answered { ask: self.ask.clone(), of: self.of, how }, &[]);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.tell(Taken::Unsure);
    }
}

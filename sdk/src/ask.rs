// SPDX-License-Identifier: Apache-2.0

//! Questions to the person, on all their phones.

use crate::api::talk::{Answer, Ask, AskWhat};
use crate::api::{Over, Taken, Want};
use crate::host;
use crate::instance::HERE;
use tokio::sync::oneshot;

/// An open question, held by whoever asked. Dropping it takes the question back from every phone.
#[derive(Debug)]
pub struct AskTicket {
    ask: Ask,
    answer: Option<oneshot::Receiver<Answer>>,
    /// Nothing more is to be said about it.
    over: bool,
}

impl AskTicket {
    pub(crate) fn new(ask: Ask) -> AskTicket {
        let (answers, answer) = oneshot::channel();
        HERE.with(|here| here.asks.borrow_mut().insert(ask.id.clone(), answers));
        host::tell(Want::Ask(ask.clone()), &[]);
        AskTicket { ask, answer: Some(answer), over: false }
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
        answer.map(|answer| Reply { answer, ask: self.ask.id.clone(), told: false })
    }

    /// Shows something else under the same number.
    pub fn show(&mut self, what: AskWhat) {
        if !self.over {
            self.ask.what = what;
            host::tell(Want::Ask(self.ask.clone()), &[]);
        }
    }

    /// The person answered in the program itself.
    pub fn answered_here(mut self, reply: impl Into<String>) {
        self.end(Over::Here { reply: reply.into() });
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
        // One of the same number may have taken its place.
        let ours = |answers: &mut oneshot::Sender<Answer>| answers.is_closed();
        let _ = HERE.try_with(|here| {
            let mut asks = here.asks.borrow_mut();
            if asks.get_mut(&self.ask.id).is_some_and(ours) {
                asks.remove(&self.ask.id);
                drop(asks);
                host::tell(Want::Unask { ask: self.ask.id.clone(), how }, &[]);
            }
        });
    }
}

impl Drop for AskTicket {
    fn drop(&mut self) {
        self.end(Over::Gone);
    }
}

/// An answer. Say what became of it: a phone shows "Allowed" only after [`Reply::taken`].
#[derive(Debug)]
pub struct Reply {
    pub answer: Answer,
    ask: String,
    told: bool,
}

impl Reply {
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

    fn tell(mut self, how: Taken) {
        self.told = true;
        host::tell(Want::Answered { ask: self.ask.clone(), how }, &[]);
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if !self.told {
            host::tell(Want::Answered { ask: self.ask.clone(), how: Taken::Unsure }, &[]);
        }
    }
}

// SPDX-License-Identifier: Apache-2.0

//! One task for each thing that waits for a person. It holds the ask on the phones until somebody
//! answers, here or at the desk, or Codex stops waiting.

use crate::asks::{self, Kind};
use crate::link::Down;
use crate::palette;
use crate::sandbox::{self, Missing};
use crate::shared::{Refused, Shared};
use kr_plugin::api::On;
use kr_plugin::api::talk::{Answer, Ask, AskWhat, Choice, Files, Question, What};
use kr_plugin::sync::mpsc;
use kr_plugin::text::short;
use kr_plugin::time::{Duration, timeout};
use serde_json::{Value, json};
use std::rc::Rc;

/// What the screen says to Codex when the person wants a plan carried out.
pub const IMPLEMENT: &str = "Implement the plan.";
/// How long `kr codex` and the server have to take an answer, and then what was said with it.
/// `kr` waits a little longer than for both.
const TAKE: Duration = Duration::from_secs(5);
/// The most of an ask that stays in the conversation.
const KEPT: usize = 2000;

/// What became of a phone's answer.
enum Outcome {
    /// Codex has it. This is what was said.
    Taken(String),
    /// The server has this reply.
    Given(Value),
    /// The desk was sooner, and this is what it said.
    Desk(Value),
    /// `kr codex` hasn't taken it yet, so it may still arrive. With it, what the person wants
    /// Codex told as well.
    Late(Option<String>),
    /// It can't be given, and why.
    Lost(String),
    /// Nobody can say whether Codex has it.
    Unsure,
}

impl Outcome {
    fn lost() -> Self {
        Outcome::Lost("That doesn't answer it. Look in Terminal.".to_owned())
    }
}

/// What a request to Codex that failed leaves us knowing.
impl From<Refused> for Outcome {
    fn from(refused: Refused) -> Self {
        if refused.unsure() { Outcome::Unsure } else { Outcome::Lost(refused.words()) }
    }
}

/// What the request has had.
pub struct Answered {
    /// From the screen at the desk.
    pub here: bool,
    pub result: Value,
}

type Elsewhere = mpsc::UnboundedReceiver<Answered>;

/// What an answer is for.
pub enum For {
    /// A request of the server's, with its id, the conversation that it is from, and the folder that
    /// a yes does its work in.
    Request { id: Value, kind: Kind, thread: Option<String>, folder: String },
    /// A question that Codex asked in passing and went on working: its message, and which of that
    /// message's questions.
    Passing { item: String, number: usize, title: String },
    /// Whether to carry out the plan that Codex made.
    Plan,
    /// Whether to set up Codex's sandbox on Windows.
    Sandbox { missing: Missing },
}

/// The item of an ask about one run: the run's row has that item's id, and the phone shows the two
/// as one line.
pub fn row(method: &str, params: &Value) -> Option<String> {
    let run = params["itemId"].as_str()?;
    match method {
        "item/commandExecution/requestApproval" => Some(format!("{run}/ask")),
        // A change of files has a row for each file.
        "item/fileChange/requestApproval" => Some(format!("{run}/0/ask")),
        _ => None,
    }
}

pub struct Waiting {
    pub shared: Rc<Shared>,
    pub ask: String,
    /// The conversation's item for it: the ask's id, or the row of the run that it is about.
    pub item: String,
    pub title: String,
    pub detail: String,
    pub wanted: For,
}

impl Waiting {
    /// What goes into the conversation where the ask happened.
    fn show(&self, reply: Option<String>) {
        let (ask, title) = (self.ask.clone(), self.title.clone());
        let what = What::Asked { ask, title, detail: short(&self.detail, KEPT), reply };
        self.shared.cx.put(self.item.clone(), what);
    }

    fn files(&self) -> Option<Files> {
        match &self.wanted {
            For::Request {
                kind: Kind::Files(files) | Kind::Command { files, .. } | Kind::Access { files, .. },
                ..
            } => Some(files.clone()),
            _ => None,
        }
    }

    /// Ends when somebody has answered, or when `answered` closes because nobody has to any more.
    pub async fn run(self, what: AskWhat, mut answered: Elsewhere) {
        self.show(None);
        let (id, files) = (self.ask.clone(), self.files());
        let folder = match &self.wanted {
            For::Request { folder, .. } => Some(folder.clone()).filter(|folder| !folder.is_empty()),
            _ => None,
        };
        let ask = Ask { id, name: None, folder, what, files, hook: None };
        let mut ticket = self.shared.cx.ask(ask);
        let first = kr_plugin::select! {
            biased;
            answered = answered.recv() => Err(answered),
            reply = ticket.reply() => Ok(reply),
        };
        let reply = match first {
            Ok(Some(reply)) => reply,
            Ok(None) => return,
            Err(Some(answered)) if answered.here => {
                self.show_reply(&answered.result);
                return ticket.answered_here(self.words(&answered.result));
            }
            Err(_) => return self.show(Some("No answer needed".into())),
        };
        match self.answer(reply.on(), &reply.answer, &mut answered).await {
            Outcome::Taken(words) => {
                reply.taken();
                self.show(Some(words));
            }
            Outcome::Given(result) => {
                reply.taken();
                self.show_reply(&result);
            }
            Outcome::Desk(result) => {
                let words = self.words(&result);
                reply.refused(format!("It was answered at the computer: {words}"));
                self.show_reply(&result);
            }
            Outcome::Late(say) => {
                // The phones hear now that nobody knows yet. The conversation says what happens to
                // it.
                reply.unsure();
                let got = answered.recv().await;
                if let (Some(say), true) = (&say, got.as_ref().is_some_and(|got| !got.here)) {
                    // Nobody waits for these words any more, and Codex may do something else by now.
                    self.unsaid(say, Some(Refused::Stopped));
                }
                match got {
                    Some(got) => self.show_reply(&got.result),
                    None => self.show(Some("No answer needed".into())),
                }
            }
            Outcome::Lost(why) => {
                reply.refused(why);
                self.show(Some("Not answered".into()));
            }
            Outcome::Unsure => {
                reply.unsure();
                self.show(Some("Sent, but Codex didn't say that it took it".into()));
            }
        }
    }

    /// Each question of the request with what a reply says to it. Nothing if it isn't questions.
    fn said(&self, result: &Value) -> Vec<(String, String)> {
        match &self.wanted {
            For::Request { kind: Kind::Questions(asked), .. } => asks::answered(result, asked),
            _ => Vec::new(),
        }
    }

    /// A reply to the request, in words.
    fn words(&self, result: &Value) -> String {
        match self.said(result) {
            said if said.is_empty() => asks::words(result),
            said => said.into_iter().map(|(_, words)| words).collect::<Vec<_>>().join("; "),
        }
    }

    /// Shows what a reply says in the conversation.
    fn show_reply(&self, result: &Value) {
        match self.said(result) {
            said if said.is_empty() => self.show(Some(asks::words(result))),
            said => self.shared.cx.put_answers(&self.item, &self.ask, said),
        }
    }

    /// Gives Codex a phone's answer.
    async fn answer(&self, on: On, answer: &Answer, answered: &mut Elsewhere) -> Outcome {
        match &self.wanted {
            For::Request { id, kind, .. } => {
                let Some((result, say)) = asks::reply(kind, answer) else {
                    return Outcome::lost();
                };
                let reply = Down::Answer { id: id.clone(), result: result.clone() };
                if let Err(refused) = self.shared.tell(on.clone(), reply).await {
                    return refused.into();
                }
                // The desk may have been a moment sooner.
                match timeout(TAKE, answered.recv()).await {
                    Ok(Some(got)) if got.here => Outcome::Desk(got.result),
                    Ok(Some(_)) => {
                        if let Some(say) = say {
                            self.tell(on, &say).await;
                        }
                        Outcome::Given(result)
                    }
                    // The request is over, and nobody said how.
                    Ok(None) => Outcome::Unsure,
                    Err(_) => Outcome::Late(say),
                }
            }
            For::Passing { item, number, title } => {
                let Answer::Replies { replies } = answer else { return Outcome::lost() };
                let words = replies.iter().flat_map(|r| r.choices.iter().chain(&r.text));
                let words = words.cloned().collect::<Vec<_>>().join(", ");
                let text = asks::passing_reply(item, *number, title, &words);
                let Some(thread) = self.shared.shown() else { return Refused::Gone.into() };
                match self.steer(on, &thread, &text).await {
                    Ok(()) => Outcome::Taken(words),
                    Err(refused) => refused.into(),
                }
            }
            For::Plan => match answer {
                Answer::Allow { .. } => match self.implement(on, answered).await {
                    Ok(()) => Outcome::Taken("Allowed".into()),
                    Err(outcome) => outcome,
                },
                Answer::Deny { say } => {
                    // With words or without: somebody could still say yes at the screen.
                    let closed = self.close_the_screens_question(on.clone(), answered).await;
                    if let Err(outcome) = closed {
                        return outcome;
                    }
                    // The no is given, whatever becomes of the words.
                    if let Some(say) = say.as_deref().filter(|say| !say.trim().is_empty()) {
                        self.tell(on, say).await;
                    }
                    Outcome::Taken("Denied".into())
                }
                Answer::Replies { .. } => Outcome::lost(),
            },
            For::Sandbox { missing } => {
                let picked = |id: &str| {
                    matches!(answer, Answer::Replies { replies }
                        if replies.len() == 1 && replies[0].choices == [id])
                };
                if !picked(sandbox::SET_UP) {
                    // Only that answer is kept: anything else asks again another time.
                    if picked(sandbox::NOT_NOW) {
                        sandbox::decline(&self.shared);
                    }
                    return Outcome::Taken("Not now".into());
                }
                match sandbox::set_up(&self.shared, on, *missing).await {
                    Ok(()) => Outcome::Taken("Set up".into()),
                    Err(refused) => refused.into(),
                }
            }
        }
    }

    async fn implement(&self, on: On, answered: &mut Elsewhere) -> Result<(), Outcome> {
        let thread = self.shared.shown().ok_or(Refused::Gone)?;
        self.close_the_screens_question(on.clone(), answered).await?;
        self.leave_plan_mode(on.clone()).await?;
        // Somebody at the desk may have been sooner once more.
        still_asked(answered)?;
        self.steer(on, &thread, IMPLEMENT).await?;
        Ok(())
    }

    /// The screen still shows its own question about the plan, and an answer there would start the
    /// work a second time. Starting the screen again is the way to take the question back. Once
    /// the new one has the conversation, whatever was answered at the old one has arrived.
    async fn close_the_screens_question(
        &self,
        on: On,
        answered: &mut Elsewhere,
    ) -> Result<(), Outcome> {
        let (thread, opened) = (self.shared.shown(), self.shared.state().opened);
        self.shared.tell(on, Down::Restart { resume: Some(thread.ok_or(Refused::Gone)?) }).await?;
        if !self.shared.reopened(opened).await {
            let why = "Codex didn't open the conversation again. Look in Terminal.";
            return Err(Outcome::Lost(why.to_owned()));
        }
        still_asked(answered)
    }

    async fn leave_plan_mode(&self, on: On) -> Result<(), Refused> {
        let change = {
            let state = self.shared.state();
            let thread = state.thread.as_ref().ok_or(Refused::Gone)?;
            let change = palette::change("plan", "default", &thread.settings);
            let mut change =
                change.ok_or_else(|| Refused::No("The model isn't known.".to_owned()))?;
            change["threadId"] = thread.id.clone().into();
            change
        };
        self.shared.call(on, "thread/settings/update", change).await.map(drop)
    }

    /// What a person wanted Codex told along with their no. It goes to the conversation that
    /// asked, and the conversation shows it if it can't.
    async fn tell(&self, on: On, text: &str) {
        let asked = match &self.wanted {
            For::Request { thread, .. } => thread.clone(),
            _ => None,
        };
        let shown = self.shared.shown();
        let told = async {
            match asked.or_else(|| shown.clone()) {
                Some(thread) if Some(&thread) == shown.as_ref() => {
                    self.steer(on, &thread, text).await
                }
                Some(other) => {
                    let input = json!([{ "type": "text", "text": text }]);
                    let params = json!({ "threadId": other, "input": input });
                    self.shared.call(on, "turn/start", params).await.map(drop)
                }
                None => Err(Refused::Gone),
            }
        };
        let told = timeout(TAKE, told).await.unwrap_or(Err(Refused::Unheard));
        self.unsaid(text, told.err());
    }

    fn unsaid(&self, text: &str, why: Option<Refused>) {
        let Some(why) = why else { return };
        let what = match why.unsure() {
            true => "Codex didn't say that it got what you wrote",
            false => "Codex didn't get what you wrote",
        };
        let text = format!("{what}: {text}");
        self.shared.cx.put(format!("{}-unsaid", self.ask), What::Note { text, bad: true });
    }

    /// Says something in this conversation, if it is still on the screen: into the turn that runs, or
    /// as a new one.
    async fn steer(&self, on: On, thread: &str, text: &str) -> Result<(), Refused> {
        let turn = {
            let state = self.shared.state();
            let shown = state.thread.as_ref().filter(|shown| shown.id == thread);
            shown.ok_or(Refused::Gone)?.turn.clone()
        };
        let input = json!([{ "type": "text", "text": text }]);
        if let Some(turn) = turn {
            let params = json!({ "threadId": thread, "expectedTurnId": turn, "input": input });
            match self.shared.call(on.clone(), "turn/steer", params).await {
                // The turn ended on the way, so the words start the next one.
                Err(Refused::No(why))
                    if why.contains("no active turn") || why.contains("expected active turn") => {}
                went => return went.map(drop),
            }
        }
        let params = json!({ "threadId": thread, "input": input });
        self.shared.call(on, "turn/start", params).await.map(drop)
    }
}

/// Whether nobody else has answered yet, and the conversation is still on the screen.
fn still_asked(answered: &mut Elsewhere) -> Result<(), Outcome> {
    match answered.try_recv() {
        Ok(got) if got.here => Err(Outcome::Desk(got.result)),
        Err(mpsc::error::TryRecvError::Disconnected) => Err(Refused::Gone.into()),
        _ => Ok(()),
    }
}

/// The questions that Codex asked in passing, each as an ask of its own, because the desk may
/// answer one and leave the others. With each, its number and title.
pub fn passing(item: &Value) -> Vec<(usize, String, AskWhat)> {
    let asked = item["questions"].as_array().into_iter().flatten().enumerate();
    asked
        .filter_map(|(number, question)| {
            let title = question["title"].as_str()?.to_owned();
            let choices = question["options"].as_array().into_iter().flatten();
            let choices = choices.filter_map(Value::as_str);
            let question = Question {
                id: number.to_string(),
                text: title.clone(),
                choices: choices
                    .map(|label| Choice {
                        id: label.into(),
                        name: label.into(),
                        detail: String::new(),
                    })
                    .collect(),
                many: false,
                free: true,
                secret: false,
            };
            Some((number, title, AskWhat::Question { questions: vec![question] }))
        })
        .collect()
}

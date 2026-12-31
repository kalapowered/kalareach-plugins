// SPDX-License-Identifier: Apache-2.0

//! One task for each permission or question that waits. It holds the ask on the phones until
//! somebody answers, here or at the computer, or OpenCode stops waiting. OpenCode takes the first
//! answer only, and says so to whoever comes second.

use crate::api::Api;
use crate::asks::{self, Wanted};
use crate::queue::{self, Kept};
use crate::shared::Shared;
use kr_plugin::api::On;
use kr_plugin::api::talk::{Answer, Ask, AskWhat, What};
use kr_plugin::sync::oneshot;
use kr_plugin::time::{Duration, sleep, timeout};
use serde_json::{Value, json};
use std::rc::Rc;

/// What there is to ask.
pub enum Shown {
    Form((AskWhat, Wanted)),
    /// A permission, as OpenCode tells of it.
    Permission(Value),
}

/// OpenCode's own "approve everything" answers within a moment. Nobody needs to hear of that.
const MOMENT: Duration = Duration::from_millis(300);
/// OpenCode has this long to take a phone's answer. `kr` waits a little longer.
const REPLY: Duration = Duration::from_secs(13);

pub struct Waiting {
    pub api: Api,
    pub shared: Rc<Shared>,
    /// The conversation that asked, and OpenCode's id of the request.
    pub session: String,
    pub request: String,
    /// The ask's own id.
    pub ask: String,
    /// The line of the conversation that says what was asked and answered.
    pub item: String,
    pub wanted: Wanted,
}

impl Waiting {
    /// Ends when somebody has answered. `elsewhere` has what somebody answered at the
    /// computer, and closes when nobody has to answer any more.
    pub async fn run(mut self, shown: Shown, mut elsewhere: oneshot::Receiver<Value>) {
        if !matches!(shown, Shown::Form((_, Wanted::Terminal))) {
            kr_plugin::select! {
                () = sleep(MOMENT) => {}
                _ = &mut elsewhere => return,
            }
        }
        let (what, wanted) = match shown {
            Shown::Form(form) => form,
            // Answered at the computer while the call was read: there is no card to show.
            Shown::Permission(asked) => kr_plugin::select! {
                biased;
                _ = &mut elsewhere => return,
                card = self.permission(&asked) => card,
            },
        };
        self.wanted = wanted;
        let (title, detail) = match &what {
            AskWhat::Permission { title, detail, .. } => (title.clone(), detail.clone()),
            // A question's line in the conversation is the question, with the answer under it.
            AskWhat::Question { questions } => (
                questions.first().map(|question| question.text.clone()).unwrap_or_default(),
                String::new(),
            ),
            AskWhat::InTerminal { text } => (text.clone(), String::new()),
        };
        let files = match &self.wanted {
            Wanted::Permission(files) => Some((**files).clone()),
            _ => None,
        };
        // As often as a phone's answer doesn't arrive, while OpenCode still waits for one.
        for time in 1.. {
            // An ask that was answered is over, so each time has its own id on the same card.
            let ask = match time {
                1 => self.ask.clone(),
                _ => format!("{}-{time}", self.ask),
            };
            let show = |reply: Option<String>| {
                let (ask, title, detail) = (ask.clone(), title.clone(), detail.clone());
                self.shared.cx.put(&*self.item, What::Asked { ask, title, detail, reply });
            };
            let show_answer = |answer: &Value| match asks::answered(answer, &self.wanted) {
                said if said.is_empty() => show(Some(asks::words(answer, &self.wanted))),
                said => self.shared.cx.put_answers(&self.item, &ask, said),
            };
            show(None);
            let mut ticket = self.shared.cx.ask(Ask {
                id: ask.clone(),
                name: None,
                folder: None,
                what: what.clone(),
                files: files.clone(),
                hook: None,
            });
            let reply = kr_plugin::select! {
                reply = ticket.reply() => reply,
                said = &mut elsewhere => {
                    match said {
                        Ok(answer) => {
                            show_answer(&answer);
                            ticket.answered_here(asks::words(&answer, &self.wanted));
                        }
                        Err(_) => show(Some("No answer needed".into())),
                    }
                    return;
                }
            };
            let Some(reply) = reply else { break };
            match timeout(REPLY, self.send(reply.on(), &reply.answer)).await {
                Ok(Ok((answer, say))) => {
                    show_answer(&answer);
                    // With `kr` before the answer is, so that no end of ours loses the words.
                    let say = say.map(|words| (self.keep(&words), words));
                    reply.taken();
                    self.say(say).await;
                    return;
                }
                // OpenCode said no, maybe because somebody at the computer was first.
                Ok(Err(false)) => reply.refused("OpenCode didn't take that answer."),
                // No clear answer: OpenCode may have taken it, and the phone hears that.
                Ok(Err(true)) | Err(_) => reply.unsure(),
            }
            if let Ok(said) = timeout(MOMENT, &mut elsewhere).await {
                match said {
                    Ok(answer) => show_answer(&answer),
                    Err(_) => show(Some("No answer needed".into())),
                }
                return;
            }
            if !self.still_waits().await {
                break;
            }
        }
        // The answer from the computer is still to come.
        if let Ok(answer) = elsewhere.await {
            let (ask, reply) = (self.ask, Some(asks::words(&answer, &self.wanted)));
            match asks::answered(&answer, &self.wanted) {
                said if said.is_empty() => {
                    self.shared.cx.put(self.item, What::Asked { ask, title, detail, reply });
                }
                said => self.shared.cx.put_answers(&self.item, &ask, said),
            }
        }
    }

    /// What a permission's card says. The request names a part of what runs at most, so the call
    /// that asks is read from the conversation, with where that works.
    async fn permission(&self, asked: &Value) -> (AskWhat, Wanted) {
        let source = &asked["source"];
        let path = format!("/api/session/{}", self.session);
        let call = async {
            let message = source["messageID"].as_str().filter(|_| source["type"] == "tool")?;
            let message = self.api.get(&format!("{path}/message/{message}")).await.ok()?;
            let parts = message["content"].as_array()?;
            parts.iter().find(|part| part["type"] == "tool" && part["id"] == source["id"]).cloned()
        };
        let (call, session) = kr_plugin::join!(call, self.api.get(&path));
        let works = session.ok();
        let works = works.as_ref().and_then(|session| session["location"]["directory"].as_str());
        let folder = self.shared.cx.folder();
        asks::permission(asked, works.unwrap_or_default(), &folder, call.as_ref())
    }

    /// Whether OpenCode still has this request. Not knowing, we take it that it has.
    async fn still_waits(&self) -> bool {
        let kind = match self.wanted {
            Wanted::Permission(_) => "permission",
            _ => "form",
        };
        let path = format!("/api/session/{}/{kind}", self.session);
        let open = self.api.get(&path).await;
        let open = open.ok().and_then(|open| open.as_array().cloned());
        open.is_none_or(|open| open.iter().any(|one| one["id"] == self.request.as_str()))
    }

    /// Gives OpenCode a phone's answer. Once it has taken it, what it has and what the person said
    /// with it. The error says whether it may have taken it all the same.
    async fn send(&self, on: On, answer: &Answer) -> Result<(Value, Option<String>), bool> {
        let (session, request) = (&self.session, &self.request);
        match asks::reply(&self.wanted, answer).ok_or(false)? {
            asks::Send::Permission(body, say) => {
                let path = format!("/api/session/{session}/permission/{request}/reply");
                self.api.post(on, &path, &body).await.map_err(|no| no.unsure)?;
                Ok((body["decision"].clone(), say))
            }
            asks::Send::Form(body) => {
                let path = format!("/api/session/{session}/form/{request}/reply");
                self.api.post(on, &path, &body).await.map_err(|no| no.unsure)?;
                Ok((body["answer"].clone(), None))
            }
            asks::Send::Dismiss(say) => {
                let path = format!("/api/session/{session}/form/{request}");
                self.api.delete(on, &path).await.map_err(|no| no.unsure)?;
                Ok(("Dismissed".into(), say))
            }
        }
    }

    fn keep(&self, words: &str) -> Kept {
        let body = json!({ "text": words, "delivery": "steer" });
        queue::keep(&self.shared, &self.session, body)
    }

    /// Passes on what the person said with their answer.
    async fn say(&self, said: Option<(Kept, String)>) {
        let Some((kept, words)) = said else { return };
        // OpenCode stops the turn after a refusal, and what reaches it before the stop stays in
        // its queue unanswered.
        self.shared.stopped(&self.session).await;
        let given = queue::give(&self.shared, &self.api, &self.session, &kept, None).await;
        if given.is_err_and(|refused| !refused.unsure) {
            // The person has been told that their answer was taken, so these come back to them.
            match self.shared.cx.shows_held() {
                true => self.shared.cx.hold(&kept.id),
                false => {
                    let text = format!("This didn't reach OpenCode: {words}");
                    let note = What::Note { text, bad: true };
                    self.shared.cx.put(format!("{}-words", self.ask), note);
                    self.shared.cx.forget(&kept.id, "This wasn't sent.", true);
                }
            }
        }
    }
}

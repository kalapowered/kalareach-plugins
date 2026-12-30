// SPDX-License-Identifier: Apache-2.0

//! What Codex waits for a person to say: its server's requests, questions that it asks in passing,
//! and whether to carry out a plan.

use crate::asks;
use crate::follow::Follow;
use crate::items;
use crate::waiting::{self, Answered, For, Waiting};
use kr_plugin::api::talk::{AskWhat, DetailIs, Said, What};
use kr_plugin::sync::mpsc;
use kr_plugin::time::now;
use serde_json::{Value, json};

/// The key of the ask about a plan. Those of requests are their ids, and a question asked in passing
/// has "q:" before its own.
pub const PLAN: &str = "plan";

impl Follow {
    /// `shortened`: not all of it got here.
    pub fn request(&mut self, id: Value, method: &str, params: &Value, shortened: bool) {
        let key = id.to_string();
        if self.asks.contains_key(&key) {
            return;
        }
        let item = params["itemId"].as_str().and_then(|item| self.going.get(item));
        // The folder that the ask is shown under. Any other one is named in the ask.
        let Some((mut what, kind)) = asks::ask(method, params, item, &self.cx.folder()) else {
            return;
        };
        match &mut what {
            AskWhat::Permission { partly, .. } => *partly |= shortened,
            // A question may be missing, or that an answer is a secret.
            AskWhat::Question { .. } if shortened => {
                let text = "Answer in the terminal: Codex asks something long.";
                what = AskWhat::InTerminal { text: text.to_owned() };
            }
            _ => {}
        }
        // The screen shows it, and the card shows the screen with its keys.
        if let AskWhat::InTerminal { text } = what {
            self.desk.insert(key, text);
            return;
        }
        let number = id.as_str().map_or_else(|| key.clone(), str::to_owned);
        let thread = params["threadId"].as_str().map(str::to_owned);
        let row = waiting::row(method, params);
        self.wait(key, number, row, what, For::Request { id, kind, thread });
    }

    /// Codex's screen asks this by itself after a plan, with nothing from the server.
    pub fn ask_about_the_plan(&mut self) {
        let planning = {
            let state = self.shared.state();
            let mode = |settings: &Value| settings["collaborationMode"]["mode"] == "plan";
            state.thread.as_ref().is_some_and(|thread| mode(&thread.settings))
        };
        let Some(plan) = self.plan.take().filter(|_| planning) else { return };
        let what = AskWhat::Permission {
            title: "Implement this plan".into(),
            // Whole: `kr` cuts what is too long to show, and then takes "Allow" away.
            detail: plan,
            detail_is: DetailIs::Text,
            why: None,
            diff: None,
            always: Vec::new(),
            partly: false,
        };
        self.wait(PLAN.into(), format!("{PLAN}-{}", now()), None, what, For::Plan);
    }

    /// Somebody went on after a plan, at the desk or with words from a phone.
    pub fn plan_answered(&mut self, item: &Value) {
        let Some(ask) = self.asks.remove(PLAN) else { return };
        if item["content"][0]["text"] == waiting::IMPLEMENT {
            let _ = ask.send(Answered { here: true, result: json!({ "decision": "accept" }) });
        }
    }

    /// Questions that Codex asks while it goes on working.
    pub fn passing(&mut self, item: &Value) {
        let Some(id) = item["id"].as_str() else { return };
        for (number, title, what) in waiting::passing(item) {
            let question = asks::passing_id(id, number);
            let wanted = For::Passing { item: id.to_owned(), number, title };
            self.wait(format!("q:{question}"), format!("{id}-{number}"), None, what, wanted);
        }
    }

    /// Questions that the person answered at the desk, or with words from a phone.
    pub fn answered_in_passing(&mut self, item: &Value) {
        let Some(text) = item["content"][0]["text"].as_str() else { return };
        let words = items::shown(item, true, &self.folder).into_iter().next();
        let Some((_, What::Said(Said { text: words, .. }))) = words else { return };
        for question in asks::answered_ids(text) {
            if let Some(ask) = self.asks.remove(&format!("q:{question}")) {
                let result = json!({ "answers": { "0": { "answers": [words] } } });
                let _ = ask.send(Answered { here: true, result });
            }
        }
    }

    pub fn wait(
        &mut self,
        key: String,
        number: String,
        row: Option<String>,
        what: AskWhat,
        wanted: For,
    ) {
        let (title, detail) = match &what {
            // The plan is there already, above its line.
            AskWhat::Permission { title, .. } if matches!(wanted, For::Plan) => {
                (title.clone(), String::new())
            }
            AskWhat::Permission { title, detail, .. } => (title.clone(), detail.clone()),
            // A question's line in the conversation is the question, with the answer under it.
            AskWhat::Question { questions } => {
                (questions.first().map(|one| one.text.clone()).unwrap_or_default(), String::new())
            }
            AskWhat::InTerminal { text } => (text.clone(), String::new()),
        };
        let (send, answered) = mpsc::unbounded_channel();
        let ask = format!("codex-{}-{number}", self.instance);
        let item = row.unwrap_or_else(|| ask.clone());
        let waiting = Waiting { shared: self.shared.clone(), item, ask, title, detail, wanted };
        self.asks.insert(key.clone(), send);
        self.waiting.spawn(async move {
            waiting.run(what, answered).await;
            key
        });
    }
}

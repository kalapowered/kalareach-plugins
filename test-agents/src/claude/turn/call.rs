// SPDX-License-Identifier: Apache-2.0

//! One use of a tool: who allows it, and what is said and written about it.

use super::{End, INTERRUPTED, Nudge, PIECE, Work, message_id};
use crate::claude::app::{Mode, State, switch_mode};
use crate::claude::dialog::{Dialog, Outcome};
use crate::claude::page::Line;
use crate::claude::tools::Call;
use crate::now;
use crate::recorded::with;
use crate::script::{self, Step};
use serde_json::{Value, json};
use std::time::Instant;

/// Who allowed something, by the words that the transcript has for it.
#[derive(Clone, Copy, PartialEq)]
pub enum By {
    Nobody,
    Hook,
    Person,
}

/// A use of a tool that nothing stands in the way of.
pub struct Allowed {
    /// On the page.
    pub place: usize,
    pub id: String,
    pub by: By,
    /// What was picked at the desk.
    pub choice: usize,
    pub words: String,
    pub input: Value,
    pub began: Instant,
}

impl Allowed {
    /// The use of the tool, as the model wrote it.
    fn write(&self, state: &mut State, call: &Call) {
        let message = message_id();
        state.wrote("thinking", &message, [("message.stop_reason", json!("tool_use"))]);
        let values = [
            ("message.content.0.id", json!(self.id)),
            ("message.content.0.name", json!(call.tool)),
            ("message.content.0.input", call.input.clone()),
        ];
        state.wrote("call", &message, values);
    }
}

/// What a tool gives back.
pub struct Gives {
    /// In place of the one before, if there is one.
    pub title: String,
    pub shown: Vec<Line>,
    /// For the model.
    pub text: String,
    /// For the transcript and the hook.
    pub value: Value,
}

impl Work {
    /// Shows a tool, asks about it, and writes it down.
    pub fn begin_call(&mut self, call: &mut Call) -> Result<Allowed, End> {
        // No model has a tool ready at once, and what is typed meanwhile has to find the prompt.
        self.rest(PIECE)?;
        self.answers = true;
        let place = self.app.with(|state| {
            let running = [Line::new("● ", &call.title), Line::new("  ⎿  ", "Waiting…")];
            state.show(if call.title.is_empty() { Vec::new() } else { running.into() })
        });
        let mut allowed = Allowed {
            place,
            id: format!("toolu_{}", now::id()),
            by: By::Nobody,
            choice: 0,
            words: String::new(),
            input: call.input.clone(),
            began: Instant::now(),
        };
        let event = self.app.with(|state| {
            let values = [
                ("tool_name", json!(call.tool)),
                ("tool_input", call.input.clone()),
                ("tool_use_id", json!(allowed.id)),
            ];
            state.event("PreToolUse", values)
        });
        let answers = self.tell("PreToolUse", &event);
        for answer in &answers {
            let output = &answer.says["hookSpecificOutput"];
            if output["permissionDecision"] == "deny" {
                let why = output["permissionDecisionReason"].as_str().unwrap_or_default();
                self.app.with(|state| allowed.write(state, call));
                self.denied(&allowed, why, "PreToolUse");
                // This tool is not there, and the rest is still to be done.
                return Err(End::Refused(self.steps.drain(..).collect()));
            }
        }
        let asks = self.app.with(|state| match (state.mode, call.tool.as_str()) {
            (_, "AskUserQuestion" | "ExitPlanMode") => true,
            (Mode::Auto, _) | (Mode::AcceptEdits, "Edit" | "Write") => false,
            _ => true,
        });
        if let Some(dialog) = call.asks.take().filter(|_| asks) {
            self.ask(call, dialog, &mut allowed)?;
        } else {
            self.app.with(|state| allowed.write(state, call));
        }
        allowed.began = Instant::now();
        self.app.with(|state| {
            state.session.record("call-started", []);
            if call.tool == "Bash" {
                state.blocks[place][1] = Line::new("  ⎿  ", "Running…");
            }
        });
        Ok(allowed)
    }

    /// Asks at the desk and through the hook at the same time. Whoever is first counts.
    fn ask(&self, call: &Call, dialog: Dialog, allowed: &mut Allowed) -> Result<(), End> {
        let answers = matches!(&*call.tool, "AskUserQuestion" | "ExitPlanMode");
        let event = self.app.with(|state| {
            state.dialogs.push_back(dialog);
            let name = format!("PermissionRequest/{}", call.tool);
            let mut event = state.event(&name, [("tool_input", call.input.clone())]);
            if let Some(offers) = event.get_mut("permission_suggestions") {
                *offers = call.offers.clone();
            }
            event
        });
        let hooks = self.app.hooks.start(&self.app.faults, "PermissionRequest", &call.tool, &event);
        let stop_hooks = hooks.stopper();
        let nudge = self.nudge.clone();
        std::thread::spawn(move || {
            for answer in hooks.answers.iter().take(hooks.count) {
                let decision = answer.says["hookSpecificOutput"]["decision"].clone();
                if decision.is_object() {
                    // The turn may have gone on without it.
                    let _ = nudge.send(Nudge::Hook(decision));
                }
            }
        });
        self.app.with(|state| allowed.write(state, call));
        loop {
            match self.inbox.recv().expect("it has a sender itself") {
                // A yes without an answer is none to these, so the dialog stays.
                Nudge::Hook(decision)
                    if answers
                        && decision["behavior"] == "allow"
                        && !decision["updatedInput"].is_object() => {}
                Nudge::Hook(decision) => {
                    self.app.with(|state| drop(state.dialogs.pop_front()));
                    return self.decided(call, &decision, allowed);
                }
                Nudge::Desk(Outcome::Chosen { at, words, .. }) if at < call.yes => {
                    stop_hooks();
                    allowed.by = By::Person;
                    allowed.choice = at;
                    allowed.words = words;
                    return Ok(());
                }
                Nudge::Desk(Outcome::Chosen { words, .. }) if answers && !words.is_empty() => {
                    stop_hooks();
                    self.declined(allowed, "user");
                    return Err(End::Refused(script::steps(&words, "")));
                }
                Nudge::Desk(_) | Nudge::Stop => {
                    stop_hooks();
                    self.app.with(|state| drop(state.session.record("declined-call", [])));
                    self.declined(allowed, "user");
                    return Err(End::Stopped);
                }
                Nudge::Over(..) => {}
            }
        }
    }

    /// What a hook said about a question.
    fn decided(&self, call: &Call, decision: &Value, allowed: &mut Allowed) -> Result<(), End> {
        if decision["behavior"] == "allow" {
            allowed.by = By::Hook;
            if let Some(input) = decision.get("updatedInput") {
                allowed.input = input.clone();
            }
            let modes = decision["updatedPermissions"].as_array().into_iter().flatten();
            let mode = modes
                .filter(|one| one["type"] == "setMode")
                .find_map(|one| Some(Mode::read(one["mode"].as_str()?)));
            // A yes to a plan that says nothing else is one for all edits too.
            let after = (call.tool == "ExitPlanMode").then_some(Mode::AcceptEdits);
            if let Some(mode) = mode.or(after) {
                self.app.with(|state| switch_mode(&self.app, state, mode));
            }
            return Ok(());
        }
        if decision["interrupt"] == true {
            self.declined(allowed, "system");
            return Err(End::Stopped);
        }
        let why = decision["message"].as_str().unwrap_or_default();
        self.denied(allowed, why, "PermissionRequest");
        // The words that came with the no say what to do instead.
        let words = why.split_once("wrote: ").map_or("", |(_, words)| words);
        let steps = script::steps(words, "");
        let nothing = matches!(&steps[..], [Step::Say(said)] if said.starts_with("You said"));
        let instead = Step::Say("I did not do it.".into());
        Err(End::Refused(if nothing { vec![instead] } else { steps }))
    }

    /// A hook said no, and the turn goes on.
    pub fn denied(&self, allowed: &Allowed, why: &str, hook: &str) {
        self.app.with(|state| {
            let block = &mut state.blocks[allowed.place];
            block.truncate(1);
            block.push(Line::new("  ⎿  ", &format!("Error: {why}")));
            block.push(Line::new("  ⎿  ", &format!("Denied by {hook} hook")));
            state.session.record(
                "denied",
                [
                    ("message.content.0.tool_use_id", json!(allowed.id)),
                    ("message.content.0.content", json!(why)),
                    ("toolUseResult", json!(format!("Error: {why}"))),
                    ("permissionDecision.reasonCode", json!(format!("hook:{hook}"))),
                ],
            );
        });
    }

    /// Somebody said no and nothing else, which stops the turn too.
    fn declined(&self, allowed: &Allowed, source: &str) {
        self.stopped_at(allowed);
        self.interrupted(source, "permission_denied");
        self.app.with(|state| {
            let id = [("message.content.0.tool_use_id", json!(allowed.id))];
            state.session.record("rejected", id);
            state.session.record("stopped-at-tool", []);
        });
    }

    pub fn stopped_at(&self, allowed: &Allowed) {
        self.app.with(|state| {
            state.turn = None;
            let block = &mut state.blocks[allowed.place];
            block.truncate(1);
            block.push(Line::new("  ⎿  ", INTERRUPTED));
        });
    }

    /// Tells the hook what a tool gave back, writes it down and shows it.
    pub fn result(&mut self, call: &Call, allowed: &Allowed, gives: Gives) {
        let took = u64::try_from(allowed.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        let failed = gives.value.is_string();
        let hook = if failed { "PostToolUseFailure" } else { "PostToolUse" };
        let event = self.app.with(|state| {
            let input = if call.tool == "ExitPlanMode" { json!({}) } else { call.input.clone() };
            let same = [
                ("tool_input", input),
                ("tool_use_id", json!(allowed.id)),
                ("duration_ms", json!(took)),
            ];
            if failed {
                let event = state.event(hook, same);
                let more = [("tool_name", json!(call.tool)), ("error", json!(gives.text))];
                return with(event, more);
            }
            let event = state.event(&format!("{hook}/{}", call.tool), same);
            with(event, [("tool_response", gives.value.clone())])
        });
        self.tell(hook, &event);
        self.app.with(|state| {
            let block = &mut state.blocks[allowed.place];
            block.truncate(1);
            if !gives.title.is_empty() {
                *block = vec![Line::new("● ", &gives.title)];
            }
            block.extend(gives.shown);
            if allowed.by == By::Hook {
                block.push(Line::new("  ⎿  ", "Allowed by PermissionRequest hook"));
            }
            let by = match allowed.by {
                By::Nobody => "result/Bash",
                By::Hook => "result/Bash/hook",
                By::Person => "result/Bash/person",
            };
            let decision = state.session.shapes.record(by)["permissionDecision"].take();
            let values = [
                ("message.content.0.tool_use_id", json!(allowed.id)),
                ("message.content.0.content", json!(gives.text)),
                ("toolUseResult", gives.value),
                ("permissionDecision", decision),
            ];
            let name = if failed { "result/Bash/failed" } else { &format!("result/{}", call.tool) };
            state.session.record(name, values);
        });
        self.take_queue();
    }
}

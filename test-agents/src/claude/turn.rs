// SPDX-License-Identifier: Apache-2.0

//! What the agent does between a message and the end of its turn. Each turn has a thread.

use super::app::{App, Mode, State, switch_mode};
use super::dialog::{Dialog, Outcome};
use super::hooks::Answer;
use super::page::{Draft, Line};
use super::tools::{self, Call, Change};
use crate::now;
use crate::recorded::with;
use crate::run::{self, Running};
use crate::script::{self, Step};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub const INTERRUPTED: &str = "Interrupted · What should Claude do instead?";
/// How long the real one takes at least for a piece of an answer.
const PIECE: Duration = Duration::from_millis(500);
/// How long a command runs before its time is shown.
const LONG: Duration = Duration::from_secs(3);

/// A turn that goes on, as the page and the keys see it.
pub struct Active {
    id: String,
    pub nudge: Sender<Nudge>,
    pub verb: &'static str,
    pub began: Instant,
    /// "running Stop hook".
    pub hook: Option<String>,
}

/// What reaches a turn while it goes on.
pub enum Nudge {
    Stop,
    /// The answer to its dialog.
    Desk(Outcome),
    /// What a hook decided about its question.
    Hook(Value),
    /// The command is over, with this output and code.
    Over(String, i32),
}

pub struct Message {
    pub text: String,
    /// Its hook has run already.
    pub asked: bool,
    /// It waited behind another turn.
    pub queued: bool,
    /// The text of a command of the person's own.
    pub filled: Option<String>,
}

impl Message {
    pub fn typed(text: String) -> Message {
        Message { text, asked: false, queued: false, filled: None }
    }
}

/// Why a turn ends before its last step.
enum End {
    Stopped,
    /// This comes in place of the rest.
    Refused(Vec<Step>),
    Failed,
}

/// Who allowed something, by the words that the transcript has for it.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Nobody,
    Hook,
    Person,
}

struct Work {
    app: Arc<App>,
    nudge: Sender<Nudge>,
    inbox: Receiver<Nudge>,
    id: String,
    began: Instant,
    steps: VecDeque<Step>,
    /// The person's answer to the last question.
    chosen: Option<String>,
    /// What it wrote last.
    said: String,
    /// Something of an answer stands there.
    answers: bool,
}

/// Begins a turn with one message, or with all that waited.
pub fn begin(app: &Arc<App>, state: &mut State, messages: Vec<Message>) {
    let (nudge, inbox) = channel();
    let id = now::id();
    let verbs = ["Churning", "Baking", "Brewing", "Whirlpooling"];
    state.turn = Some(Active {
        id: id.clone(),
        nudge: nudge.clone(),
        verb: verbs[state.session.prompts % verbs.len()],
        began: Instant::now(),
        hook: None,
    });
    for message in &messages {
        state.show(vec![Line::new("❯ ", &message.text)]);
    }
    let work = Work {
        app: app.clone(),
        nudge,
        inbox,
        id,
        began: Instant::now(),
        steps: VecDeque::new(),
        chosen: None,
        said: String::new(),
        answers: false,
    };
    std::thread::spawn(move || work.run(messages));
}

fn dequeue(state: &mut State) {
    for _ in &state.queue {
        state.session.record("dequeue", []);
    }
}

fn begin_queued(app: &Arc<App>, state: &mut State) {
    let words = std::mem::take(&mut state.queue);
    if words.is_empty() {
        return;
    }
    state.session.prompt = now::id();
    let queued = |text| Message { asked: true, queued: true, ..Message::typed(text) };
    begin(app, state, words.into_iter().map(queued).collect());
}

/// Nothing was answered yet, so the words go back to where they can be changed.
fn take_back(state: &mut State, messages: &[Message]) {
    state.turn = None;
    if state.draft.letters.is_empty() {
        state.blocks.truncate(state.blocks.len() - messages.len());
        let words: Vec<&str> = messages.iter().map(|message| &*message.text).collect();
        state.draft = Draft::of(&words.join("\n"));
    } else {
        state.show(vec![Line::new("∷ ", INTERRUPTED)]);
    }
}

/// Writes a message down, and returns what it asks for.
fn take_in(state: &mut State, message: &Message) -> Vec<Step> {
    let session = &mut state.session;
    session.prompts += 1;
    let position = json!({ "promptIndex": session.prompts, "turnIndex": session.prompts });
    if session.first.is_empty() {
        session.first.clone_from(&message.text);
    }
    let first = session.first.clone();
    let mut steps = script::steps(message.filled.as_ref().unwrap_or(&message.text), &first);
    if let Some(filled) = &message.filled {
        let (name, rest) = message.text.split_once(' ').unwrap_or((&message.text, ""));
        let text = format!(
            "<command-message>{}</command-message>\n<command-name>{name}</command-name>\n\
             <command-args>{rest}</command-args>",
            name.trim_start_matches('/')
        );
        let values = [("message.content", json!(text)), ("turnPosition", position)];
        session.record("own-command", values);
        session.record("own-command-text", [("message.content.0.text", json!(filled))]);
    } else {
        let name = if message.queued { "queued-prompt" } else { "prompt" };
        let mode = json!(state.mode.name());
        let text = json!(message.text);
        let same = [("permissionMode", mode), ("turnPosition", position)];
        let pictures: Vec<String> = state
            .pictures
            .iter()
            .enumerate()
            .filter(|(at, _)| message.text.contains(&format!("[Image #{}]", at + 1)))
            .map(|(_, path)| path.clone())
            .collect();
        if pictures.is_empty() {
            let shape = with(state.session.shapes.record(name), same);
            state.session.write(name, with(shape, [("message.content", text)]));
        } else {
            let name = "prompt-with-picture";
            let shape = with(state.session.shapes.record(name), same);
            state.session.write(name, with(shape, [("message.content.0.text", text)]));
            // It can't look at them, but it knows their names.
            let names: Vec<&str> =
                pictures.iter().filter_map(|path| path.rsplit('/').next()).collect();
            steps = vec![Step::Say(format!("I see {}.", names.join(" and ")))];
            for path in &pictures {
                let text = json!(format!("[Image: source: {path}]"));
                state.session.record("picture", [("message.content.0.text", text)]);
            }
        }
    }
    if state.session.prompts == 1 {
        let title: Vec<&str> = message.text.split_whitespace().take(5).collect();
        state.session.name(&title.join(" "));
    }
    steps
}

/// Why a hook doesn't let a message through.
pub fn refused(answers: &[Answer]) -> Option<String> {
    answers.iter().find_map(|answer| {
        let why = if answer.code == Some(2) {
            answer.error.trim()
        } else if answer.says["decision"] == "block" {
            answer.says["reason"].as_str().unwrap_or_default()
        } else {
            return None;
        };
        Some(format!("[{}]: {why}", answer.command))
    })
}

/// Shows why a message was refused, and puts it back into the prompt.
pub fn give_back(state: &mut State, words: &str, why: &str) {
    let text =
        format!("UserPromptSubmit operation blocked by hook:\n{why}\n\n\nOriginal prompt: {words}");
    state.session.record("blocked", [("content", json!(text))]);
    state.show(vec![Line::new("∷ ", &text)]);
    if state.draft.letters.is_empty() {
        state.draft = Draft::of(words);
    }
}

impl State {
    /// What a hook gets, with what is set at the moment.
    pub fn event<const N: usize>(&self, name: &str, values: [(&str, Value); N]) -> Value {
        let mut event = self.session.event(name, values);
        for (field, value) in [
            ("permission_mode", json!(self.mode.name())),
            ("effort", json!({ "level": self.effort })),
        ] {
            if let Some(place) = event.get_mut(field) {
                *place = value;
            }
        }
        if !name.starts_with("PostModelSwitch") && event["model"].is_string() {
            event["model"] = json!(self.resolved(&self.model));
        }
        event
    }

    /// A record that the model made.
    fn wrote<const N: usize>(&mut self, name: &str, message: &str, values: [(&str, Value); N]) {
        let model = json!(self.resolved(&self.model));
        let record = self.session.shapes.record(name);
        let record = with(record, values);
        let content = record["message"]["content"].clone();
        let stop = record["message"]["stop_reason"].clone();
        self.session.record(
            name,
            [
                ("message.content", content),
                ("message.stop_reason", stop),
                ("message.id", json!(message)),
                ("message.model", model.clone()),
                ("requestedModel", model),
                ("effort", json!(self.effort)),
            ],
        );
    }
}

impl Work {
    fn run(mut self, messages: Vec<Message>) {
        for message in &messages {
            if message.asked {
                continue;
            }
            let event = self.app.with(|state| {
                state.session.prompt = now::id();
                state.event("UserPromptSubmit", [("prompt", json!(message.text))])
            });
            let answers = self.tell("UserPromptSubmit", &event);
            if let Some(why) = refused(&answers) {
                return self.app.with(|state| {
                    state.blocks.pop();
                    state.turn = None;
                    give_back(state, &message.text, &why);
                });
            }
        }
        self.app.with(|state| {
            for message in &messages {
                self.steps.extend(take_in(state, message));
            }
        });
        let mut end = Ok(());
        while let Some(step) = self.steps.pop_front() {
            end = self.step(step);
            match end {
                Ok(()) => {}
                Err(End::Refused(steps)) => {
                    self.steps = steps.into();
                    end = Ok(());
                }
                Err(End::Stopped | End::Failed) => break,
            }
        }
        if end.is_ok() {
            self.over();
        } else if matches!(end, Err(End::Stopped)) && !self.answers {
            self.app.with(|state| take_back(state, &messages));
        } else {
            let open =
                |state: &mut State| state.turn.as_ref().is_some_and(|turn| turn.id == self.id);
            if self.app.with(open) {
                self.cut(&message_id(), "");
            }
            // What waits begins at once, unless somebody took it back or has sent something else.
            self.app.with(|state| {
                if state.turn.is_none() {
                    dequeue(state);
                    begin_queued(&self.app, state);
                }
            });
        }
    }

    /// Runs hooks and says so in the row with the spinner.
    fn tell(&self, name: &str, event: &Value) -> Vec<Answer> {
        let tool = event["tool_name"].as_str().unwrap_or_default();
        let count = self.app.hooks.count(name, tool);
        let words = match count {
            0 => return Vec::new(),
            1 => format!("running {name} hook"),
            _ => format!("running {name} hooks… 0/{count}"),
        };
        let show = |hook: Option<String>| {
            self.app.with(|state| {
                if let Some(turn) = &mut state.turn {
                    turn.hook = hook;
                }
            });
        };
        show(Some(words));
        let answers = self.app.tell(name, event);
        show(None);
        answers
    }

    /// The next thing that happens. None: nothing within this time.
    fn wait(&self, time: Duration) -> Result<Option<Nudge>, End> {
        match self.inbox.recv_timeout(time) {
            Ok(Nudge::Stop) => Err(End::Stopped),
            Ok(nudge) => Ok(Some(nudge)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => unreachable!("it has a sender itself"),
        }
    }

    /// Works on without a word.
    fn rest(&self, time: Duration) -> Result<(), End> {
        let end = Instant::now() + time;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            self.wait(left)?;
        }
        Ok(())
    }

    fn step(&mut self, step: Step) -> Result<(), End> {
        match step {
            Step::Say(text) => self.say(&text)?,
            Step::Long(words) => self.write(&script::long(words))?,
            Step::Run(command) => self.command(&command, false)?,
            Step::Ask(command) => self.command(&command, true)?,
            Step::Edit { path, line } => {
                let new = format!("{line}\n");
                self.change(&Change { path: self.path(&path), old: None, new })?;
            }
            Step::Change { path, old, new } => {
                self.change(&Change { path: self.path(&path), old: Some(old), new })?;
            }
            Step::Question { text, choices, loud } => {
                self.question(&text, &choices)?;
                if let Some(chosen) = &self.chosen {
                    let chosen = if loud { chosen.to_uppercase() } else { chosen.clone() };
                    self.say(&format!("You chose: {chosen}."))?;
                }
            }
            Step::Plan(lines) => self.plan(&lines.join("\n"))?,
            Step::Tool(name) => self.other_tool(&name)?,
            Step::Wait(time) => self.rest(time)?,
            Step::Silent => self.silent()?,
            Step::Big(megabytes) => {
                self.command(&format!("yes 0123456789abcde | head -c {}", megabytes << 20), false)?;
            }
            Step::Fail => {
                self.fail();
                return Err(End::Failed);
            }
            Step::Die => std::process::exit(1),
            Step::Next(name, fault) => self.app.faults.next(&name, fault),
        }
        Ok(())
    }

    fn path(&self, path: &str) -> PathBuf {
        self.app.with(|state| state.session.folder.join(path))
    }

    /// Until the next message, or until it is stopped.
    fn silent(&mut self) -> Result<(), End> {
        while self.app.with(|state| state.queue.is_empty()) {
            self.wait(Duration::from_millis(50))?;
        }
        self.take_queue();
        Ok(())
    }

    fn say(&mut self, text: &str) -> Result<(), End> {
        self.write(&text.split("\n\n").map(str::to_owned).collect::<Vec<_>>())
    }

    /// Writes an answer. Each paragraph stands there once the hook about it has ended.
    fn write(&mut self, paragraphs: &[String]) -> Result<(), End> {
        let (message, shown) = (message_id(), now::id());
        let mut place = None;
        let mut so_far = String::new();
        for (index, paragraph) in paragraphs.iter().enumerate() {
            let last = index + 1 == paragraphs.len();
            // As slowly as they are written.
            if let Err(end) = self.rest(PIECE) {
                if self.answers {
                    self.cut(&message, &so_far);
                }
                return Err(end);
            }
            self.answers = true;
            let delta = if last { paragraph.clone() } else { format!("{paragraph}\n\n") };
            let event = self.app.with(|state| {
                state.event(
                    "MessageDisplay",
                    [
                        ("turn_id", json!(self.id)),
                        ("message_id", json!(shown)),
                        ("index", json!(index)),
                        ("final", json!(last)),
                        ("delta", json!(delta)),
                    ],
                )
            });
            self.tell("MessageDisplay", &event);
            so_far += &delta;
            self.app.with(|state| {
                let lines = vec![Line::new("● ", so_far.trim_end())];
                match place {
                    Some(place) => state.blocks[place] = lines,
                    None => place = Some(state.show(lines)),
                }
            });
        }
        self.said.clone_from(&so_far);
        self.app.with(|state| {
            let stop = ("message.stop_reason", json!("end_turn"));
            state.wrote("thinking", &message, [stop.clone()]);
            state.wrote("text", &message, [("message.content.0.text", json!(so_far)), stop]);
        });
        Ok(())
    }

    /// Stopped in the middle of an answer.
    fn cut(&self, message: &str, so_far: &str) {
        self.app.with(|state| {
            state.turn = None;
            state.show(vec![Line::new("∷ ", INTERRUPTED)]);
        });
        self.interrupted("user", "stop");
        self.app.with(|state| {
            state.wrote("thinking", message, [("message.stop_reason", Value::Null)]);
            if !so_far.is_empty() {
                let text = json!(so_far.trim_end());
                state.wrote("cut-text", message, [("message.content.0.text", text)]);
            }
            state.session.record("stopped", [("interruptedMessageId", json!(message))]);
        });
    }

    fn interrupted(&self, source: &str, reason: &str) {
        let event = self
            .app
            .with(|state| state.event(&format!("Interrupt/{source}"), [("reason", json!(reason))]));
        self.app.tell("Interrupt", &event);
    }

    /// Shows a tool, asks about it, and writes it down.
    fn begin_call(&mut self, call: &mut Call) -> Result<Allowed, End> {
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
    fn denied(&self, allowed: &Allowed, why: &str, hook: &str) {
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

    fn stopped_at(&self, allowed: &Allowed) {
        self.app.with(|state| {
            state.turn = None;
            let block = &mut state.blocks[allowed.place];
            block.truncate(1);
            block.push(Line::new("  ⎿  ", INTERRUPTED));
        });
    }

    /// Tells the hook what a tool gave back, writes it down and shows it.
    fn result(&mut self, call: &Call, allowed: &Allowed, gives: Gives) {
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

    /// What waits is taken in between two tools.
    fn take_queue(&mut self) {
        self.app.with(|state| {
            for words in std::mem::take(&mut state.queue) {
                let (id, delivery) = (json!(now::id()), json!(now::id()));
                let taken = [
                    ("content", json!(words)),
                    ("commandUuid", id.clone()),
                    ("deliveryId", delivery.clone()),
                ];
                state.session.record("remove", taken);
                let time = json!(now::iso(now::ms()));
                let queued = [
                    ("attachment.prompt", json!(words)),
                    ("attachment.source_uuid", id),
                    ("attachment.delivery_id", delivery),
                    ("attachment.timestamp", time),
                    ("rendered.0.content", json!(words)),
                ];
                state.session.record("queued", queued);
                state.show(vec![Line::new("❯ ", &words)]);
                self.steps.extend(script::steps(&words, &state.session.first));
            }
        });
    }

    fn command(&mut self, command: &str, asks: bool) -> Result<(), End> {
        let folder = self.path("");
        let mut call = tools::command(command, &folder, asks, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person && allowed.choice == 2 {
            self.app.with(|state| switch_mode(&self.app, state, Mode::Auto));
        }
        let nudge = self.nudge.clone();
        let over = move |_: &Arc<Running>, output: &str, code| {
            // The turn may be long gone.
            let _ = nudge.send(Nudge::Over(output.trim_end().to_owned(), code));
        };
        let running = run::start(command, &folder, |_| {}, over);
        let (output, code) = loop {
            match self.wait(Duration::from_millis(500)) {
                Ok(Some(Nudge::Over(output, code))) => break (output, code),
                Ok(_) if allowed.began.elapsed() > LONG => self.app.with(|state| {
                    let time = format!("Running… ({}s)", allowed.began.elapsed().as_secs());
                    let block = &mut state.blocks[allowed.place];
                    block.truncate(1);
                    block.push(Line::new("  ⎿  ", &time));
                    block.push(Line::new("     ", "(ctrl+b to run in background)"));
                }),
                Ok(_) => {}
                Err(end) => {
                    running.stop();
                    self.stopped_at(&allowed);
                    self.interrupted("user", "stop");
                    self.app.with(|state| {
                        let id = [("message.content.0.tool_use_id", json!(allowed.id))];
                        state.session.record("stopped-call", id);
                        state.session.record("stopped-at-tool", []);
                    });
                    return Err(end);
                }
            }
        };
        let mut rows: Vec<&str> = output.lines().take(3).collect();
        let more = output.lines().count().saturating_sub(3);
        let more = format!("… +{more} lines (ctrl+o to expand)");
        if output.lines().count() > 3 {
            rows.push(&more);
        }
        let error = format!("Error: Exit code {code}");
        if code != 0 {
            rows.insert(0, &error);
        }
        let shown = if rows.is_empty() { "(No output)".into() } else { rows.join("\n") };
        let text = match (code, output.is_empty()) {
            (0, true) => "(Bash completed with no output)".to_owned(),
            (0, false) => output.clone(),
            _ => format!("Exit code {code}\n{output}").trim_end().to_owned(),
        };
        let gives = Gives {
            title: String::new(),
            shown: vec![Line::new("  ⎿  ", &shown)],
            value: if code == 0 {
                json!({
                    "stdout": output, "stderr": "", "interrupted": false, "isImage": false,
                    "noOutputExpected": output.is_empty(),
                })
            } else {
                json!(format!("Error: Exit code {code}\n{output}").trim_end())
            },
            text,
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    fn change(&mut self, change: &Change) -> Result<(), End> {
        let mut call = change.call(true, &self.nudge);
        let shown = change.shown("      ");
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person && allowed.choice == 1 {
            self.app.with(|state| switch_mode(&self.app, state, Mode::AcceptEdits));
        }
        let name = change.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let path = change.path.to_string_lossy();
        let lines = change.new.lines().count();
        let some = |count: usize| format!("{count} line{}", if count == 1 { "" } else { "s" });
        let (about, text) = match &change.old {
            Some(old) => (
                format!("Added {}, removed {}", some(lines), some(old.lines().count())),
                format!("The file {path} has been updated successfully."),
            ),
            None => (
                format!("Wrote {} to {name}", some(lines)),
                format!("File created successfully at: {path}"),
            ),
        };
        let gives = match change.make() {
            Ok(value) => {
                let mut rows = vec![Line::new("  ⎿  ", &about)];
                rows.extend(shown);
                Gives { title: String::new(), shown: rows, text, value }
            }
            Err(why) => Gives {
                title: String::new(),
                shown: vec![Line::new("  ⎿  ", &format!("Error: {why}"))],
                value: json!(format!("Error: {why}")),
                text: why,
            },
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    fn question(&mut self, text: &str, choices: &[String]) -> Result<(), End> {
        let mut call = tools::question(text, choices, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        let answer = match allowed.by {
            By::Person => allowed.words.clone(),
            _ => allowed.input["answers"][text].as_str().unwrap_or_default().to_owned(),
        };
        let gives = Gives {
            title: "Answered Claude's questions:".into(),
            shown: vec![Line::new("  ⎿  ", &format!("· {text} → {answer}"))],
            text: format!(
                "Your questions have been answered: \"{text}\"=\"{answer}\". \
                 You can now continue with these answers in mind."
            ),
            value: json!({ "questions": call.input["questions"], "answers": { text: answer } }),
        };
        self.result(&call, &allowed, gives);
        self.chosen = Some(answer);
        Ok(())
    }

    /// Writes the plan into its file, as the real one does, and then asks about it.
    fn plan(&mut self, plan: &str) -> Result<(), End> {
        let file = self.app.with(|state| {
            state.session.config.join("plans").join(format!("{}.md", state.session.id))
        });
        let change = Change { path: file.clone(), old: None, new: format!("{plan}\n") };
        let mut call = change.call(false, &self.nudge);
        call.title = "Updated plan".into();
        let allowed = self.begin_call(&mut call)?;
        let value = change.make().unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        let shown = vec![Line::new("  ⎿  ", "/plan to preview")];
        let text = format!("File created successfully at: {}", file.to_string_lossy());
        self.result(&call, &allowed, Gives { title: String::new(), shown, text, value });

        let mut call = tools::plan(plan, &file, &self.nudge);
        let allowed = self.begin_call(&mut call)?;
        if allowed.by == By::Person {
            let mode = if allowed.choice == 0 { Mode::Auto } else { Mode::Default };
            self.app.with(|state| switch_mode(&self.app, state, mode));
        }
        let mut shown =
            vec![Line::new("  ⎿  ", &format!("Plan saved to: {}", file.to_string_lossy()))];
        shown.extend(plan.lines().map(|line| Line::new("     ", line)));
        let gives = Gives {
            title: "Approved Claude's plan".into(),
            shown,
            text: format!(
                "User has approved your plan. You can now start coding.\n\n## Approved Plan:\n{plan}"
            ),
            value: json!({ "plan": plan, "isAgent": false, "filePath": file.to_string_lossy() }),
        };
        self.result(&call, &allowed, gives);
        Ok(())
    }

    /// A tool that this agent doesn't have. A hook may say something about it all the same.
    fn other_tool(&mut self, name: &str) -> Result<(), End> {
        let mut call = Call {
            tool: name.to_owned(),
            input: json!({}),
            title: format!("{name}()"),
            asks: None,
            offers: Value::Null,
            yes: 0,
        };
        let allowed = self.begin_call(&mut call)?;
        self.denied(&allowed, &format!("No such tool available: {name}"), "PreToolUse");
        Ok(())
    }

    /// The model can't be reached.
    fn fail(&self) {
        let event = self.app.with(|state| {
            state.turn = None;
            let record = state.session.record("failed", []);
            let said = &record["message"]["content"][0]["text"];
            state.show(vec![Line::new("∷ ", said.as_str().unwrap_or_default())]);
            state.event("StopFailure", [("last_assistant_message", said.clone())])
        });
        self.app.tell("StopFailure", &event);
    }

    /// The end of a turn that did all it was to do.
    fn over(self) {
        let event = self.app.with(|state| {
            state.event("Stop", [("last_assistant_message", json!(self.said.trim_end()))])
        });
        let began = Instant::now();
        let answers = self.tell("Stop", &event);
        let took = began.elapsed().as_millis();
        self.app.with(|state| {
            state.turn = None;
            let time = now::iso(now::ms());
            let done =
                format!("Churned for {}s · done {}", self.began.elapsed().as_secs(), &time[11..16]);
            state.show(vec![Line::new("✻ ", &done)]);
            dequeue(state);
            let infos: Vec<Value> = answers
                .iter()
                .map(|one| json!({ "command": one.command, "durationMs": took }))
                .collect();
            let values = [("hookCount", json!(infos.len())), ("hookInfos", json!(infos))];
            state.session.record("stop-hooks", values);
            let length = json!(self.began.elapsed().as_millis());
            state.session.record("turn-over", [("durationMs", length)]);
            begin_queued(&self.app, state);
        });
    }
}

/// A use of a tool that nothing stands in the way of.
struct Allowed {
    /// On the page.
    place: usize,
    id: String,
    by: By,
    /// What was picked at the desk.
    choice: usize,
    words: String,
    input: Value,
    began: Instant,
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
struct Gives {
    /// In place of the one before, if there is one.
    title: String,
    shown: Vec<Line>,
    /// For the model.
    text: String,
    /// For the transcript and the hook.
    value: Value,
}

fn message_id() -> String {
    format!("msg_{}", now::id())
}

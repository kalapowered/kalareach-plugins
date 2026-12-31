// SPDX-License-Identifier: Apache-2.0

//! What the agent does between a message and the end of its turn. Each turn has a thread.

mod call;
mod uses;

use super::app::{App, State};
use super::commands;
use super::dialog::Outcome;
use super::hooks::Answer;
use super::page::{Draft, Line};
use super::tools::Change;
use crate::now;
use crate::recorded::with;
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
            self.interrupted("user", "stop");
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
                self.fail(None);
                return Err(End::Failed);
            }
            Step::Limit => {
                self.fail(Some(commands::LIMIT));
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

    /// The model can't be reached, or it takes no more for now, which `limit` says.
    fn fail(&self, limit: Option<&str>) {
        let event = self.app.with(|state| {
            state.turn = None;
            let record = match limit {
                Some(limit) => {
                    let text = ("message.content.0.text", json!(limit));
                    state.session.record("failed", [text])
                }
                None => state.session.record("failed", []),
            };
            let said = &record["message"]["content"][0]["text"];
            state.show(vec![Line::new("∷ ", said.as_str().unwrap_or_default())]);
            // It asks once in a session.
            if limit.is_some() && !std::mem::replace(&mut state.limited, true) {
                state.dialogs.push_back(commands::at_limit());
            }
            let error = if limit.is_some() { "rate_limit" } else { "unknown" };
            let values = [("last_assistant_message", said.clone()), ("error", json!(error))];
            state.event("StopFailure", values)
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

fn message_id() -> String {
    format!("msg_{}", now::id())
}

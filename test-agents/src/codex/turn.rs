// SPDX-License-Identifier: Apache-2.0

//! What the agent does between a message and the end of its turn. Each turn has a thread.

use super::command;
use super::server::Server;
use super::thread::{Active, Turn};
use crate::now;
use crate::recorded::with;
use crate::script::{self, Step};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// What a turn is about.
pub enum About {
    Message(Message),
    /// Makes the conversation shorter.
    Compact,
    /// Looks at the changes in the folder.
    Review,
}

pub struct Message {
    /// The id that its sender gave it.
    pub client: Value,
    pub input: Value,
}

impl Message {
    pub fn of(params: &Value) -> Message {
        Message { client: params["clientUserMessageId"].clone(), input: params["input"].clone() }
    }

    fn text(&self) -> String {
        let parts = self.input.as_array().into_iter().flatten();
        parts.filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// What reaches a turn while it goes on.
pub enum Nudge {
    Message(Message),
    /// With the id of the request, which is answered once the turn has stopped.
    Interrupt(Value),
    Answer(Value),
    /// The command is over.
    Over,
}

/// Why a turn ends before its last step.
enum Stop {
    /// By a request with this id, or by the answer to a question of its own.
    Interrupted(Option<Value>),
    Failed,
}

/// Something in a conversation: a message, a command, a change of a file.
#[derive(Clone)]
pub struct Item {
    pub thread: String,
    pub turn: String,
    pub value: Value,
}

struct Work {
    server: Arc<Server>,
    thread: String,
    turn: String,
    nudge: Sender<Nudge>,
    inbox: Receiver<Nudge>,
    /// Messages that came in between and aren't in the conversation yet.
    waiting: VecDeque<Message>,
    /// The person's answer to the last question.
    chosen: Option<String>,
    /// What there is to say about a question that was still open when the turn was stopped.
    open: Option<Value>,
    /// The files that it changed, which it says once more at the end.
    changed: Option<Value>,
}

/// Begins a turn, or hands a message to the one that goes on. `answered` tells whoever asked for
/// it which one it is, before anything else is said.
pub fn begin(server: &Arc<Server>, thread: &str, about: About, answered: impl FnOnce(&Turn)) {
    let (nudge, inbox) = channel();
    let mut about = Some(about);
    let (turn, new) = server.with(thread, |thread| {
        if let Some(active) = &thread.active {
            if let Some(About::Message(message)) = about.take() {
                let _ = active.nudge.send(Nudge::Message(message));
            }
            return (
                Turn { items: Vec::new(), ..thread.turn(&active.turn.clone()).clone() },
                false,
            );
        }
        let turn = Turn { id: now::id(), status: "inProgress".into(), ..Turn::default() };
        thread.active =
            Some(Active { turn: turn.id.clone(), flags: Vec::new(), nudge: nudge.clone() });
        thread.turns.push(turn.clone());
        thread.touch();
        (turn, true)
    });
    answered(&Turn { started: 0, ..turn.clone() });
    let Some(about) = about.filter(|_| new) else { return };
    let work = Work {
        server: server.clone(),
        thread: thread.to_owned(),
        turn: turn.id,
        nudge,
        inbox,
        waiting: VecDeque::new(),
        chosen: None,
        open: None,
        changed: None,
    };
    std::thread::spawn(move || work.run(about));
}

/// The next message in the queue begins once nothing else goes on.
pub fn begin_queued(server: &Arc<Server>, thread: &str) {
    let next = server.with(thread, |thread| {
        (thread.active.is_none() && !thread.queue.is_empty()).then(|| thread.queue.remove(0))
    });
    if let Some(next) = next {
        server.say("thread/queue/changed", json!({ "threadId": thread }));
        begin(server, thread, About::Message(Message::of(&next)), |_| {});
    }
}

impl Work {
    fn run(mut self, about: About) {
        self.server.with(&self.thread, |thread| {
            thread.turn(&self.turn).started = now::ms();
            thread.save(&self.server.shapes);
        });
        if let About::Review = about {
            let item = self.item("enteredReviewMode");
            item.start(&self.server);
            item.complete(&self.server, []);
        }
        self.status();
        let mut turn = self.shape("notLoaded");
        if let About::Review = about {
            // The reviewer's own turn, which nothing else is said about.
            turn["id"] = json!(now::id());
        }
        self.server.say("turn/started", json!({ "threadId": self.thread, "turn": turn }));
        let stop = self.work(about).err();
        self.end(stop);
    }

    fn work(&mut self, about: About) -> Result<(), Stop> {
        match about {
            About::Message(message) => {
                self.waiting.push_back(message);
                while let Some(message) = self.waiting.pop_front() {
                    self.carry_out(message)?;
                }
            }
            About::Compact => {
                let item = self.item("contextCompaction");
                item.start(&self.server);
                // It asks the model twice, and then counts anew.
                (0..3).for_each(|_| self.used());
                item.complete(&self.server, []);
            }
            About::Review => {
                let asked = "Review the current code changes (staged, unstaged, and untracked \
                             files) and provide prioritized findings.";
                let input = json!([{ "type": "text", "text": asked, "text_elements": [] }]);
                self.hear(&Message { client: Value::Null, input });
                // The reviewer's own words begin and never end. They come again at the end.
                self.item("agentMessage").start(&self.server);
                let words = &format!("You said: {asked}");
                let item = self.item("exitedReviewMode");
                for (item, field) in [(item, "review"), (self.item("agentMessage"), "text")] {
                    let item = Item { value: with(item.value, [(field, json!(words))]), ..item };
                    item.start(&self.server);
                    item.complete(&self.server, []);
                }
            }
        }
        Ok(())
    }

    /// The steps of one message. A newer message ends them, as it does with the real one.
    fn carry_out(&mut self, message: Message) -> Result<(), Stop> {
        self.hear(&message);
        // The screen asks for a title with the person's own words in it. These are no steps.
        let (title, first) =
            self.server.with(&self.thread, |t| (t.ephemeral, t.first().to_owned()));
        let steps = if title {
            vec![Step::Say(r#"{"title":"A test"}"#.into())]
        } else {
            script::steps(&message.text(), &first)
        };
        let silent = !matches!(steps.last(), Some(Step::Say(_)));
        for step in steps {
            // The words after a wait come in the same answer of the model as the wait.
            let answered = !matches!(step, Step::Wait(_) | Step::Silent | Step::Fail | Step::Limit);
            let done = self.act(step);
            if answered {
                self.used();
            }
            done?;
            self.look()?;
            if !self.waiting.is_empty() {
                return Ok(());
            }
        }
        if silent {
            match self.chosen.take() {
                Some(chosen) => self.say(&format!("You chose: {chosen}.")),
                None => self.say("Done."),
            }
            self.used();
        }
        Ok(())
    }

    fn act(&mut self, step: Step) -> Result<(), Stop> {
        match step {
            Step::Say(words) => self.say(&words),
            Step::Run(command) => self.command(&command, false)?,
            Step::Ask(command) => self.command(&command, true)?,
            Step::Edit { path, line } => self.edit(&path, &line)?,
            // The real one changes files with a patch, and nobody recorded that.
            Step::Change { .. } => self.say("I have no tool for this."),
            Step::Long(words) => {
                for paragraph in script::long(words) {
                    self.say(&paragraph);
                    self.wait(Some(Duration::from_millis(500)))?;
                }
            }
            Step::Tool(name) => self.say(&format!("There is no {name}.")),
            Step::Question { text, choices, loud } => {
                self.question(&text, &choices)?;
                if loud {
                    self.chosen = self.chosen.take().map(|chosen| chosen.to_uppercase());
                }
            }
            Step::Plan(steps) => self.plan(&steps),
            Step::Wait(time) => self.wait(Some(time))?,
            Step::Silent => self.wait(None)?,
            Step::Big(megabytes) => {
                let item = self.command_item(&format!("print {megabytes} megabytes"));
                item.start(&self.server);
                let piece = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\n";
                let piece = piece.repeat((1 << 20) / piece.len());
                for _ in 0..megabytes {
                    item.output(&self.server, &piece);
                }
                item.over(&self.server, &piece.repeat(megabytes), 0);
            }
            Step::Fail | Step::Limit => return Err(Stop::Failed),
            Step::Die => std::process::exit(1),
            Step::Next(name, fault) => self.server.out.faults.next(&name, fault),
        }
        Ok(())
    }

    fn command(&mut self, command: &str, ask: bool) -> Result<(), Stop> {
        let mut item = self.command_item(command);
        let ask = ask
            && self.server.with(&self.thread, |thread| {
                thread.settings["approvalPolicy"] != "never"
                    && !thread.allowed.iter().any(|begin| command.starts_with(begin))
            });
        if ask {
            let quiet = [("processId", Value::Null), ("source", json!("agent"))];
            item.value = with(item.value, quiet);
        }
        item.start(&self.server);
        if ask {
            let name = "item/commandExecution/requestApproval";
            let words: Vec<&str> = command.split_whitespace().collect();
            let amendment = json!({ "execpolicy_amendment": words });
            let params = with(
                self.server.shapes.says(name),
                [
                    ("threadId", json!(self.thread)),
                    ("turnId", json!(self.turn)),
                    ("itemId", item.value["id"].clone()),
                    ("startedAtMs", item.value["startedAtMs"].clone()),
                    ("command", item.value["command"].clone()),
                    ("cwd", item.value["cwd"].clone()),
                    ("commandActions", item.value["commandActions"].clone()),
                    ("proposedExecpolicyAmendment", json!(words)),
                    ("availableDecisions.1.acceptWithExecpolicyAmendment", amendment),
                ],
            );
            let answer = self.ask(name, params, "waitingOnApproval", &item)?;
            if !self.allowed(&answer, item.clone(), command)? {
                return Ok(());
            }
            let begun = [("processId", json!(process())), ("source", json!("unifiedExecStartup"))];
            item.value = with(item.value, begun);
        }
        command::start(&self.server, item, command, self.nudge.clone());
        loop {
            match self.next(None) {
                Some(Nudge::Over) => break,
                Some(Nudge::Interrupt(id)) => return Err(Stop::Interrupted(Some(id))),
                Some(Nudge::Message(message)) => self.waiting.push_back(message),
                Some(Nudge::Answer(_)) | None => {}
            }
        }
        Ok(())
    }

    fn edit(&mut self, path: &str, line: &str) -> Result<(), Stop> {
        let ask = self.server.with(&self.thread, |thread| {
            let settings = &thread.settings;
            let free = settings["approvalPolicy"] == "never"
                || settings["sandboxPolicy"]["type"] != "readOnly"
                    && settings["approvalPolicy"] != "untrusted";
            !free
        });
        let file = self.folder().join(path);
        let text = format!("{line}\n");
        let mut item = self.item("fileChange");
        item.value =
            with(item.value, [("changes.0.path", json!(file)), ("changes.0.diff", json!(text))]);
        item.start(&self.server);
        if ask {
            let name = "item/fileChange/requestApproval";
            let params = with(
                self.server.shapes.says(name),
                [
                    ("threadId", json!(self.thread)),
                    ("turnId", json!(self.turn)),
                    ("itemId", item.value["id"].clone()),
                    ("startedAtMs", item.value["startedAtMs"].clone()),
                ],
            );
            let answer = self.ask(name, params, "waitingOnApproval", &item)?;
            if !self.allowed(&answer, item.clone(), "")? {
                return Ok(());
            }
        }
        std::fs::write(&file, text).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        item.complete(&self.server, [("status", json!("completed"))]);
        let diff = format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\nindex {:040}..{:040x}\n\
             --- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+{line}\n",
            0,
            now::ms()
        );
        let changed = with(self.about("turn/diff/updated"), [("diff", json!(diff))]);
        self.server.say("turn/diff/updated", changed.clone());
        self.changed = Some(changed);
        Ok(())
    }

    fn folder(&self) -> PathBuf {
        self.server
            .with(&self.thread, |thread| thread.settings["cwd"].as_str().unwrap_or(".").into())
    }

    fn question(&mut self, text: &str, choices: &[String]) -> Result<(), Stop> {
        let name = "item/tool/requestUserInput";
        let options: Vec<Value> =
            choices.iter().map(|label| json!({ "label": label, "description": "" })).collect();
        let item = self.item("commandExecution");
        let params = with(
            self.server.shapes.says(name),
            [
                ("threadId", json!(self.thread)),
                ("turnId", json!(self.turn)),
                ("itemId", item.value["id"].clone()),
                ("questions.0.question", json!(text)),
                ("questions.0.options", json!(options)),
            ],
        );
        let answer = self.ask(name, params, "waitingOnUserInput", &item)?;
        let answers = answer["result"]["answers"]["q1"]["answers"].as_array().cloned();
        let answers = answers.unwrap_or_default();
        self.chosen = Some(answers.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "));
        Ok(())
    }

    fn plan(&self, steps: &[String]) {
        let name = "turn/plan/updated";
        let step = |(at, step): (usize, &String)| json!({ "step": step, "status": if at == 0 { "inProgress" } else { "pending" } });
        let plan: Vec<Value> = steps.iter().enumerate().map(step).collect();
        self.server.say(name, with(self.about(name), [("plan", json!(plan))]));
    }

    /// Asks the person, and waits for the answer.
    fn ask(
        &mut self,
        name: &str,
        params: Value,
        flag: &'static str,
        item: &Item,
    ) -> Result<Value, Stop> {
        self.flags(vec![flag]);
        let id = self.server.ask(name, params, self.nudge.clone());
        let resolved = json!({ "threadId": self.thread, "requestId": id });
        loop {
            match self.next(None) {
                Some(Nudge::Answer(answer)) => {
                    self.server.say("serverRequest/resolved", resolved);
                    self.flags(Vec::new());
                    return Ok(answer);
                }
                Some(Nudge::Interrupt(request)) => {
                    if flag == "waitingOnApproval" {
                        item.clone().complete(&self.server, [("status", json!("declined"))]);
                    }
                    self.server.forget(id);
                    self.open = Some(resolved);
                    return Err(Stop::Interrupted(Some(request)));
                }
                Some(Nudge::Message(message)) => self.waiting.push_back(message),
                Some(Nudge::Over) | None => {}
            }
        }
    }

    /// Whether the person said yes. If not, the item is over, and with a cancel the turn is too.
    fn allowed(&self, answer: &Value, item: Item, command: &str) -> Result<bool, Stop> {
        let decision = &answer["result"]["decision"];
        let amendment = &decision["acceptWithExecpolicyAmendment"]["execpolicy_amendment"];
        let begin = amendment
            .as_array()
            .map(|words| words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
        if let Some(begin) = begin.or_else(|| {
            (decision == "acceptForSession" && !command.is_empty()).then(|| command.to_owned())
        }) {
            self.server.with(&self.thread, |thread| thread.allowed.push(begin));
            return Ok(true);
        }
        if decision == "accept" || decision == "acceptForSession" {
            return Ok(true);
        }
        item.complete(&self.server, [("status", json!("declined"))]);
        if decision == "cancel" { Err(Stop::Interrupted(None)) } else { Ok(false) }
    }

    /// Goes on when the time is over, or with the next message.
    fn wait(&mut self, time: Option<Duration>) -> Result<(), Stop> {
        let began = Instant::now();
        let until = time.map(|time| began + time);
        while self.waiting.is_empty() {
            match self.next(until) {
                None => break,
                Some(Nudge::Message(message)) => self.waiting.push_back(message),
                Some(Nudge::Interrupt(id)) => return Err(Stop::Interrupted(Some(id))),
                Some(Nudge::Answer(_) | Nudge::Over) => {}
            }
        }
        // The model was asked by then, and its answer is cut off here.
        if !self.waiting.is_empty() && began.elapsed() > Duration::from_millis(200) {
            self.used();
        }
        Ok(())
    }

    /// What came in the meantime.
    fn look(&mut self) -> Result<(), Stop> {
        while let Ok(nudge) = self.inbox.try_recv() {
            match nudge {
                Nudge::Message(message) => self.waiting.push_back(message),
                Nudge::Interrupt(id) => return Err(Stop::Interrupted(Some(id))),
                Nudge::Answer(_) | Nudge::Over => {}
            }
        }
        Ok(())
    }

    /// The next thing that comes, or nothing by then. `self` has a sender, so it never closes.
    fn next(&self, until: Option<Instant>) -> Option<Nudge> {
        match until {
            None => self.inbox.recv().ok(),
            Some(until) => {
                self.inbox.recv_timeout(until.saturating_duration_since(Instant::now())).ok()
            }
        }
    }

    fn hear(&self, message: &Message) {
        let mut item = self.item("userMessage");
        item.value["clientId"] = message.client.clone();
        item.value["content"] = message.input.clone();
        item.start(&self.server);
        item.complete(&self.server, []);
    }

    fn say(&self, words: &str) {
        let item = self.item("agentMessage");
        item.start(&self.server);
        for piece in words.split_inclusive(' ') {
            let name = "item/agentMessage/delta";
            let said = with(
                self.about(name),
                [("itemId", item.value["id"].clone()), ("delta", json!(piece))],
            );
            self.server.say(name, said);
        }
        item.complete(&self.server, [("text", json!(words))]);
    }

    fn end(mut self, stop: Option<Stop>) {
        let (status, error) = match &stop {
            None => ("completed", Value::Null),
            Some(Stop::Interrupted(_)) => ("interrupted", Value::Null),
            Some(Stop::Failed) => ("failed", self.server.shapes.says("error")["error"].take()),
        };
        // From here a message begins a turn of its own. One that came too late isn't lost.
        let (state, wrote, late) = self.server.with(&self.thread, |thread| {
            thread.active = None;
            let late: Vec<Nudge> = self.inbox.try_iter().collect();
            let turn = thread.turn(&self.turn);
            // There is something to read only where the agent wrote.
            let wrote = stop.is_none() && turn.items.iter().any(|i| i["type"] == "agentMessage");
            turn.status = status.into();
            turn.error = error.clone();
            turn.completed = Some(now::ms());
            thread.touch();
            if wrote {
                thread.unread.get_or_insert_with(|| self.turn.clone());
                thread.revision = now::id();
            }
            thread.save(&self.server.shapes);
            (thread.read_state(), wrote, late)
        });
        let read = |state: Value| {
            let said = json!({ "threadId": self.thread, "readState": state });
            self.server.say("thread/readState/changed", said);
        };
        match stop {
            Some(Stop::Interrupted(request)) => {
                if let Some(request) = request {
                    self.server.answer("turn/interrupt", &request, Ok(json!({})));
                }
                self.status();
            }
            Some(Stop::Failed) => {
                self.status();
                let about = with(self.about("error"), [("error", error)]);
                self.server.say("error", about);
                read(state);
            }
            None => {
                if let Some(changed) = self.changed.take() {
                    self.server.say("turn/diff/updated", changed);
                }
                if wrote {
                    read(state);
                }
                self.status();
            }
        }
        let turn = self.shape("summary");
        self.server.say("turn/completed", json!({ "threadId": self.thread, "turn": turn }));
        if let Some(resolved) = self.open {
            self.server.say("serverRequest/resolved", resolved);
        }
        for nudge in late {
            match nudge {
                Nudge::Message(message) => {
                    begin(&self.server, &self.thread, About::Message(message), |_| {});
                }
                Nudge::Interrupt(id) => {
                    self.server.answer("turn/interrupt", &id, Ok(json!({})));
                }
                Nudge::Answer(_) | Nudge::Over => {}
            }
        }
        if status == "completed" {
            begin_queued(&self.server, &self.thread);
        }
    }

    // What it says.

    fn status(&self) {
        let status = self.server.with(&self.thread, |thread| thread.status());
        let said = json!({ "threadId": self.thread, "status": status });
        self.server.say("thread/status/changed", said);
    }

    fn flags(&self, flags: Vec<&'static str>) {
        self.server.with(&self.thread, |thread| {
            if let Some(active) = &mut thread.active {
                active.flags = flags;
            }
        });
        self.status();
    }

    fn shape(&self, view: &str) -> Value {
        let shapes = &self.server.shapes;
        self.server.with(&self.thread, |thread| thread.turn(&self.turn).shape(shapes, view))
    }

    /// After each time that the model was asked.
    fn used(&self) {
        let name = "thread/tokenUsage/updated";
        self.server.say(name, self.about(name));
        let name = "account/rateLimits/updated";
        self.server.say(name, self.server.shapes.says(name));
    }

    /// A message of the server's about this turn.
    fn about(&self, name: &str) -> Value {
        with(
            self.server.shapes.says(name),
            [("threadId", json!(self.thread)), ("turnId", json!(self.turn))],
        )
    }

    /// A new item, as the real one begins it.
    fn item(&self, kind: &str) -> Item {
        let mut value = self.server.shapes.item("item/started", kind);
        value = with(
            value["item"].take(),
            [("id", json!(now::id())), ("startedAtMs", json!(now::ms()))],
        );
        Item { thread: self.thread.clone(), turn: self.turn.clone(), value }
    }

    fn command_item(&self, command: &str) -> Item {
        let cwd = self.server.with(&self.thread, |thread| thread.settings["cwd"].clone());
        let item = self.item("commandExecution");
        let value = with(
            item.value,
            [
                ("command", json!(command::shown(command))),
                ("cwd", cwd),
                ("processId", json!(process())),
                ("commandActions.0.command", json!(command)),
            ],
        );
        Item { value, ..item }
    }
}

/// Not that of a real process. The real one makes these up as well.
fn process() -> String {
    (now::ms() % 90_000 + 10_000).to_string()
}

impl Item {
    pub fn start(&self, server: &Server) {
        let said = with(
            server.shapes.says("item/started"),
            [
                ("item", self.value.clone()),
                ("threadId", json!(self.thread)),
                ("turnId", json!(self.turn)),
                ("startedAtMs", self.value["startedAtMs"].clone()),
            ],
        );
        server.say("item/started", said);
    }

    /// The end of it, with what has changed since the start.
    pub fn complete<const N: usize>(self, server: &Server, values: [(&str, Value); N]) {
        let now = json!(now::ms());
        let value = with(with(self.value, values), [("completedAtMs", now.clone())]);
        server.with(&self.thread, |thread| {
            thread.turn(&self.turn).items.push(value.clone());
            thread.touch();
            thread.save(&server.shapes);
        });
        let said = with(
            server.shapes.says("item/completed"),
            [
                ("item", value),
                ("threadId", json!(self.thread)),
                ("turnId", json!(self.turn)),
                ("completedAtMs", now),
            ],
        );
        server.say("item/completed", said);
    }
}

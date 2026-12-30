// SPDX-License-Identifier: Apache-2.0

//! Stands between the Codex screen and the app server. Everything passes as it is, but for what
//! Codex is told when a conversation opens. On the side it keeps what a main process needs to
//! join: the conversation on the screen, its running turn and the requests that wait.
//!
//! Ids are kept as the JSON that they are: `7`, `"kr-1"`.

use crate::args::Plan;
use crate::link::{Down, Thread, Up};
use crate::palette;
use crate::settings::{self, QUESTIONS};
use kr_plugin::api::Want;
use kr_plugin::stand_in::{Act, Happened, Side, StandIn, tell};
use kr_plugin::{host, random, spawn};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The requests that say something to Codex.
const SAYS: [&str; 4] = ["turn/start", "turn/steer", "thread/queue/add", "review/start"];

/// So many answered requests are remembered.
const ANSWERED: usize = 64;

/// What whoever runs the screen needs to know.
#[derive(Debug, PartialEq)]
pub enum News {
    /// The server answers.
    Ready,
    /// Start the screen again, on a new conversation or on this one.
    Restart(Option<String>),
    /// End the screen: the person quit from a phone.
    Quit,
    /// Codex can't run plainly with the same words any more. With the conversation on the screen,
    /// once there is something in it to go on with.
    Conversation(Option<String>),
}

/// A message, of which `kr` has all.
struct Message<'a> {
    number: u64,
    id: Option<String>,
    method: Option<String>,
    /// Long strings are cut here, and of long lists only the end is here.
    short: bool,
    bytes: &'a [u8],
}

impl Message<'_> {
    fn read(&self) -> Value {
        serde_json::from_slice(self.bytes).unwrap_or_default()
    }
}

/// A request of the screen's that waits until something is read for it.
struct Held {
    conn: u64,
    id: String,
    method: String,
    number: u64,
    short: bool,
    request: Value,
    /// It must not go out as it came: the folder in it isn't the conversation's.
    elsewhere: bool,
}

/// A request of the server's that nobody has answered.
struct Pending {
    request: Value,
    /// Its number, where the request here is a shortened one.
    whole: Option<u64>,
}

/// Whose request a reply answers.
enum From {
    /// Ours: whether the server is there.
    Us,
    Screen {
        conn: u64,
        id: String,
        method: String,
    },
    Main {
        conn: u64,
        id: String,
    },
    /// The old conversation that this request opens.
    Saved(Held),
    /// The configuration of the folder that this request opens a conversation in.
    Config(Held),
}

pub struct Relay {
    /// The connection of the screen, and that of the main process.
    screen: Option<u64>,
    main: Option<u64>,
    /// The main process has had its `Hello`.
    greeted: bool,
    /// Requests that are with the server, by the id that it knows.
    waiting: HashMap<String, From>,
    next: u64,
    /// The server's answer to `initialize`, once the screen has asked. A second screen gets it
    /// again, because the server takes it only once.
    initialized: Option<Value>,
    /// The server has heard `initialized`. A second screen says it again.
    introduced: bool,
    thread: Option<Thread>,
    /// Others that the screen has opened and can go back to without asking for them again.
    others: Vec<Thread>,
    /// The question tool is on because we turned it on.
    our_questions: bool,
    /// Conversations with a review going.
    reviews: HashSet<String>,
    /// The turn that runs in each conversation. A screen that opens one again is not told.
    turns: HashMap<String, String>,
    /// The server's requests that nobody has answered, by id.
    pending: BTreeMap<String, Pending>,
    /// Requests that have their answer, the last ones.
    answered: Vec<String>,
    instance: String,
    /// The server's own folder.
    folder: String,
    /// `kr` knows that plain Codex can't take our place any more.
    no_way_back: bool,
    /// The person's options, for a new conversation and for an old one.
    options: Vec<String>,
    kept: Vec<String>,
    /// What there is to go on with.
    conversation: Option<String>,
    /// The person chose no folder, so a conversation that was saved with another one keeps it.
    keep_saved_folder: bool,
    news: Vec<News>,
}

impl Relay {
    pub fn new(about: &StandIn, plan: &Plan, keep_saved_folder: bool) -> Relay {
        Relay {
            screen: None,
            main: None,
            greeted: false,
            waiting: HashMap::new(),
            next: 0,
            initialized: None,
            introduced: false,
            thread: None,
            others: Vec::new(),
            our_questions: false,
            reviews: HashSet::new(),
            turns: HashMap::new(),
            pending: BTreeMap::new(),
            answered: Vec::new(),
            instance: random::hex(8),
            folder: about.folder.clone(),
            no_way_back: false,
            options: plan.options.clone(),
            kept: plan.kept.clone(),
            conversation: None,
            keep_saved_folder,
            news: Vec::new(),
        }
    }

    /// Asks the server for something small. A request before `initialize` is refused, and that is
    /// enough to know that it is there.
    pub fn knock(&mut self) {
        let id = self.expect(From::Us);
        self.ask_server(&json!({ "id": id, "method": "thread/loaded/list", "params": {} }));
    }

    /// Takes in what happened, and gives what follows for the screen as a program.
    pub fn happened(&mut self, happened: Happened, tail: &[u8]) -> Vec<News> {
        match happened {
            Happened::Connected { conn, .. } => self.screen = Some(conn),
            Happened::Disconnected => self.screen = None,
            Happened::Joined { conn } => {
                self.main = Some(conn);
                self.greeted = false;
                self.greet();
            }
            Happened::Left => self.main = None,
            Happened::Told => self.main_said(tail),
            Happened::Message { from, of, message: number, id, method, short, .. } => {
                let message = Message { number, id, method, short, bytes: tail };
                match from {
                    // The one before it has nothing to say any more: this one has begun anew, and
                    // the numbers of its requests too.
                    Side::Screen if self.screen != Some(of) => {}
                    Side::Screen => self.screen_said(of, &message),
                    Side::Server => self.server_said(&message),
                    Side::Main => {}
                }
            }
            _ => {}
        }
        std::mem::take(&mut self.news)
    }

    fn screen_said(&mut self, conn: u64, message: &Message) {
        let Some(method) = &message.method else {
            // The person answered a request of the server's.
            let Some(id) = &message.id else { return };
            if self.answered.contains(id) {
                return; // a phone was sooner, and the server has its answer
            }
            if self.pending.contains_key(id) {
                self.has_answer(id.clone());
                let result = message.read()["result"].take();
                self.tell(&Up::Answered { id: json(id), here: true, result });
            }
            return pass(message, Side::Server, None);
        };
        let Some(id) = &message.id else {
            if method != "initialized" {
                pass(message, Side::Server, None);
            } else if !std::mem::replace(&mut self.introduced, true) {
                pass(message, Side::Server, None);
                self.greet();
            }
            return;
        };
        let held = || Held {
            conn,
            id: id.clone(),
            method: method.clone(),
            number: message.number,
            short: message.short,
            request: message.read(),
            elsewhere: false,
        };
        self.says(method);
        match method.as_str() {
            "initialize" => {
                if let Some(result) = &self.initialized {
                    let reply = json!({ "id": json(id), "result": result });
                    return show(conn, &reply);
                }
            }
            // What we add depends on the configuration of the folder that it is opened in, and
            // an old conversation has a folder of its own.
            "thread/start" => return self.read_config(held(), None),
            "thread/resume" | "thread/fork" => {
                let held = held();
                let params = json!({ "threadId": held.request["params"]["threadId"] });
                let id = self.expect(From::Saved(held));
                let read = json!({ "id": id, "method": "thread/read", "params": params });
                return self.ask_server(&read);
            }
            "thread/unsubscribe" => {
                let request = message.read();
                let left = request["params"]["threadId"].as_str();
                self.others.retain(|thread| Some(thread.id.as_str()) != left);
                if left.is_some() && left == self.thread.as_ref().map(|thread| thread.id.as_str()) {
                    self.thread = None;
                    self.tell(&Up::Thread { thread: None });
                }
            }
            // The screen changes between conversations that it has open without saying so. What
            // the person does there does say so.
            "turn/start"
            | "turn/steer"
            | "turn/interrupt"
            | "thread/settings/update"
            | "thread/queue/add"
            | "review/start"
            | "thread/compact/start"
                if !self.others.is_empty() =>
            {
                self.went_back(&message.read()["params"]["threadId"]);
            }
            _ => {}
        }
        let (id, method) = (id.clone(), method.clone());
        self.forward(message.number, From::Screen { conn, id, method });
    }

    fn read_config(&mut self, held: Held, saved: Option<&str>) {
        let asked = held.request["params"]["cwd"].as_str().or(saved);
        let folder = asked.unwrap_or(&self.folder).to_owned();
        let params = json!({ "cwd": folder, "includeLayers": false });
        let id = self.expect(From::Config(held));
        self.ask_server(&json!({ "id": id, "method": "config/read", "params": params }));
    }

    /// The screen is on one that it had open before.
    fn went_back(&mut self, id: &Value) {
        let Some(at) = self.others.iter().position(|thread| *id == thread.id.as_str()) else {
            return;
        };
        self.conversation(id.as_str().map(str::to_owned));
        let mut back = self.others.remove(at);
        back.turn = self.turns.get(&back.id).cloned();
        self.others.extend(self.thread.replace(back));
        self.tell(&Up::Thread { thread: self.thread.clone() });
    }

    /// Passes a request on to the server under an id of our own.
    fn forward(&mut self, message: u64, from: From) {
        let id = Some(self.expect(from).to_string());
        tell(Act::Pass { message, to: Side::Server, conn: None, id, around: None }, &[]);
    }

    /// The same for one that waited here. `kr` may not have it any more, and then the screen gets an
    /// answer all the same.
    fn forward_late(&mut self, message: u64, conn: u64, id: String, method: String) {
        let error = json!({ "code": -32000, "message": "KalaReach lost this request. Try again." });
        let sorry = json!({ "id": json(&id), "error": error });
        let ours = Some(self.expect(From::Screen { conn, id, method }).to_string());
        let pass = Act::Pass { message, to: Side::Server, conn: None, id: ours, around: None };
        let passed = host::ask(Want::StandIn(pass), &[]);
        spawn(async move {
            if passed.await.is_err() {
                show(conn, &sorry);
            }
        });
    }

    fn expect(&mut self, from: From) -> Value {
        self.next += 1;
        let id = Value::String(format!("kr-{}", self.next));
        self.waiting.insert(id.to_string(), from);
        id
    }

    fn ask_server(&self, request: &Value) {
        tell(Act::Send { to: Side::Server, conn: None }, request.to_string().as_bytes());
    }

    fn server_said(&mut self, message: &Message) {
        let Some(method) = &message.method else { return self.server_replied(message) };
        let mut new = None;
        match &message.id {
            // Only what waits for a person: the server says when such a request is done.
            Some(id) if persons(method) => {
                let mut request = message.read();
                // Outside plan mode the screen gives up on a question after two minutes, and ours
                // may be answered from a phone much later.
                if method == "item/tool/requestUserInput" && self.our_questions && !message.short {
                    request["params"]["isBlocking"] = true.into();
                    new = Some(request.clone());
                }
                let whole = message.short.then_some(message.number);
                self.pending.insert(id.clone(), Pending { request, whole });
            }
            Some(_) => {}
            // Most of them are pieces of an answer, which nobody has to read here.
            None if noticed(method) => self.notice(method, &message.read()["params"]),
            None => {}
        }
        if let Some(new) = new {
            if let Some(conn) = self.screen {
                show(conn, &new);
            }
            return self.tell(&Up::Server { message: new });
        }
        pass(message, Side::Screen, self.screen);
        if let Some(conn) = self.main.filter(|_| self.greeted) {
            // As `Up::Server`, whatever its size.
            around(message, conn, None, "server");
        }
    }

    fn server_replied(&mut self, message: &Message) {
        let Some(from) = message.id.as_ref().and_then(|id| self.waiting.remove(id)) else {
            return;
        };
        // A screen that has gone, or is about to, asked for this. Another one has its place, and must
        // not get into that one's conversation.
        if let From::Saved(Held { conn, .. }) | From::Config(Held { conn, .. }) = &from
            && self.screen != Some(*conn)
        {
            return;
        }
        match from {
            From::Us => self.news.push(News::Ready),
            From::Saved(mut held) => {
                let read = message.read();
                let saved = read["result"]["thread"]["cwd"].as_str();
                // The screen names the folder that it was started in. That was our doing and not
                // the person's, so the conversation keeps the folder that it was saved with.
                let asked = held.request["params"]["cwd"].as_str();
                let elsewhere = asked.zip(saved).is_some_and(|(asked, saved)| asked != saved);
                if self.keep_saved_folder
                    && elsewhere
                    && let Some(params) = held.request["params"].as_object_mut()
                {
                    params.remove("cwd");
                    held.elsewhere = true;
                }
                self.read_config(held, saved);
            }
            From::Config(held) => {
                let read = message.read()["result"].take();
                self.our_questions = read["config"]["features"][QUESTIONS].is_null();
                let Held { conn, id, method, number, short, mut request, elsewhere } = held;
                if short && elsewhere {
                    // It would go on in the wrong folder. A Codex that starts takes this for its
                    // end, and then the plain one opens it.
                    let text = "KalaReach can't open this conversation in its own folder.";
                    let error = json!({ "code": -32000, "message": text });
                    return show(conn, &json!({ "id": json(&id), "error": error }));
                }
                if short {
                    return self.forward_late(number, conn, id, method);
                }
                let from = From::Screen { conn, id, method };
                settings::adjust(&mut request["params"], &read, message.short);
                request["id"] = self.expect(from);
                self.ask_server(&request);
            }
            From::Main { conn, id } => around(message, conn, Some(id), "reply"),
            From::Screen { conn, id, method } => {
                // The server takes this one once, whichever screen it was from.
                if method == "initialize" {
                    let result = message.read()["result"].take();
                    self.initialized = Some(result).filter(Value::is_object);
                }
                if self.screen != Some(conn) {
                    return;
                }
                match method.as_str() {
                    "thread/start" | "thread/resume" | "thread/fork" => {
                        // All but a new one have something in them to go on with.
                        self.opened(&message.read()["result"], method != "thread/start");
                    }
                    _ => {}
                }
                let (to, conn, id) = (Side::Screen, Some(conn), Some(id));
                tell(Act::Pass { message: message.number, to, conn, id, around: None }, &[]);
            }
        }
    }

    /// The screen has a conversation in front now.
    fn opened(&mut self, result: &Value, resumed: bool) {
        let thread = &result["thread"];
        // Side questions, helpers and the like are conversations of their own that come and go.
        let (Some(id), false) =
            (thread["id"].as_str(), thread["ephemeral"].as_bool() == Some(true))
        else {
            return;
        };
        if !thread["parentThreadId"].is_null() {
            return;
        }
        let turn = thread["turns"]
            .as_array()
            .and_then(|turns| turns.last())
            .filter(|turn| turn["status"] == "inProgress")
            .and_then(|turn| turn["id"].as_str())
            .map(str::to_owned)
            .or_else(|| self.turns.get(id).cloned());
        let mut settings = result.as_object().cloned().unwrap_or_default();
        settings.remove("thread");
        settings.insert("name".into(), thread["name"].clone());
        let before =
            self.thread.replace(Thread { id: id.to_owned(), turn, settings: settings.into() });
        self.others.extend(before);
        self.others.retain(|thread| thread.id != id);
        self.conversation(resumed.then(|| id.to_owned()));
        self.tell(&Up::Thread { thread: self.thread.clone() });
    }

    /// Before the first words go to the server, `kr` has to know. Plain Codex would say them again.
    fn says(&mut self, method: &str) {
        if !self.no_way_back && SAYS.contains(&method) {
            self.conversation(None);
        }
    }

    /// The screen can say the person's words from now on, so `kr` has to know that first.
    fn conversation(&mut self, id: Option<String>) {
        self.no_way_back = true;
        self.conversation.clone_from(&id);
        self.say_how_to_go_on();
        self.news.push(News::Conversation(id));
    }

    /// Should we fail, plain Codex goes on with the conversation, and with the permissions that it
    /// has at that moment.
    fn say_how_to_go_on(&self) {
        let id = self.conversation.as_deref();
        let now = self.thread.as_ref().map(|thread| palette::permission_words(&thread.settings));
        let now = now.unwrap_or_default();
        let options = if id.is_none() && now.is_empty() { &self.options } else { &self.kept };
        let mut args = [options.clone(), now].concat();
        args.extend(id.into_iter().flat_map(|id| ["resume".to_owned(), id.to_owned()]));
        tell(Act::Later { text: id.map(go_on_later), args: Some(args) }, &[]);
    }

    /// Keeps up with the conversation on the screen.
    fn notice(&mut self, method: &str, params: &Value) {
        if method == "serverRequest/resolved" {
            let key = params["requestId"].to_string();
            self.pending.remove(&key);
            // The screen may answer before it has read this.
            self.has_answer(key);
            return;
        }
        let id = params["threadId"].as_str();
        let mut method = method;
        let mut turn = params["turn"]["id"].as_str();
        // A review's turn is announced by its first item only, and the reviewer's turn inside it
        // is not one of the conversation's.
        match (method, id) {
            ("item/started", Some(id)) if params["item"]["type"] == "enteredReviewMode" => {
                self.reviews.insert(id.to_owned());
                (method, turn) = ("turn/started", params["turnId"].as_str());
            }
            ("turn/started", Some(id)) if self.reviews.contains(id) => return,
            ("turn/completed", Some(id)) => {
                self.reviews.remove(id);
            }
            _ => {}
        }
        match (method, id, turn) {
            ("turn/started", Some(id), Some(turn)) => {
                self.turns.insert(id.to_owned(), turn.to_owned());
            }
            // The end of a turn may come after the next one has started.
            ("turn/completed", Some(id), Some(turn))
                if self.turns.get(id).is_some_and(|now| now == turn) =>
            {
                self.turns.remove(id);
            }
            _ => {}
        }
        if method == "thread/settings/updated"
            && let Some(new) = params["threadSettings"].as_object()
        {
            let all = self.thread.iter_mut().chain(&mut self.others);
            for thread in all.filter(|thread| id == Some(thread.id.as_str())) {
                for (key, value) in new {
                    thread.settings[key] = value.clone();
                }
            }
            if self.no_way_back {
                self.say_how_to_go_on();
            }
        }
        let Some(thread) = &mut self.thread else { return };
        if id != Some(&thread.id) {
            return;
        }
        match method {
            "turn/started" => {
                thread.turn = turn.map(str::to_owned);
                let id = thread.id.clone();
                self.conversation(Some(id));
            }
            "turn/completed" if thread.turn.as_deref() == turn => thread.turn = None,
            _ => {}
        }
    }

    /// The server gives each request an id of its own, and takes one answer to it.
    fn has_answer(&mut self, id: String) {
        if !self.answered.contains(&id) {
            self.answered.push(id);
        }
        // Those that still wait stay, or they would be offered to a phone again.
        if self.answered.len() > ANSWERED {
            let old = self.answered.iter().position(|id| !self.pending.contains_key(id));
            old.map(|old| self.answered.remove(old));
        }
    }

    fn main_said(&mut self, line: &[u8]) {
        let Some(conn) = self.main else { return };
        match serde_json::from_slice::<Down>(line) {
            Ok(Down::Call { mut message }) => {
                let id = message["id"].take();
                if self.initialized.is_none() {
                    let error = json!({ "message": "Codex is still starting." });
                    return self.tell(&Up::Reply { message: json!({ "id": id, "error": error }) });
                }
                self.says(message["method"].as_str().unwrap_or_default());
                message["id"] = self.expect(From::Main { conn, id: id.to_string() });
                self.ask_server(&message);
            }
            Ok(Down::Answer { id, result }) => {
                // Never an error and never twice: the server takes the first reply to a request,
                // and an error would end it for the screen too.
                let key = id.to_string();
                if self.pending.contains_key(&key) && !self.answered.contains(&key) {
                    self.has_answer(key);
                    self.ask_server(&json!({ "id": id, "result": result }));
                    self.tell(&Up::Answered { id, here: false, result });
                }
            }
            Ok(Down::Restart { resume }) => {
                self.screen = None;
                // A main process that comes only now mustn't take the one that is left for the one
                // on the screen, and send there what was meant for the next.
                if self.thread.as_ref().map(|thread| &thread.id) != resume.as_ref() {
                    self.thread = None;
                }
                self.news.push(News::Restart(resume));
            }
            Ok(Down::Quit) => self.news.push(News::Quit),
            Ok(Down::Unknown) | Err(_) => {}
        }
    }

    fn greet(&mut self) {
        if self.initialized.is_none() || self.greeted || self.main.is_none() {
            return;
        }
        self.greeted = true;
        let open = self.pending.iter().filter(|(key, _)| !self.answered.contains(key));
        let (mut pending, mut whole) = (Vec::new(), Vec::new());
        for (id, one) in open {
            // One that isn't whole here follows by itself, and is named so that it is known to wait.
            pending.push(match one.whole {
                Some(_) => json!({ "id": json(id) }),
                None => one.request.clone(),
            });
            whole.extend(one.whole.map(|number| (number, one.request.clone())));
        }
        let (instance, thread) = (self.instance.clone(), self.thread.clone());
        self.tell(&Up::Hello { instance, thread, pending, quits: true });
        for (number, request) in whole {
            self.tell_whole(number, &request);
        }
    }

    /// Passes a request of the server's on once more. If `kr` doesn't have it any more, only the
    /// terminal can answer it: nobody allows what they can't see whole. A main process of before the
    /// plugins would offer that, whatever we say of the rest. A question with this id has no answer
    /// on a phone in any version, and its words are shown.
    fn tell_whole(&self, message: u64, request: &Value) {
        let Some(conn) = self.main else { return };
        let around = Some(around_as("server"));
        let pass = Act::Pass { message, to: Side::Main, conn: Some(conn), id: None, around };
        let passed = host::ask(Want::StandIn(pass), &[]);
        let question =
            json!({ "id": "mcp_tool_call_approval", "question": "Codex asks something long." });
        let params = json!({ "threadId": request["params"]["threadId"], "questions": [question] });
        let method = "item/tool/requestUserInput";
        let message = json!({ "id": request["id"], "method": method, "params": params });
        spawn(async move {
            if passed.await.is_err() {
                let line = serde_json::to_vec(&Up::Server { message });
                tell(Act::Send { to: Side::Main, conn: Some(conn) }, &line.unwrap_or_default());
            }
        });
    }

    fn tell(&self, what: &Up) {
        let Some(conn) = self.main else { return };
        // Nothing before the hello, which has all that came before it.
        if !self.greeted && !matches!(what, Up::Reply { .. }) {
            return;
        }
        if let Ok(line) = serde_json::to_vec(what) {
            tell(Act::Send { to: Side::Main, conn: Some(conn) }, &line);
        }
    }
}

/// The screen's own last words name our socket, which is gone by then.
pub fn go_on_later(conversation: &str) -> String {
    format!("To go on with this conversation later, run: codex resume {conversation}")
}

fn json(id: &str) -> Value {
    serde_json::from_str(id).unwrap_or_default()
}

fn show(conn: u64, message: &Value) {
    tell(Act::Send { to: Side::Screen, conn: Some(conn) }, message.to_string().as_bytes());
}

/// Passes a message on as it is.
fn pass(message: &Message, to: Side, conn: Option<u64>) {
    if to == Side::Screen && conn.is_none() {
        return;
    }
    tell(Act::Pass { message: message.number, to, conn, id: None, around: None }, &[]);
}

/// Passes one on to the main process, as the line of this kind that it is there.
fn around(message: &Message, conn: u64, id: Option<String>, kind: &str) {
    let around = Some(around_as(kind));
    let (message, to, conn) = (message.number, Side::Main, Some(conn));
    tell(Act::Pass { message, to, conn, id, around }, &[]);
}

fn around_as(kind: &str) -> (String, String) {
    (format!(r#"{{"kind":"{kind}","message":"#), "}".to_owned())
}

/// Whether a request of the server's waits for a person. The server says when one of these is
/// done, and not so for its others.
fn persons(method: &str) -> bool {
    matches!(
        method,
        "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/permissions/requestApproval"
            | "item/tool/requestUserInput"
            | "mcpServer/elicitation/request"
    )
}

/// What [`Relay::notice`] looks at.
fn noticed(method: &str) -> bool {
    matches!(
        method,
        "serverRequest/resolved"
            | "item/started"
            | "turn/started"
            | "turn/completed"
            | "thread/settings/updated"
    )
}

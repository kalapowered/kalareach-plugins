// SPDX-License-Identifier: Apache-2.0

//! `codex --remote unix://<socket>`: the screen, which asks the server and shows what it says.

mod picture;
mod wire;

use crate::now;
use crate::recorded::{Recorded, with};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use picture::Picture;
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::process::ExitCode;
use std::time::Duration;
use wire::Wire;

/// What the person typed after `codex`.
struct Words {
    socket: String,
    folder: String,
    /// The conversation to go on with. Without an id it is the last one.
    resume: Option<Option<String>>,
    first: String,
}

/// The screen is over, with an error or without.
type End = Result<(), String>;

struct Screen {
    wire: Wire,
    /// What the real screen asked.
    recorded: Recorded,
    folder: String,
    thread: String,
    turn: Option<String>,
    ask: Option<Ask>,
    /// The conversation in which the title is made. It ends once the title is there.
    title: Option<String>,
    named: bool,
    picture: Picture,
}

/// A question of the agent's, and what each key answers.
struct Ask {
    id: Value,
    answers: Vec<(Vec<KeyCode>, Value)>,
}

pub fn run(args: &[String]) -> ExitCode {
    let words = Words::read(args);
    let mut screen = match Screen::open(&words) {
        Ok(screen) => screen,
        Err(why) => {
            eprintln!("Error: {why}");
            return ExitCode::FAILURE;
        }
    };
    let end = screen.show(&words.first);
    screen.picture.close();
    match end {
        Ok(()) => {
            println!("Disconnected. No turn is running.\nTo reconnect, run:");
            println!("  codex --remote {} resume {}", words.socket, screen.thread);
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("Error: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Without KalaReach there is nothing to test, so this only stands there until the person quits.
pub fn plain(args: &[String]) {
    let words = format!("This is plain codex: {}", args.join(" "));
    if !std::io::stdin().is_terminal() {
        return println!("{words}");
    }
    let mut picture = Picture::default();
    picture.clear(&words);
    picture.open();
    while !matches!(picture.typed.as_str(), "/quit" | "/exit") {
        picture.draw(false);
        match event::read() {
            Ok(Event::Key(KeyEvent { code: KeyCode::Char('u'), modifiers, .. }))
                if modifiers.contains(KeyModifiers::CONTROL) =>
            {
                picture.typed.clear();
            }
            Ok(Event::Key(KeyEvent { code: KeyCode::Char(letter), kind, .. }))
                if kind != KeyEventKind::Release =>
            {
                picture.typed.push(letter);
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    picture.close();
}

impl Words {
    fn read(args: &[String]) -> Words {
        let here = std::env::current_dir().unwrap_or_default();
        let mut words = Words {
            socket: String::new(),
            folder: here.to_string_lossy().into_owned(),
            resume: None,
            first: String::new(),
        };
        let mut plain = Vec::new();
        let mut args = args.iter();
        while let Some(word) = args.next() {
            match word.as_str() {
                "--remote" => words.socket = args.next().cloned().unwrap_or_default(),
                "-C" | "--cd" => words.folder = args.next().cloned().unwrap_or_default(),
                "-c" | "--config" | "-m" | "--model" | "-s" | "--sandbox" | "-a"
                | "--ask-for-approval" | "-p" | "--profile" | "--enable" | "--disable" => {
                    args.next();
                }
                option if option.starts_with('-') => {}
                _ => plain.push(word.clone()),
            }
        }
        if plain.first().is_some_and(|word| word == "resume") {
            plain.remove(0);
            words.resume = Some((!plain.is_empty()).then(|| plain.remove(0)));
        }
        words.first = plain.join(" ");
        words
    }
}

impl Screen {
    /// Everything up to an open conversation. The terminal is left as it is until then.
    fn open(words: &Words) -> Result<Screen, String> {
        let recorded = Recorded::read(&[
            include_str!("../../recordings/codex/screen-open.jsonl"),
            include_str!("../../recordings/codex/screen-talk.jsonl"),
            include_str!("../../recordings/codex/screen-resumed.jsonl"),
            include_str!("../../recordings/codex/screen-quit.jsonl"),
            include_str!("../../recordings/codex/interrupt.jsonl"),
            include_str!("../../recordings/codex/steer.jsonl"),
        ]);
        let mut wire = Wire::connect(&words.socket)?;
        wire.ask("initialize", recorded.asks("initialize"))
            .map_err(|why| format!("remote app server at `{}` {why}", words.socket))?;
        wire.tell("initialized");
        let mut screen = Screen {
            wire,
            recorded,
            folder: words.folder.clone(),
            thread: String::new(),
            turn: None,
            ask: None,
            title: None,
            named: false,
            picture: Picture::default(),
        };
        screen.ask("account/read", |params| params)?;
        let folder = json!(words.folder);
        screen.ask("config/read", |params| with(params, [("cwd", folder)]))?;
        screen.ask("model/list", |params| params)?;
        match &words.resume {
            Some(Some(id)) => screen.resume(id)?,
            Some(None) => {
                let params = json!({ "cwd": words.folder, "limit": 1 });
                let last = screen.wire.ask("thread/list", params)?;
                match last["data"][0]["id"].as_str() {
                    Some(id) => screen.resume(id)?,
                    None => screen.start()?,
                }
            }
            None => screen.start()?,
        }
        Ok(screen)
    }

    /// A request as the real screen asked it, with other values, and the answer to it.
    fn ask(&mut self, name: &str, change: impl FnOnce(Value) -> Value) -> Result<Value, String> {
        let params = change(self.recorded.asks(name));
        self.wire.ask(name, params)
    }

    fn start(&mut self) -> End {
        let folder = json!(self.folder);
        let opened = self.ask("thread/start", |params| with(params, [("cwd", folder)]))?;
        self.enter(&opened, false);
        Ok(())
    }

    fn resume(&mut self, id: &str) -> End {
        let (thread, folder) = (json!(id), json!(self.folder));
        self.ask("thread/read", |params| with(params, [("threadId", thread.clone())]))?;
        let opened = self.ask("thread/resume", |params| {
            with(params, [("threadId", thread.clone()), ("cwd", folder)])
        })?;
        self.enter(&opened, true);
        let at = opened["itemsBackwardsCursor"].clone();
        let items = self.ask("thread/items/list", |params| {
            with(params, [("threadId", thread), ("cursor", at)])
        })?;
        for entry in items["data"].as_array().into_iter().flatten().rev() {
            self.picture.item(&entry["item"]);
        }
        Ok(())
    }

    fn enter(&mut self, opened: &Value, named: bool) {
        self.thread = opened["thread"]["id"].as_str().unwrap_or_default().to_owned();
        self.turn = None;
        self.ask = None;
        self.named = named;
        self.picture.clear(&self.folder);
    }

    /// The terminal is its own from here on, until the person quits.
    fn show(&mut self, first: &str) -> End {
        self.picture.open();
        if !first.is_empty() {
            self.say(first)?;
        }
        loop {
            // This also waits a little, so that the loop doesn't spin.
            while let Some(message) = self.wire.next()? {
                self.hear(&message)?;
            }
            while event::poll(Duration::ZERO).unwrap_or(false) {
                match event::read() {
                    Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                        if self.key(key)? {
                            return Ok(());
                        }
                    }
                    Ok(Event::Paste(text)) => self.picture.typed.push_str(&text),
                    Ok(_) => {}
                    Err(why) => return Err(why.to_string()),
                }
            }
            self.picture.draw(self.turn.is_some());
        }
    }

    /// Whether the person quits with this key.
    fn key(&mut self, key: KeyEvent) -> Result<bool, String> {
        if let Some(ask) = &self.ask {
            let found = ask.answers.iter().find(|(keys, _)| keys.contains(&key.code));
            if let Some((_, answer)) = found {
                self.wire.answer(&ask.id, answer);
                self.closed();
            }
            return Ok(false);
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('u') if control => self.picture.typed.clear(),
            KeyCode::Char('c') if control && self.picture.typed.is_empty() => {
                if self.turn.is_none() {
                    return Ok(true);
                }
                self.interrupt();
            }
            KeyCode::Char('c') if control => self.picture.typed.clear(),
            KeyCode::Char(letter) if !control => self.picture.typed.push(letter),
            KeyCode::Backspace => {
                self.picture.typed.pop();
            }
            KeyCode::Esc => self.interrupt(),
            KeyCode::Enter => {
                let text = std::mem::take(&mut self.picture.typed);
                match text.trim() {
                    "" => {}
                    "/quit" | "/exit" => {
                        let thread = json!(self.thread);
                        self.ask("thread/unsubscribe", |p| with(p, [("threadId", thread)]))?;
                        return Ok(true);
                    }
                    "/new" => self.start()?,
                    "/compact" => {
                        let params = json!({ "threadId": self.thread });
                        self.wire.ask("thread/compact/start", params)?;
                    }
                    text => self.say(text)?,
                }
            }
            _ => {}
        }
        Ok(false)
    }

    /// While the agent works, words reach it in between.
    fn say(&mut self, text: &str) -> End {
        let input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
        let (thread, id) = (json!(self.thread), json!(now::id()));
        if let Some(turn) = &self.turn {
            let turn = json!(turn);
            self.ask("turn/steer", |params| {
                let about = [
                    ("threadId", thread),
                    ("expectedTurnId", turn),
                    ("clientUserMessageId", id),
                    ("input", input),
                ];
                with(params, about)
            })?;
            return Ok(());
        }
        let begun = self.ask("turn/start", |params| {
            with(params, [("threadId", thread), ("clientUserMessageId", id), ("input", input)])
        })?;
        self.turn = begun["turn"]["id"].as_str().map(str::to_owned);
        if !std::mem::replace(&mut self.named, true) {
            self.begin_title()?;
        }
        Ok(())
    }

    /// As the real one does after the first message, in a conversation that nobody is to see.
    fn begin_title(&mut self) -> End {
        let folder = json!(self.folder);
        let opened = self.ask("thread/start", |params| {
            let about = [
                ("cwd", folder),
                ("ephemeral", json!(true)),
                ("threadSource", json!("thread_title")),
                ("dynamicTools", json!([])),
            ];
            with(params, about)
        })?;
        let thread = opened["thread"]["id"].clone();
        self.title = thread.as_str().map(str::to_owned);
        let text = "Generate a concise, single-line task title of at most 36 characters.";
        let input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
        self.ask("turn/start", |params| {
            let about =
                [("threadId", thread), ("clientUserMessageId", Value::Null), ("input", input)];
            with(params, about)
        })?;
        Ok(())
    }

    fn end_title(&mut self, turn: &Value) -> End {
        let made = turn["items"][0]["text"].as_str().unwrap_or_default();
        let made: Value = serde_json::from_str(made).unwrap_or_default();
        let (thread, gone) = (json!(self.thread), json!(self.title.take()));
        self.ask("thread/unsubscribe", |params| with(params, [("threadId", gone)]))?;
        let name = made["title"].as_str().unwrap_or("A test").to_owned();
        self.ask("thread/name/set", |params| {
            with(params, [("threadId", thread), ("name", json!(name))])
        })?;
        Ok(())
    }

    fn interrupt(&mut self) {
        if let Some(turn) = &self.turn {
            let about = [("threadId", json!(self.thread)), ("turnId", json!(turn))];
            // The turn may have ended by itself in the meantime.
            let _ = self.ask("turn/interrupt", |params| with(params, about));
        }
    }

    /// The question is answered, here or elsewhere.
    fn closed(&mut self) {
        self.ask = None;
        self.picture.ask.clear();
    }

    fn hear(&mut self, message: &Value) -> End {
        let params = &message["params"];
        let name = message["method"].as_str().unwrap_or_default();
        if params["threadId"] != self.thread.as_str() {
            let title =
                params["threadId"].as_str().is_some_and(|id| self.title.as_deref() == Some(id));
            if title && name == "turn/completed" {
                return self.end_title(&params["turn"]);
            }
            return Ok(());
        }
        match name {
            "turn/started" => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
            }
            "turn/completed" => {
                self.turn = None;
                self.closed();
                if params["turn"]["status"] != "completed" {
                    let status = params["turn"]["status"].as_str().unwrap_or_default();
                    self.picture.note(&format!("The turn was {status}."));
                }
            }
            "item/agentMessage/delta" => {
                self.picture.writes(params["delta"].as_str().unwrap_or_default());
            }
            "item/completed" => self.picture.item(&params["item"]),
            "item/commandExecution/requestApproval" => {
                let command = params["commandActions"][0]["command"].as_str().unwrap_or_default();
                let question = "Would you like to run the following command?";
                self.permission(message, question, &format!("$ {command}"));
            }
            "item/fileChange/requestApproval" => {
                let question = "Would you like to make the following edits?";
                self.permission(message, question, "");
            }
            "item/tool/requestUserInput" => self.question(message),
            "serverRequest/resolved"
                if self.ask.as_ref().is_some_and(|ask| ask.id == params["requestId"]) =>
            {
                self.closed();
            }
            _ => {}
        }
        Ok(())
    }

    fn permission(&mut self, message: &Value, question: &str, about: &str) {
        let amendment = message["params"]["availableDecisions"][1].clone();
        let yes = vec![KeyCode::Char('y'), KeyCode::Char('1'), KeyCode::Enter];
        let no = vec![KeyCode::Esc, KeyCode::Char('3')];
        let mut answers =
            vec![(yes, json!({ "decision": "accept" })), (no, json!({ "decision": "cancel" }))];
        let mut lines = vec![question.to_owned(), about.to_owned(), "› 1. Yes, proceed (y)".into()];
        if amendment.is_object() {
            let always = vec![KeyCode::Char('p'), KeyCode::Char('2')];
            answers.push((always, json!({ "decision": amendment })));
            lines.push("  2. Yes, and don't ask again for commands like this (p)".into());
        }
        lines.push("  3. No, and tell Codex what to do differently (esc)".into());
        lines.push("Press enter to confirm or esc to cancel".into());
        self.picture.ask = lines;
        self.ask = Some(Ask { id: message["id"].clone(), answers });
    }

    fn question(&mut self, message: &Value) {
        let question = &message["params"]["questions"][0];
        let name = question["id"].as_str().unwrap_or_default();
        let mut lines = vec![question["question"].as_str().unwrap_or_default().to_owned()];
        let mut answers = Vec::new();
        let choices = question["options"].as_array().into_iter().flatten();
        for (choice, key) in choices.zip('1'..='9') {
            let label = choice["label"].as_str().unwrap_or_default();
            lines.push(format!("{} {key}. {label}", if key == '1' { "›" } else { " " }));
            let mut keys = vec![KeyCode::Char(key)];
            keys.extend((key == '1').then_some(KeyCode::Enter));
            answers.push((keys, json!({ "answers": { name: { "answers": [label] } } })));
        }
        lines.push("enter to submit answer".into());
        self.picture.ask = lines;
        self.ask = Some(Ask { id: message["id"].clone(), answers });
    }
}

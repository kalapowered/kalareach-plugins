// SPDX-License-Identifier: Apache-2.0

//! The program at the desk: what it knows, and what each key does to it.

use super::VERSION;
use super::commands;
use super::dialog::{About, Dialog, Look, Outcome, choices};
use super::hooks::Hooks;
use super::keys::{self, Key};
use super::options::Options;
use super::page::{Draft, Line, Page};
use super::session::{self, Session};
use super::shapes::Shapes;
use super::turn::{self, Active, Message, Nudge};
use crate::faults::Faults;
use crate::now;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long "ctrl+c again to exit" stands there.
const LEAVING: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Default,
    AcceptEdits,
    Plan,
    Auto,
}

impl Mode {
    pub fn read(name: &str) -> Mode {
        match name {
            "acceptEdits" => Mode::AcceptEdits,
            "plan" => Mode::Plan,
            "auto" | "bypassPermissions" | "dontAsk" => Mode::Auto,
            _ => Mode::Default,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Default => "default",
            Mode::AcceptEdits => "acceptEdits",
            Mode::Plan => "plan",
            Mode::Auto => "auto",
        }
    }

    fn next(self) -> Mode {
        match self {
            Mode::Default => Mode::AcceptEdits,
            Mode::AcceptEdits => Mode::Plan,
            Mode::Plan => Mode::Auto,
            Mode::Auto => Mode::Default,
        }
    }
}

pub struct State {
    pub session: Session,
    /// The person has said that this folder is all right.
    pub trusted: bool,
    pub blocks: Vec<Vec<Line>>,
    pub draft: Draft,
    pub stashed: Option<Draft>,
    /// The files of "[Image #1]" and so on.
    pub pictures: Vec<String>,
    pub queue: Vec<String>,
    pub turn: Option<Active>,
    /// A command of its own goes on, such as /compact.
    pub working: bool,
    /// The first one is on the screen.
    pub dialogs: VecDeque<Dialog>,
    pub mode: Mode,
    /// The value in its list of models: "haiku".
    pub model: String,
    pub effort: String,
    pub leaving: Option<Instant>,
    /// It has asked what to do at the account's limit.
    pub limited: bool,
    /// It goes on by itself once that is over.
    pub continues: bool,
    page: Page,
}

pub struct App {
    state: Mutex<State>,
    pub hooks: Hooks,
    pub faults: Arc<Faults>,
    pub options: Options,
    typed: Sender<Typed>,
}

/// What was sent with Enter and is taken in one after another.
enum Typed {
    Message(String),
    Command(String),
}

impl State {
    pub fn banner(&self) -> [String; 3] {
        let folder = self.session.folder.to_string_lossy().into_owned();
        let home = std::env::home_dir().unwrap_or_default();
        let folder = match self.session.folder.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.to_string_lossy()),
            Err(_) => folder,
        };
        [
            format!(" ▐▛███▛█   Claude Code v{VERSION}"),
            format!("▝▜██████▀  {} · API Usage Billing", self.named(&self.model)),
            format!(" ▝▝   ▝▝   {folder}"),
        ]
    }

    /// "Haiku 5.5" for "haiku".
    pub fn named(&self, model: &str) -> String {
        let models = self.session.shapes.models();
        // The default is described as "Use the default model (currently …)".
        let model = if model == "default" { "opus" } else { model };
        let about = models.iter().find(|one| one["value"] == model);
        let about = about.and_then(|one| one["description"].as_str()).unwrap_or(model);
        about.split(" · ").next().unwrap_or(about).to_owned()
    }

    /// "claude-haiku-5-5" for "haiku".
    pub fn resolved(&self, model: &str) -> String {
        let models = self.session.shapes.models();
        let found = models.iter().find(|one| one["value"] == model);
        found.and_then(|one| one["resolvedModel"].as_str()).unwrap_or(model).to_owned()
    }

    /// Adds something below the rest, and returns its place.
    pub fn show(&mut self, block: Vec<Line>) -> usize {
        self.blocks.push(block);
        self.blocks.len() - 1
    }

    fn refresh(&mut self) {
        if self.leaving.is_some_and(|since| since.elapsed() > LEAVING) {
            self.leaving = None;
        }
        let mut page = std::mem::take(&mut self.page);
        page.draw(self);
        self.page = page;
        if !self.trusted {
            return;
        }
        match self.dialogs.front() {
            Some(dialog) => self.session.doing("waiting", Some(dialog.waits_for)),
            None if self.turn.is_some() || self.working => self.session.doing("busy", None),
            None => self.session.doing("idle", None),
        }
    }

    pub fn clear(&mut self) {
        self.blocks.clear();
        self.page.clear();
    }
}

impl App {
    /// Changes something, and shows it.
    pub fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut state);
        state.refresh();
        result
    }

    /// Runs the hooks of an event and waits for all of them.
    pub fn tell(&self, name: &str, event: &Value) -> Vec<super::hooks::Answer> {
        let tool = event["tool_name"].as_str().unwrap_or_default();
        self.hooks.start(&self.faults, name, tool, event).all()
    }

    pub fn starts(&self, source: &str) {
        let event = self.with(|state| state.event(&format!("SessionStart/{source}"), []));
        self.tell("SessionStart", &event);
    }

    pub fn ends(&self, reason: &str) {
        let event = self.with(|state| state.event("SessionEnd", [("reason", json!(reason))]));
        self.tell("SessionEnd", &event);
    }

    pub fn quit(&self) -> ! {
        // Held until the end: nothing may be drawn after this.
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_file(state.session.process_file());
        state.page.leave();
        terminal(false);
        if state.session.prompts > 0 {
            let model = self.options.model.iter().map(|model| format!(" --model {model}"));
            let (model, id) = (model.collect::<String>(), &state.session.id);
            println!("\nResume this session with:\nclaude{model} --resume {id}");
        }
        if state.trusted {
            let event = state.event("SessionEnd", [("reason", json!("prompt_input_exit"))]);
            self.hooks.start(&self.faults, "SessionEnd", "", &event).all();
        }
        state.session.flush();
        std::process::exit(0)
    }
}

fn terminal(ours: bool) {
    // Tests give it no terminal, and the one that they were started from is nobody's business.
    if !std::io::stdin().is_terminal() {
        return;
    }
    if ours {
        let _ = crossterm::terminal::enable_raw_mode();
        print!("\x1b[?2004h\x1b[?25l");
    } else {
        print!("\x1b[?2004l\x1b[?25h");
        let _ = crossterm::terminal::disable_raw_mode();
    }
    let _ = std::io::stdout().flush();
}

pub fn run(options: Options) -> ExitCode {
    let faults = Arc::new(Faults::from_env());
    let home = std::env::home_dir().unwrap_or_default();
    let config =
        std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), PathBuf::from);
    let mut session = Session::new(Arc::new(Shapes::new()), faults.clone(), config);
    let hooks = Hooks::read(&options, &session.config, &session.folder);
    let wanted = options.resume.clone().or_else(|| session.last().filter(|_| options.last));
    let old = wanted.and_then(|id| session.open(&id));
    let (typed, inbox) = channel();
    let state = State {
        trusted: trusted(&session),
        session,
        blocks: old.iter().flat_map(|records| told(records)).collect(),
        draft: Draft::default(),
        stashed: None,
        pictures: Vec::new(),
        queue: Vec::new(),
        turn: None,
        working: false,
        dialogs: VecDeque::new(),
        mode: Mode::read(options.mode.as_deref().unwrap_or_default()),
        model: options.model.clone().unwrap_or_else(|| "opus".into()),
        effort: "medium".into(),
        leaving: None,
        limited: false,
        continues: false,
        page: Page::default(),
    };
    let app = Arc::new(App { state: Mutex::new(state), hooks, faults, options, typed });
    terminal(true);
    let resumed = old.is_some();
    let begin = {
        let app = app.clone();
        move || {
            app.starts(if resumed { "resume" } else { "startup" });
            let words = app.options.words.join(" ");
            if !words.is_empty() {
                app.with(|state| turn::begin(&app, state, vec![Message::typed(words)]));
            }
        }
    };
    if app.with(|state| {
        if !state.trusted {
            state.dialogs.push_back(trust(&state.session));
        }
        state.trusted
    }) {
        std::thread::spawn(begin);
    } else {
        let waits = app.clone();
        std::thread::spawn(move || {
            while !waits.with(|state| state.trusted) {
                std::thread::sleep(Duration::from_millis(20));
            }
            begin();
        });
    }
    let taker = app.clone();
    std::thread::spawn(move || take(&taker, &inbox));
    let ticker = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(200));
            ticker.with(|_| {});
        }
    });
    read(&app);
    app.quit()
}

/// The keys, until the terminal is gone.
fn read(app: &Arc<App>) {
    let mut stdin = std::io::stdin().lock();
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(length @ 1..) = stdin.read(&mut buffer) {
        bytes.extend_from_slice(&buffer[..length]);
        // A letter can come in two pieces.
        let whole = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(why) if why.error_len().is_none() => why.valid_up_to(),
            Err(_) => bytes.len(),
        };
        let chunk: Vec<u8> = bytes.drain(..whole).collect();
        for key in keys::read(&String::from_utf8_lossy(&chunk)) {
            press(app, &key);
        }
    }
}

fn press(app: &Arc<App>, key: &Key) {
    if *key == Key::Ctrl('z') {
        return suspend(app);
    }
    let quits = app.with(|state| {
        if let Some(dialog) = state.dialogs.front_mut() {
            if let Some(outcome) = dialog.key(key) {
                let dialog = state.dialogs.pop_front().expect("the one that was answered");
                decided(app, state, dialog.about, outcome);
            }
            return false;
        }
        if !matches!(key, Key::Ctrl('c' | 'd')) {
            state.leaving = None;
        }
        match key {
            Key::Text(words) => state.draft.insert(words),
            Key::Paste(words) => {
                let path = words.trim().replace('\\', "");
                let picture = [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|end| {
                    path.to_ascii_lowercase().ends_with(end) && Path::new(&path).is_file()
                });
                if picture {
                    state.pictures.push(path);
                    state.draft.insert(&format!("[Image #{}] ", state.pictures.len()));
                } else {
                    state.draft.insert(words);
                }
            }
            Key::Enter => send(app, state),
            Key::Esc if state.turn.is_none() && std::mem::take(&mut state.continues) => {}
            Key::Esc => stop(state),
            Key::SendNow if !state.queue.is_empty() => stop(state),
            Key::Up if !state.queue.is_empty() => {
                let mut words = std::mem::take(&mut state.queue);
                for one in &words {
                    state.session.record("pop", [("content", json!(one))]);
                }
                if !state.draft.letters.is_empty() {
                    words.push(state.draft.text());
                }
                state.draft = Draft::of(&words.join("\n"));
            }
            Key::Left => state.draft.at = state.draft.at.saturating_sub(1),
            Key::Right => state.draft.at = (state.draft.at + 1).min(state.draft.letters.len()),
            Key::Back if state.draft.at > 0 => {
                state.draft.at -= 1;
                let at = state.draft.at;
                state.draft.letters.remove(at);
            }
            Key::BackTab => switch_mode(app, state, state.mode.next()),
            Key::Ctrl('s') => match state.stashed.take() {
                Some(stashed) => state.draft = stashed,
                None if state.draft.letters.is_empty() => {}
                None => state.stashed = Some(std::mem::take(&mut state.draft)),
            },
            Key::Ctrl('u') => state.draft = Draft::default(),
            Key::Ctrl('c' | 'd') => {
                if state.leaving.is_some() {
                    return true;
                }
                if state.turn.is_some() && state.draft.letters.is_empty() {
                    stop(state);
                } else {
                    state.draft = Draft::default();
                }
                state.leaving = Some(Instant::now());
            }
            _ => {}
        }
        false
    });
    if quits {
        app.quit();
    }
}

fn stop(state: &State) {
    if let Some(turn) = &state.turn {
        let _ = turn.nudge.send(Nudge::Stop);
    }
}

/// Enter. The words in the prompt begin a turn, wait behind the one that goes on, or are a command.
fn send(app: &Arc<App>, state: &mut State) {
    let words = state.draft.text();
    if words.trim().is_empty() {
        return;
    }
    state.draft = state.stashed.take().unwrap_or_default();
    let name = words.trim().strip_prefix('/').map(|rest| rest.split(' ').next().unwrap_or(rest));
    // Paths begin with a slash too.
    let command = name.is_some_and(|name| !name.is_empty() && !name.contains(['/', '.']));
    if command {
        state.working = commands::takes_time(&words);
        let _ = app.typed.send(Typed::Command(words.trim().to_owned()));
    } else if state.turn.is_some() || state.working {
        let _ = app.typed.send(Typed::Message(words));
    } else {
        turn::begin(app, state, vec![Message::typed(words)]);
    }
}

fn take(app: &Arc<App>, inbox: &Receiver<Typed>) {
    for typed in inbox {
        let words = match typed {
            Typed::Command(words) => {
                commands::run(app, &words);
                app.with(|state| state.working = false);
                continue;
            }
            Typed::Message(words) => words,
        };
        // Its hook runs now, not when its turn comes.
        let event = app.with(|state| {
            let mut event = state.event("UserPromptSubmit", [("prompt", json!(words))]);
            event["prompt_id"] = json!(now::id());
            event
        });
        let answers = app.tell("UserPromptSubmit", &event);
        app.with(|state| {
            if let Some(why) = turn::refused(&answers) {
                turn::give_back(state, &words, &why);
            } else if state.turn.is_some() {
                state.session.record("enqueue", [("content", json!(words))]);
                state.queue.push(words);
            } else {
                turn::begin(app, state, vec![Message { asked: true, ..Message::typed(words) }]);
            }
        });
    }
}

/// The answer to a dialog goes to whoever opened it.
fn decided(app: &Arc<App>, state: &mut State, about: About, outcome: Outcome) {
    match about {
        // The turn may have been over in the meantime.
        About::Turn(nudge) => drop(nudge.send(Nudge::Desk(outcome))),
        About::Trust => match outcome {
            Outcome::Chosen { at: 1, .. } => {
                trust_from_now(&state.session);
                state.trusted = true;
                state.page.clear();
            }
            _ => {
                state.page.leave();
                terminal(false);
                std::process::exit(1);
            }
        },
        about => commands::decided(app, state, &about, &outcome),
    }
}

/// Another mode. The model that plans or decides by itself is another one, which a hook hears of.
pub fn switch_mode(app: &Arc<App>, state: &mut State, mode: Mode) {
    let model = |state: &State, mode: Mode| match mode {
        Mode::Plan | Mode::Auto if state.model == "haiku" => state.resolved("sonnet"),
        _ => state.resolved(&state.model),
    };
    let (from, to) = (model(state, state.mode), model(state, mode));
    state.mode = mode;
    if from != to {
        let models = [("from_model", json!(from)), ("to_model", json!(to))];
        let event = state.event("PostModelSwitch/auto", models);
        let app = app.clone();
        std::thread::spawn(move || app.tell("PostModelSwitch", &event));
    }
}

fn suspend(app: &Arc<App>) {
    let mut state = app.state.lock().unwrap_or_else(PoisonError::into_inner);
    state.page.leave();
    terminal(false);
    println!("\nClaude Code is suspended. Run `fg` to bring it back · ctrl+_ to undo typing");
    let own = std::process::id().to_string();
    let _ = std::process::Command::new("kill").args(["-TSTP", &own]).status();
    // The signal may need a moment to arrive.
    std::thread::sleep(Duration::from_millis(50));
    terminal(true);
    state.refresh();
}

/// What was said in a conversation, as it is shown when somebody comes back to it.
pub fn told(records: &[Value]) -> Vec<Vec<Line>> {
    let mut blocks = Vec::new();
    for record in records {
        if let Some(said) = session::said(record) {
            blocks.push(vec![Line::new("❯ ", said)]);
        }
        for part in record["message"]["content"].as_array().into_iter().flatten() {
            let written = part["text"].as_str().filter(|_| record["type"] == "assistant");
            blocks.extend(written.map(|text| vec![Line::new("● ", text)]));
        }
    }
    blocks
}

fn trusted(session: &Session) -> bool {
    let home = std::env::home_dir().unwrap_or_default();
    let known = known();
    let mut folders = session.folder.ancestors();
    session.folder != home
        && folders.any(|folder| {
            let name = folder.to_string_lossy().into_owned();
            known["projects"][&name]["hasTrustDialogAccepted"] == true
        })
}

/// `~/.claude.json`, or the same file in the folder that `CLAUDE_CONFIG_DIR` names.
fn known_file() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    std::env::var_os("CLAUDE_CONFIG_DIR").map_or(home, PathBuf::from).join(".claude.json")
}

fn known() -> Value {
    let text = std::fs::read(known_file()).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_else(|_| json!({}))
}

fn trust_from_now(session: &Session) {
    if session.folder == std::env::home_dir().unwrap_or_default() {
        return;
    }
    let mut known = known();
    let name = session.folder.to_string_lossy().into_owned();
    known["projects"][&name]["hasTrustDialogAccepted"] = json!(true);
    let _ = std::fs::write(known_file(), known.to_string());
}

fn trust(session: &Session) -> Dialog {
    let folder = session.folder.to_string_lossy().into_owned();
    let mut head = vec![
        Line::new(" ", "Trust this folder?"),
        Line::empty(),
        Line::new(" ", &folder),
        Line::empty(),
        Line::new(
            " ",
            "Files here can run code without asking. Learn more: \
             https://code.claude.com/docs/en/permissions",
        ),
        Line::empty(),
    ];
    if session.folder == std::env::home_dir().unwrap_or_default() {
        head.extend([
            Line::new(" ", "This is your home folder, so Yes lasts for this session only."),
            Line::empty(),
        ]);
    }
    Dialog {
        head,
        choices: choices(&["No, exit", "Yes, I trust this folder"]),
        foot: vec![Line::empty(), Line::new(" ", "enter to confirm · esc to cancel")],
        at: 0,
        look: Look::Plain,
        ticks: None,
        typed: None,
        waits_for: "dialog open",
        about: About::Trust,
    }
}

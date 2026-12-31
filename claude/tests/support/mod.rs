// SPDX-License-Identifier: Apache-2.0

//! Plays what a real Claude Code did back to the plugin: its screens, its hooks and its transcript,
//! each at its moment. The test is the person with the phone. What the plugin types and prints has to
//! be what was typed and printed when the scene was recorded, or the scene doesn't go on.

#![allow(dead_code)]

use kr_plugin::api::Row;
use kr_plugin::api::talk::{Ask, RunState, What};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::Path;

/// How long the plugin may take to type or to print what the scene has next.
const PATIENCE: Duration = Duration::from_secs(12);
/// How long nothing happens at the end of a scene.
const MINUTES: Duration = Duration::from_secs(600);
const STEP: Duration = Duration::from_millis(10);

pub struct Scene {
    pub kr: Kr,
    pub pid: u32,
    /// The path of the transcript that grew last.
    pub transcript: String,
    /// The answer of each `claude -p` that the plugin starts.
    lines: VecDeque<Value>,
    /// The moment of the last line, in the scene's own time.
    at: u64,
    /// How many bytes of what the plugin typed the scene has had.
    had: usize,
    /// The next line is the answer that the test gives now.
    answers: bool,
    /// The hooks of the scene, as the test session calls them.
    hooks: HashMap<String, String>,
}

fn folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scenes")
}

fn read(name: &str) -> String {
    let path = folder().join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

impl Scene {
    /// Begins a scene, with the plugin following the Claude Code in it.
    pub fn open(name: &str) -> Scene {
        Scene::open_in(name, |_| {})
    }

    /// The same with another `kr`.
    pub fn open_in(name: &str, about: impl FnOnce(&mut Kr)) -> Scene {
        let read = read(&format!("{name}.jsonl"));
        let mut lines: VecDeque<Value> =
            read.lines().map(|line| serde_json::from_str(line).expect("a line of JSON")).collect();
        let start = lines.pop_front().expect("a scene has a start")["start"].clone();
        let mut claude = program("claude");
        let pid = start["pid"].as_u64().unwrap() as u32;
        claude.process.pid = pid;
        claude.process.group = pid;
        claude.folder = start["folder"].as_str().unwrap().to_owned();
        claude.process.folder = Some(claude.folder.clone());
        let words = start["args"].as_array().unwrap().iter();
        claude.process.args.extend(words.map(|word| word.as_str().unwrap().to_owned()));
        let mut kr = Kr::new(kr_claude::plugin(), claude)
            .on_run(|_, _| (self::read("lists.json").into_bytes(), 0));
        about(&mut kr);
        let kr = kr.start();
        Scene {
            kr,
            pid,
            transcript: String::new(),
            lines,
            at: 0,
            had: 0,
            answers: false,
            hooks: HashMap::new(),
        }
    }

    /// Goes on to the mark with these words, and past it.
    #[track_caller]
    pub fn to(&mut self, mark: &str) {
        loop {
            let line = self.lines.pop_front().unwrap_or_else(|| panic!("no mark {mark:?} comes"));
            self.play(&line);
            if line["mark"] == mark {
                return;
            }
        }
    }

    /// Goes on to the next moment in which a phone's answer was printed, for the test to give it.
    #[track_caller]
    pub fn until_answer(&mut self) -> Ask {
        if self.answers {
            let given = self.lines.pop_front().expect("the answer before this one");
            self.play(&given);
        }
        while self.lines.front().is_some_and(|line| line.get("print").is_none()) {
            let line = self.lines.pop_front().unwrap();
            self.play(&line);
        }
        let line = self.lines.front().expect("another answer").clone();
        self.wait_for(&line);
        self.answers = true;
        self.asked()
    }

    /// Goes on to the mark with these words while no `kr` is there, and then one begins: the files
    /// and the screen say what happened, and the hooks are lost.
    #[track_caller]
    pub fn away_until(&mut self, mark: &str) {
        let mut drawn = Vec::new();
        loop {
            let line = self.lines.pop_front().unwrap_or_else(|| panic!("no mark {mark:?} comes"));
            if line["mark"] == mark {
                break;
            }
            if let Some(file) = line.get("file") {
                let all = self.kr.files.entry(file["path"].as_str().unwrap().to_owned());
                let all = all.or_default();
                for line in file["lines"].as_array().unwrap() {
                    all.extend_from_slice(line.as_str().unwrap().as_bytes());
                    all.push(b'\n');
                }
            } else if line.get("process").is_some() {
                self.play(&line);
            } else if line.get("screen").is_some() {
                drawn.push(line);
            }
        }
        self.kr.restart_without_hooks();
        drawn.iter().for_each(|line| self.play(line));
    }

    /// Goes on to the end, and then for some minutes in which nothing happens. The plugin may look
    /// only now and then by then: a laptop feels each time that it wakes.
    #[track_caller]
    pub fn finish(mut self) -> Kr {
        while let Some(line) = self.lines.pop_front() {
            self.play(&line);
        }
        self.kr.pass(MINUTES);
        let before = self.kr.woken;
        self.kr.pass(MINUTES);
        let woken = self.kr.woken - before;
        assert!(woken <= 2 * MINUTES.as_secs() / 60, "woke {woken} times in {MINUTES:?}");
        let more = String::from_utf8_lossy(&self.typed()[self.had..]).into_owned();
        assert_eq!(more, "", "typed besides");
        self.kr
    }

    /// Claude Code draws this in its prompt, as if it had been typed there.
    pub fn in_the_prompt(&mut self, words: &str) {
        self.kr.change(|screen| {
            let prompt = |row: &Row| row.text.starts_with('❯');
            let at = *screen.rows.iter().rev().find(|(_, row)| prompt(row)).expect("a prompt").0;
            screen.rows.get_mut(&at).unwrap().text = format!("❯\u{a0}{words}");
            screen.cursor = (at, 2 + words.chars().count() as u16);
        });
    }

    /// The same where the prompt has more rows than it can show, and these words are the last ones.
    pub fn in_a_small_prompt(&mut self, words: &str) {
        self.in_the_prompt(words);
        self.kr.change(|screen| {
            let at = screen.cursor.0;
            let rule = "─── ↑ 5 more ".to_owned() + &"─".repeat(60);
            screen.rows.get_mut(&at).unwrap().text = format!("  {words}");
            screen.rows.get_mut(&(at - 1)).unwrap().text = rule;
        });
    }

    /// Its first row is in view again.
    pub fn in_the_whole_prompt(&mut self, words: &str) {
        self.kr.change(|screen| {
            let at = screen.cursor.0;
            screen.rows.get_mut(&at).unwrap().text = format!("❯\u{a0}{words}");
            screen.rows.get_mut(&(at - 1)).unwrap().text = "─".repeat(80);
        });
    }

    /// Lets the plugin type, and gives what was typed since the last look.
    pub fn typed_now(&mut self, within: Duration) -> String {
        self.kr.pass(within);
        let typed = String::from_utf8_lossy(&self.typed()[self.had..]).into_owned();
        self.had = self.typed().len();
        typed
    }

    /// The only question that is open.
    #[track_caller]
    pub fn asked(&mut self) -> Ask {
        self.kr.until("a question", |kr| !kr.asks.is_empty());
        assert_eq!(self.kr.asks.len(), 1, "{:?}", self.kr.asks);
        self.kr.asks[0].clone()
    }

    /// Goes past the next mark, and gives its words. None at the end.
    #[track_caller]
    pub fn next_mark(&mut self) -> Option<String> {
        while let Some(line) = self.lines.pop_front() {
            self.play(&line);
            if let Some(mark) = line["mark"].as_str() {
                return Some(mark.to_owned());
            }
        }
        None
    }

    /// Goes on to the first hook of this name, and past it.
    #[track_caller]
    pub fn until_hook(&mut self, name: &str) {
        loop {
            let line = self.lines.pop_front().unwrap_or_else(|| panic!("no hook {name} comes"));
            self.play(&line);
            if line["hook"]["name"] == name {
                return;
            }
        }
    }

    /// Goes on to the moment in which a phone's words that begin so are typed, for the test to send
    /// them.
    #[track_caller]
    pub fn until_keys(&mut self, start: &str) {
        let next = |line: &Value| {
            line["by"] == "phone"
                && line["keys"].as_str().is_some_and(|keys| keys.starts_with(start))
        };
        while !self.lines.front().is_some_and(next) {
            let line = self.lines.pop_front().unwrap_or_else(|| panic!("nobody types {start:?}"));
            self.play(&line);
        }
        let line = self.lines[0].clone();
        self.wait_for(&line);
    }

    /// The next message that Claude Code takes, for one that is too long to write down twice.
    pub fn next_prompt(&self) -> String {
        let mut hooks = self.lines.iter().map(|line| &line["hook"]);
        let hook = hooks.find(|hook| hook["name"] == "UserPromptSubmit").expect("a message");
        hook["event"]["prompt"].as_str().expect("its words").to_owned()
    }

    /// Whether this mark is what comes next.
    pub fn is_before(&self, mark: &str) -> bool {
        self.lines.front().expect("the scene goes on")["mark"] == mark
    }

    /// Goes on by one line.
    #[track_caller]
    pub fn step(&mut self) {
        let line = self.lines.pop_front().expect("the scene goes on");
        self.play(&line);
    }

    /// Goes on until the plugin has typed this.
    #[track_caller]
    pub fn after_keys(&mut self, keys: &str) {
        while self.lines.front().expect("the scene goes on")["keys"] != keys {
            self.step();
        }
        self.step();
    }

    /// Goes on to the next keys, and leaves it open whether the plugin types them.
    #[track_caller]
    pub fn up_to_keys(&mut self) {
        while self.lines.front().expect("the scene goes on").get("keys").is_none() {
            self.step();
        }
    }

    /// The person's messages in the conversation.
    pub fn said(&self) -> Vec<String> {
        let said = self.kr.items.iter().filter_map(|(_, what)| match what {
            What::Said(said) => Some(said.text.clone()),
            _ => None,
        });
        said.collect()
    }

    pub fn in_short(&self) -> Vec<String> {
        self.kr.items.iter().map(|(_, what)| in_short(what)).collect()
    }

    fn typed(&self) -> Vec<u8> {
        self.kr.typed.iter().flat_map(|typing| typing.bytes.clone()).collect()
    }

    /// Lets the time pass up to this line.
    fn wait_for(&mut self, line: &Value) {
        let at = line["at"].as_u64().unwrap();
        self.kr.pass(Duration::from_millis(at.saturating_sub(self.at)));
        self.at = at.max(self.at);
    }

    #[track_caller]
    fn play(&mut self, line: &Value) {
        self.answers = false;
        self.wait_for(line);
        if let Some(screen) = line.get("screen") {
            self.draw(screen);
        } else if let Some(keys) = line["keys"].as_str() {
            match line["by"].as_str() {
                Some("desk") => self.kr.typed_at_the_desk(),
                _ => self.expects(keys),
            }
        } else if let Some(hook) = line.get("hook") {
            self.hook(hook);
        } else if let Some(print) = line.get("print") {
            self.prints(print);
        } else if let Some(over) = line.get("over") {
            if over["printed"] == false
                && let Some(hook) = self.hooks.get(over["id"].as_str().unwrap()).cloned()
            {
                self.kr.hook_gone(&hook);
            }
        } else if let Some(file) = line.get("file") {
            let lines = file["lines"].as_array().unwrap().iter();
            let text: String = lines.map(|line| format!("{}\n", line.as_str().unwrap())).collect();
            file["path"].as_str().unwrap().clone_into(&mut self.transcript);
            self.kr.append(&self.transcript, text);
        } else if let Some(process) = line.get("process") {
            let text = process["text"].as_str().unwrap().as_bytes().to_vec();
            self.kr.files.insert(process["path"].as_str().unwrap().to_owned(), text);
        } else if line.get("end").is_some() {
            self.kr.end();
        }
    }

    fn draw(&mut self, drawn: &Value) {
        self.kr.change(|screen| {
            for changed in drawn["rows"].as_array().unwrap() {
                let at = changed[0].as_u64().unwrap() as u16;
                let row: Row = serde_json::from_value(changed[1].clone()).unwrap();
                screen.rows.insert(at, row);
            }
            let size = |name: &str, was: u16| drawn[name].as_u64().map_or(was, |new| new as u16);
            screen.cols = size("cols", screen.cols);
            screen.lines = size("lines", screen.lines);
            if let Some(cursor) = drawn.get("cursor") {
                screen.cursor = serde_json::from_value(cursor.clone()).unwrap();
            }
            let set = |name: &str, was: &mut bool| *was = drawn[name].as_bool().unwrap_or(*was);
            set("cursor_shown", &mut screen.cursor_shown);
            set("full", &mut screen.full);
            set("app_cursor", &mut screen.app_cursor);
            set("paste", &mut screen.paste);
            set("mouse", &mut screen.mouse);
        });
    }

    /// The plugin has typed this by now, or does so soon, and nothing else before it.
    #[track_caller]
    fn expects(&mut self, keys: &str) {
        let end = self.had + keys.len();
        let mut waited = Duration::ZERO;
        while self.typed().len() < end {
            let typed = String::from_utf8_lossy(&self.typed()[self.had..]).into_owned();
            assert!(keys.starts_with(&typed), "typed {typed:?} where the scene has {keys:?}");
            assert!(waited < PATIENCE, "never typed {keys:?}, only {typed:?}\n{:?}", self.kr);
            self.kr.pass(STEP);
            waited += STEP;
        }
        let typed = String::from_utf8_lossy(&self.typed()[self.had..end]).into_owned();
        assert_eq!(typed, keys);
        self.had = end;
    }

    fn hook(&mut self, hook: &Value) {
        let name = hook["name"].as_str().unwrap();
        let event = &hook["event"];
        let pid = hook["pid"].as_u64().unwrap() as u32;
        if pid != self.pid {
            // Of another Claude Code.
            self.kr.hook_of(pid, name, event);
        } else if name == "PermissionRequest" {
            let id = self.kr.hook(name, event);
            self.hooks.insert(hook["id"].as_str().unwrap().to_owned(), id);
        } else {
            self.kr.hook_tells(name, event);
        }
    }

    /// The plugin has printed this for its hook by now, or does so soon, word for word.
    #[track_caller]
    fn prints(&mut self, print: &Value) {
        let Some(hook) = self.hooks.get(print["id"].as_str().unwrap()).cloned() else { return };
        self.kr.until("an answer for the hook", |kr| kr.print_of(&hook).is_some());
        let printed = self.kr.print_of(&hook).unwrap_or_default();
        let printed: Value = serde_json::from_slice(printed).unwrap_or_default();
        assert_eq!(printed, print["value"], "printed for {hook}");
    }
}

/// An item in a few words, for a test to compare: which kinds come in which order.
fn in_short(what: &What) -> String {
    match what {
        What::Said(_) => "me".to_owned(),
        What::Wrote { .. } => "claude".to_owned(),
        What::Ran(ran) => match ran.state {
            RunState::Good => "ran".to_owned(),
            state => format!("ran, {state:?}").to_lowercase(),
        },
        What::Edited { file, added, removed, .. } => {
            format!("edited {} +{added} -{removed}", name(&file.path))
        }
        What::Asked { reply, .. } => format!("asked -> {}", reply.as_deref().unwrap_or("waits")),
        What::Note { text, .. } => format!("note: {text}"),
        What::Plan { .. } => "plan".to_owned(),
        What::Todo { .. } => "todo".to_owned(),
        What::Thought { .. } => "thought".to_owned(),
        What::File { file } => format!("file {}", name(&file.path)),
    }
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// SPDX-License-Identifier: Apache-2.0

//! One conversation: its file with a record a line, and the file that says what the process does.

use super::VERSION;
use super::shapes::Shapes;
use crate::faults::{Fault, Faults, unfit};
use crate::now;
use crate::recorded::with;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// The real one collects its records for a moment, so the file is a little behind.
const BEHIND: Duration = Duration::from_millis(90);

pub struct Session {
    pub shapes: Arc<Shapes>,
    /// `~/.claude`.
    pub config: PathBuf,
    pub folder: PathBuf,
    pub id: String,
    /// The message that everything until the next one belongs to.
    pub prompt: String,
    pub prompts: usize,
    pub first: String,
    parent: Value,
    writer: Writer,
    process: Value,
}

impl Session {
    pub fn new(shapes: Arc<Shapes>, faults: Arc<Faults>, config: PathBuf) -> Session {
        let folder = std::env::current_dir().unwrap_or_default();
        let process = with(
            shapes.process(),
            [
                ("pid", json!(std::process::id())),
                ("cwd", json!(folder)),
                ("version", json!(VERSION)),
                ("startedAt", json!(now::ms())),
                ("name", json!(name_of(&folder))),
            ],
        );
        Session {
            shapes,
            config,
            folder,
            id: now::id(),
            prompt: now::id(),
            prompts: 0,
            first: String::new(),
            parent: Value::Null,
            writer: Writer::start(faults),
            process,
        }
    }

    pub fn file(&self) -> PathBuf {
        self.file_of(&self.id)
    }

    fn file_of(&self, id: &str) -> PathBuf {
        self.project().join(format!("{id}.jsonl"))
    }

    /// The folder with the conversations of this folder.
    fn project(&self) -> PathBuf {
        let name: String = self
            .folder
            .to_string_lossy()
            .chars()
            .map(|one| if one.is_ascii_alphanumeric() { one } else { '-' })
            .collect();
        self.config.join("projects").join(name)
    }

    /// An empty conversation in this process.
    pub fn begin(&mut self) {
        self.id = now::id();
        self.prompts = 0;
        self.first.clear();
        self.parent = Value::Null;
    }

    /// Begins a new chain of records, and returns the last of the old one.
    pub fn cut(&mut self) -> Value {
        self.parent.take()
    }

    pub fn has(&self, id: &str) -> bool {
        !id.is_empty() && self.file_of(id).exists()
    }

    /// The conversation that was written to last.
    pub fn last(&self) -> Option<String> {
        let files = std::fs::read_dir(self.project()).ok()?.flatten();
        let last = files
            .filter(|file| file.path().extension().is_some_and(|end| end == "jsonl"))
            .max_by_key(|file| file.metadata().and_then(|about| about.modified()).ok())?;
        Some(last.path().file_stem()?.to_string_lossy().into_owned())
    }

    /// Goes on with another conversation, and returns what is in it.
    pub fn open(&mut self, id: &str) -> Option<Vec<Value>> {
        let text = std::fs::read_to_string(self.file_of(id)).ok()?;
        let records: Vec<Value> =
            text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        self.begin();
        id.clone_into(&mut self.id);
        for record in &records {
            if record["uuid"].is_string() {
                self.parent = record["uuid"].clone();
            }
            if let Some(said) = said(record) {
                self.prompts += 1;
                if self.first.is_empty() {
                    said.clone_into(&mut self.first);
                }
            }
        }
        Some(records)
    }

    /// Writes a record of the kind that has this name in the recordings. The values are those
    /// that belong to it alone.
    pub fn record<const N: usize>(&mut self, name: &str, values: [(&str, Value); N]) -> Value {
        let record = with(self.shapes.record(name), values);
        self.write(name, record)
    }

    /// Writes a record that has its own values already, and fills in what is the same in all.
    pub fn write(&mut self, name: &str, mut record: Value) -> Value {
        let id = now::id();
        let session = json!(self.id);
        let same = [
            ("uuid", json!(id)),
            ("parentUuid", self.parent.clone()),
            ("sourceToolAssistantUUID", self.parent.clone()),
            ("sessionId", session.clone()),
            ("session_id", session),
            ("timestamp", json!(now::iso(now::ms()))),
            ("promptId", json!(self.prompt)),
            ("turnPromptId", json!(self.prompt)),
            ("cwd", json!(self.folder)),
            ("version", json!(VERSION)),
        ];
        for (field, value) in same {
            if let Some(place) = record.get_mut(field) {
                *place = value;
            }
        }
        if record["uuid"].is_string() {
            self.parent = json!(id);
        }
        let text = record.to_string();
        self.writer.to(Job::Line { file: self.file(), name: name.to_owned(), text });
        record
    }

    /// What a hook gets, of the kind that has this name in the recordings.
    pub fn event<const N: usize>(&self, name: &str, values: [(&str, Value); N]) -> Value {
        let mut event = with(self.shapes.hook(name), values);
        let same = [
            ("session_id", json!(self.id)),
            ("transcript_path", json!(self.file())),
            ("cwd", json!(self.folder)),
            ("prompt_id", json!(self.prompt)),
        ];
        for (field, value) in same {
            if let Some(place) = event.get_mut(field) {
                *place = value;
            }
        }
        event
    }

    /// Waits until everything is in the file.
    pub fn flush(&self) {
        let (done, wait) = channel();
        self.writer.to(Job::Flush(done));
        let _ = wait.recv_timeout(Duration::from_secs(5));
    }

    /// Gives the conversation a name, as the real one's small model does.
    pub fn name(&mut self, name: &str) {
        self.record("title", [("aiTitle", json!(name))]);
        self.process["name"] = json!(name);
        self.process["nameSource"] = json!("auto");
    }

    /// Says what the process does now, for whoever looks at its file.
    pub fn doing(&mut self, status: &str, waits_for: Option<&str>) {
        let same = self.process["status"] == status
            && self.process["waitingFor"].as_str() == waits_for
            && self.process["sessionId"] == self.id;
        if same {
            return;
        }
        self.process["sessionId"] = json!(self.id);
        self.process["status"] = json!(status);
        self.process["statusUpdatedAt"] = json!(now::ms());
        match waits_for {
            Some(what) => self.process["waitingFor"] = json!(what),
            None => drop(self.process.as_object_mut().and_then(|all| all.remove("waitingFor"))),
        }
        let file = self.process_file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
        let new = file.with_extension("new");
        let _ = std::fs::write(&new, self.process.to_string())
            .and_then(|()| std::fs::rename(&new, &file));
    }

    pub fn process_file(&self) -> PathBuf {
        self.config.join("sessions").join(format!("{}.json", std::process::id()))
    }
}

/// What the person said, if that is what this record has.
pub fn said(record: &Value) -> Option<&str> {
    if record["origin"]["kind"] != "human" {
        return None;
    }
    let content = &record["message"]["content"];
    content.as_str().or_else(|| content[0]["text"].as_str())
}

/// "answers-c4" for a folder "answers".
fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    format!("{name}-{:02x}", std::process::id() % 256)
}

enum Job {
    Line { file: PathBuf, name: String, text: String },
    Flush(Sender<()>),
}

/// The thread that writes, where the faults of a transcript are carried out.
struct Writer(Sender<Job>);

impl Writer {
    fn start(faults: Arc<Faults>) -> Writer {
        let (to, jobs) = channel();
        std::thread::spawn(move || write(&jobs, &faults));
        Writer(to)
    }

    fn to(&self, job: Job) {
        // It ends only with the process.
        let _ = self.0.send(job);
    }
}

fn write(jobs: &Receiver<Job>, faults: &Faults) {
    while let Ok(first) = jobs.recv() {
        if matches!(first, Job::Line { .. }) {
            std::thread::sleep(BEHIND);
        }
        let mut next = Some(first);
        while let Some(job) = next {
            match job {
                Job::Line { file, name, text } => append(&file, &name, &text, faults),
                // Whoever waits may have given up.
                Job::Flush(done) => drop(done.send(())),
            }
            next = jobs.try_recv().ok();
        }
    }
}

fn append(file: &Path, name: &str, text: &str, faults: &Faults) {
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
    let append = |text: &str| {
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
        let written = opened.and_then(|mut file| file.write_all(text.as_bytes()));
        written.unwrap_or_else(|why| panic!("{}: {why}", file.display()));
    };
    let half = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(at, _)| at);
    match faults.take(&format!("record/{name}")) {
        None => append(&format!("{text}\n")),
        Some(Fault::Silent) => {}
        Some(Fault::Late(wait)) => {
            std::thread::sleep(wait);
            append(&format!("{text}\n"));
        }
        Some(Fault::Twice) => append(&format!("{text}\n{text}\n")),
        Some(Fault::Error) => append("This is no record.\n"),
        Some(Fault::Half(wait)) => {
            append(&text[..half]);
            std::thread::sleep(wait);
            append(&format!("{}\n", &text[half..]));
        }
        Some(Fault::Break) => {
            append(&text[..half]);
            std::process::exit(1);
        }
        Some(Fault::Big(megabytes)) => {
            let room = " ".repeat(megabytes << 20);
            append(&format!("{}{room}}}\n", &text[..text.len() - 1]));
        }
        Some(Fault::Die) => std::process::exit(1),
        Some(fault @ Fault::Cut) => unfit(name, fault),
    }
}

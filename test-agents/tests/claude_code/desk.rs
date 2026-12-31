// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

/// For what has to come. It is long because all tests run at once, and maybe on a busy computer.
const SOON: Duration = Duration::from_secs(60);

/// A `claude` with a home of its own, and a hook that writes down each event.
pub struct Desk {
    claude: Child,
    keys: ChildStdin,
    home: PathBuf,
}

impl Desk {
    /// `decision` is what the hook answers to a question.
    pub fn open(name: &str, faults: &str, decision: &str) -> Desk {
        let home = std::env::temp_dir().join(format!("kr-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let project = home.join("project");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        let home = home.canonicalize().unwrap();
        let project = home.join("project");
        let trusted = json!({ "projects": { &*project.to_string_lossy(): {
            "hasTrustDialogAccepted": true,
        } } });
        std::fs::write(home.join(".claude.json"), trusted.to_string()).unwrap();
        let answer = format!(
            r#"{{"hookSpecificOutput":{{"hookEventName":"PermissionRequest","decision":{decision}}}}}"#
        );
        std::fs::write(home.join("answer"), answer).unwrap();
        let hook = |event: &str| {
            let answers = if event == "PermissionRequest" { "; cat \"$HOME/answer\"" } else { "" };
            let command = format!("cat > /dev/null; echo {event} >> \"$HOME/events\"{answers}");
            json!([{ "hooks": [{ "type": "command", "command": command }] }])
        };
        let events = [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "MessageDisplay",
            "Interrupt",
            "Stop",
        ];
        let hooks: Value = events.iter().map(|event| ((*event).to_owned(), hook(event))).collect();
        std::fs::write(
            project.join(".claude/settings.json"),
            json!({ "hooks": hooks }).to_string(),
        )
        .unwrap();
        let mut claude = Command::new(env!("CARGO_BIN_EXE_claude"))
            .current_dir(&project)
            .env("HOME", &home)
            .env("KR_TEST_AGENT_FAULTS", faults)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CLAUDE_CODE_PLUGIN_DIRS")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut page = claude.stdout.take().unwrap();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while page.read(&mut buffer).is_ok_and(|length| length > 0) {}
        });
        let keys = claude.stdin.take().unwrap();
        let desk = Desk { claude, keys, home };
        desk.wait("the start", |desk| {
            desk.status() == "idle" && desk.events().contains(&"SessionStart".into())
        });
        desk
    }

    pub fn wait(&self, what: &str, found: impl Fn(&Desk) -> bool) {
        let end = Instant::now() + SOON;
        while !found(self) {
            assert!(Instant::now() < end, "{what} never came\n{}", self.written());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn keys(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
        // What comes in one read has another meaning.
        std::thread::sleep(Duration::from_millis(100));
    }

    /// Types a message, with Ctrl+J between its lines, and sends it.
    pub fn say(&mut self, words: &str) {
        self.keys(words);
        self.keys("\r");
    }

    pub fn exists(&self, file: &str) -> bool {
        self.home.join("project").join(file).exists()
    }

    /// The hooks that ran, in their order.
    pub fn events(&self) -> Vec<String> {
        let events = std::fs::read_to_string(self.home.join("events")).unwrap_or_default();
        events.lines().map(str::to_owned).collect()
    }

    /// The whole transcript.
    pub fn written(&self) -> String {
        let projects = self.home.join(".claude/projects");
        let folders = std::fs::read_dir(projects).into_iter().flatten().flatten();
        let mut files = folders.flat_map(|folder| std::fs::read_dir(folder.path()).unwrap());
        let file = files.next().map(|file| file.unwrap().path());
        file.map(|file| std::fs::read_to_string(file).unwrap()).unwrap_or_default()
    }

    /// Without the last line while it is still being written.
    pub fn records(&self) -> Vec<Value> {
        let written = self.written();
        let whole = written.split_inclusive('\n').filter(|line| line.ends_with('\n'));
        whole.map(|line| serde_json::from_str(line).expect("a whole record")).collect()
    }

    /// What its process file says.
    pub fn status(&self) -> String {
        let file = self.home.join(format!(".claude/sessions/{}.json", self.claude.id()));
        let about = std::fs::read(file).unwrap_or_default();
        let about: Value = serde_json::from_slice(&about).unwrap_or_default();
        about["status"].as_str().unwrap_or_default().to_owned()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.claude.kill();
        let _ = self.claude.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

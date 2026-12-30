// SPDX-License-Identifier: Apache-2.0

//! The commands of others that the agent runs when something happens, and what they say to it.

use super::options::Options;
use crate::faults::{Fault, Faults};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Hooks(Vec<Hook>);

#[derive(Clone)]
struct Hook {
    event: String,
    /// The tools that it is about: "Bash|Edit", or nothing for all.
    tools: String,
    command: String,
    args: Option<Vec<String>>,
    wait: Duration,
    /// The folder of the plugin that it belongs to.
    plugin: Option<PathBuf>,
}

pub struct Answer {
    pub command: String,
    pub code: Option<i32>,
    /// What it printed, if that is JSON.
    pub says: Value,
    pub error: String,
}

/// Hooks that were started and may still go on.
pub struct Running {
    children: Arc<Mutex<Vec<Child>>>,
    pub answers: Receiver<Answer>,
    pub count: usize,
}

impl Hooks {
    /// Those of the settings, and those of the plugins that `CLAUDE_CODE_PLUGIN_DIRS` names.
    pub fn read(options: &Options, config: &Path, folder: &Path) -> Hooks {
        let settings = options.settings(config, folder);
        if options.safe || settings.iter().any(|one| one["disableAllHooks"] == true) {
            return Hooks::default();
        }
        let mut hooks = Hooks::default();
        for one in &settings {
            hooks.add(&one["hooks"], None);
        }
        let plugins = std::env::var_os("CLAUDE_CODE_PLUGIN_DIRS").unwrap_or_default();
        for plugin in std::env::split_paths(&plugins) {
            if !plugin.join(".claude-plugin/plugin.json").exists() {
                continue;
            }
            let text = std::fs::read(plugin.join("hooks/hooks.json")).unwrap_or_default();
            let hooks_of = serde_json::from_slice::<Value>(&text).unwrap_or_default();
            hooks.add(&hooks_of["hooks"], Some(&plugin));
        }
        hooks
    }

    fn add(&mut self, events: &Value, plugin: Option<&Path>) {
        for (event, groups) in events.as_object().into_iter().flatten() {
            for group in groups.as_array().into_iter().flatten() {
                for hook in group["hooks"].as_array().into_iter().flatten() {
                    let args = hook["args"].as_array().map(|args| {
                        args.iter().filter_map(|arg| arg.as_str().map(str::to_owned)).collect()
                    });
                    self.0.push(Hook {
                        event: event.clone(),
                        tools: group["matcher"].as_str().unwrap_or_default().to_owned(),
                        command: hook["command"].as_str().unwrap_or_default().to_owned(),
                        args,
                        wait: Duration::from_secs(hook["timeout"].as_u64().unwrap_or(600)),
                        plugin: plugin.map(Path::to_owned),
                    });
                }
            }
        }
    }

    pub fn count(&self, event: &str, tool: &str) -> usize {
        self.of(event, tool).count()
    }

    fn of(&self, event: &str, tool: &str) -> impl Iterator<Item = &Hook> {
        let about = move |tools: &str| {
            tools.is_empty() || tools == "*" || tools.split('|').any(|one| one == tool)
        };
        self.0.iter().filter(move |hook| hook.event == event && about(&hook.tools))
    }

    /// Starts all that belong to an event. They run at the same time.
    pub fn start(&self, faults: &Faults, event: &str, tool: &str, input: &Value) -> Running {
        let fault = faults.take(&format!("hook/{event}"));
        let hooks: Vec<Hook> = match fault {
            Some(Fault::Silent) => Vec::new(),
            Some(Fault::Twice) => {
                self.of(event, tool).flat_map(|hook| [hook.clone(), hook.clone()]).collect()
            }
            Some(Fault::Die) => std::process::exit(1),
            _ => self.of(event, tool).cloned().collect(),
        };
        let input = match fault {
            Some(Fault::Error) => "This is no event.".to_owned(),
            Some(Fault::Big(megabytes)) => {
                let text = input.to_string();
                format!("{}{}}}", &text[..text.len() - 1], " ".repeat(megabytes << 20))
            }
            _ => input.to_string(),
        };
        let children = Arc::new(Mutex::new(Vec::new()));
        let (to, answers) = channel();
        let count = hooks.len();
        for hook in hooks {
            let (children, to, input) = (children.clone(), to.clone(), input.clone());
            std::thread::spawn(move || {
                if let Some(Fault::Late(wait)) = fault {
                    std::thread::sleep(wait);
                }
                // Nobody waits any more once its turn was stopped.
                let _ = to.send(hook.run(&children, &input, fault));
            });
        }
        Running { children, answers, count }
    }
}

impl Hook {
    fn run(&self, children: &Mutex<Vec<Child>>, input: &str, fault: Option<Fault>) -> Answer {
        let mut command = match &self.args {
            Some(args) => {
                let mut command = Command::new(&self.command);
                command.args(args);
                command
            }
            None if cfg!(windows) => {
                let mut shell = Command::new("cmd");
                shell.args(["/C", &self.command]);
                shell
            }
            None => {
                let mut shell = Command::new("sh");
                shell.args(["-c", &self.command]);
                shell
            }
        };
        command
            .env("CLAUDE_PID", std::process::id().to_string())
            .env("CLAUDE_CODE_ENTRYPOINT", "cli")
            .env("CLAUDE_PROJECT_DIR", std::env::current_dir().unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(plugin) = &self.plugin {
            command.env("CLAUDE_PLUGIN_ROOT", plugin);
        }
        let mut answer = Answer {
            command: self.command.clone(),
            code: None,
            says: Value::Null,
            error: String::new(),
        };
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(why) => {
                answer.error = why.to_string();
                return answer;
            }
        };
        let id = child.id();
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let stderr = child.stderr.take();
        lock(children).push(child);
        if let Some(mut stdin) = stdin {
            // It may end without reading a word.
            let _ = match fault {
                Some(Fault::Half(_) | Fault::Break) => {
                    let mut middle = input.len() / 2;
                    while !input.is_char_boundary(middle) {
                        middle += 1;
                    }
                    let first = stdin.write_all(&input.as_bytes()[..middle]);
                    if let Some(Fault::Half(wait)) = fault {
                        std::thread::sleep(wait);
                    } else {
                        std::process::exit(1);
                    }
                    first.and_then(|()| stdin.write_all(&input.as_bytes()[middle..]))
                }
                _ => stdin.write_all(input.as_bytes()),
            };
        }
        let error = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.map(|mut from| from.read_to_string(&mut text));
            text
        });
        let deadline = Instant::now() + self.wait;
        let printed = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.map(|mut from| from.read_to_string(&mut text));
            text
        });
        answer.code = loop {
            let mut children = lock(children);
            let Some(at) = children.iter().position(|child| child.id() == id) else { break None };
            if Instant::now() > deadline {
                let _ = children[at].kill();
            }
            if let Ok(Some(status)) = children[at].try_wait() {
                let _ = children.remove(at).wait();
                break status.code();
            }
            drop(children);
            std::thread::sleep(Duration::from_millis(5));
        };
        answer.error = error.join().unwrap_or_default();
        let printed = printed.join().unwrap_or_default();
        answer.says = serde_json::from_str(printed.trim()).unwrap_or_default();
        answer
    }
}

impl Running {
    /// The answers of all, once the last has ended.
    pub fn all(self) -> Vec<Answer> {
        self.answers.iter().take(self.count).collect()
    }

    /// Something that ends them while another thread waits for their answers.
    pub fn stopper(&self) -> impl Fn() + Send + 'static {
        let children = self.children.clone();
        move || {
            for child in lock(&children).iter_mut() {
                let _ = child.kill();
            }
        }
    }
}

fn lock(children: &Mutex<Vec<Child>>) -> std::sync::MutexGuard<'_, Vec<Child>> {
    children.lock().unwrap_or_else(PoisonError::into_inner)
}

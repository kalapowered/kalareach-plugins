// SPDX-License-Identifier: Apache-2.0

//! What a person does from a phone: says something, or taps a button.

use crate::link::Down;
use crate::queue::{self, conversation};
use crate::shared::{Refused, Shared, Switching};
use crate::{history, palette, sandbox, words};
use kr_plugin::api::talk::{FileRef, Said, Why};
use kr_plugin::api::{Did, On, Wish};
use kr_plugin::buttons::{START, tap_again};
use kr_plugin::sync::{Mutex, mpsc};
use kr_plugin::time::{Duration, Instant, timeout};
use kr_plugin::{Done, no, spawn};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;

/// How long a stop waits for what is just being sent, so that it stops that too.
const LANDS: Duration = Duration::from_secs(2);

/// What the Init button asks, in place of Codex's own long words for `/init`.
const INIT: &str = "Create the file AGENTS.md in this folder, a short guide for contributors to \
this project: how it is laid out, how to build, run and test it, its code style, and how commits \
are made. Write down what you can see, however little. If AGENTS.md is there already, leave it as \
it is and say so.";

/// Takes what the person wants, one after the other, but for what overtakes them all: a stop, and
/// the way out.
pub struct Acts {
    ways: Rc<Ways>,
    line: mpsc::UnboundedSender<Wished>,
    /// How many came.
    count: Cell<u64>,
}

struct Ways {
    shared: Rc<Shared>,
    /// The last one that goes to another conversation, and the last that is done. What was asked
    /// for between the two is for the conversation that comes.
    moves: Cell<u64>,
    did: Cell<u64>,
    /// Kept while one of them is done.
    busy: Mutex<()>,
    /// Which was the last when somebody pressed Stop.
    stopped: Cell<u64>,
}

struct Wished {
    number: u64,
    person: u64,
    /// After that the phone has heard that nothing came of it.
    by: Instant,
    /// The conversation that the person saw, unless it is about to change.
    seen: Option<String>,
    wish: Wish,
    done: Done,
}

impl Acts {
    pub fn new(shared: Rc<Shared>) -> Acts {
        let (line, next) = mpsc::unbounded_channel();
        let ways = Rc::new(Ways {
            shared,
            moves: Cell::new(0),
            did: Cell::new(0),
            busy: Mutex::new(()),
            stopped: Cell::new(0),
        });
        spawn(ways.clone().run(next));
        Acts { ways, line, count: Cell::new(0) }
    }

    pub fn take(&self, person: u64, by: Instant, wish: Wish, done: Done) {
        let ways = self.ways.clone();
        let button = match &wish {
            Wish::Stop => "stop",
            Wish::Run { button, .. } => button.as_str(),
            Wish::Output { item } => {
                let item = item.clone();
                spawn(async move {
                    let text = match ways.shared.output(&item) {
                        Some(text) => Some(text),
                        None => history::whole(&ways.shared, &item).await,
                    };
                    done.send(match text {
                        Some(text) => Did::Text { text },
                        None => no(Why::NothingThere, "That output isn't kept any more."),
                    });
                });
                return;
            }
            _ => "",
        };
        match button {
            "stop" => {
                ways.stopped.set(self.count.get());
                spawn(async move {
                    done.send(ways.stop(person, matches!(wish, Wish::Stop)).await);
                });
            }
            // Also before there is a conversation, as at the trust question.
            "quit" => {
                spawn(async move {
                    done.send(Act { shared: &ways.shared, person }.quit().await);
                });
            }
            _ => {
                let number = self.count.get() + 1;
                self.count.set(number);
                let stays = ways.moves.get() <= ways.did.get();
                let seen = conversation(&ways.shared).ok().filter(|_| stays);
                if matches!(button, "new" | "resume") {
                    ways.moves.set(number);
                }
                let _ = self.line.send(Wished { number, person, by, seen, wish, done });
            }
        }
    }
}

impl Ways {
    async fn run(self: Rc<Self>, mut next: mpsc::UnboundedReceiver<Wished>) {
        while let Some(Wished { number, person, by, seen, wish, done }) = next.recv().await {
            let _busy = self.busy.lock().await;
            let act = Act { shared: &self.shared, person };
            let words = matches!(wish, Wish::Say { .. } | Wish::SendHeld { .. });
            let opened = !words || self.shared.settled().await;
            let shown = self.shared.shown();
            // Only now, as all of that takes a while.
            let did = if number <= self.stopped.get() || Instant::now() >= by {
                act.not_done(&wish, Refused::Stopped.did())
            } else if !opened {
                let why = "Codex didn't open the conversation. Look in Terminal.";
                act.not_done(&wish, no(Why::NotNow, why))
            } else if seen.is_some() && shown.is_some() && seen != shown {
                let why = "Codex has another conversation on its screen now.";
                act.not_done(&wish, no(Why::NotNow, why))
            } else {
                act.act(&wish).await
            };
            self.did.set(number);
            done.send(did);
        }
    }

    /// Stops the turn that runs. A key at the screen could mean something else there, so `kr`
    /// presses it only where Codex can't be told. `asks_us`: it presses one if we don't say in time
    /// that we are at it.
    async fn stop(&self, person: u64, asks_us: bool) -> Did {
        if !self.shared.state().joined {
            return Did::Plain;
        }
        if asks_us {
            // Even if that was too late: what we send names the turn, and can't stop another.
            self.shared.cx.on_it(person).await;
        }
        let running = || {
            let state = self.shared.state();
            let thread = state.thread.as_ref()?;
            let turn = thread.turn.clone();
            let sure = turn.is_some();
            Some((thread.id.clone(), turn.or_else(|| state.begun.clone()), sure))
        };
        let Some(before) = running() else { return Did::Done };
        // What is on its way has begun its turn by then.
        let _ = timeout(LANDS, self.busy.lock()).await;
        // If another conversation has come, what the person saw is in the one before.
        let (thread, turn, sure) = running().filter(|now| now.0 == before.0).unwrap_or(before);
        let Some(turn) = turn else { return Did::Done };
        let params = json!({ "threadId": thread, "turnId": turn });
        match self.shared.call(On::Person { person }, "turn/interrupt", params).await {
            // That turn was over already.
            Err(Refused::No(_)) if !sure => Did::Done,
            stopped => did(stopped),
        }
    }
}

fn did(result: Result<Value, Refused>) -> Did {
    result.map_or_else(|refused| refused.did(), |_| Did::Done)
}

/// One thing that the person wants.
struct Act<'a> {
    shared: &'a Rc<Shared>,
    person: u64,
}

impl Act<'_> {
    fn on(&self) -> On {
        On::Person { person: self.person }
    }

    /// Nothing was sent for it, so a held message is held again.
    fn not_done(&self, wish: &Wish, did: Did) -> Did {
        if let Wish::SendHeld { item, .. } = wish {
            self.shared.cx.hold(item);
        }
        did
    }

    async fn act(&self, wish: &Wish) -> Did {
        match wish {
            Wish::Say { text, files, now } => self.say(text, files, *now).await,
            Wish::SendHeld { item, .. } => queue::send(self.shared, item).await,
            Wish::Run { button, value } => self.run(button, value.as_deref()).await,
            // Codex follows its own screen for these.
            _ => Did::Plain,
        }
    }

    /// Text goes to Codex as if it were typed. While it works it waits in the queue, or interrupts.
    async fn say(&self, text: &str, files: &[FileRef], now: bool) -> Did {
        let text = text.trim_end();
        if let Some(command) = words::slash(text) {
            return self.slash(command).await;
        }
        if let Err(not_yet) = conversation(self.shared) {
            // The words stay in the phone's bar, with this line to say why.
            return match self.shared.state().asking {
                true => {
                    let why = "Codex asks something first. Answer its card, then send this.";
                    no(Why::NotNow, why)
                }
                false => not_yet,
            };
        }
        let (input, pictures) = words::input(text, files);
        if input.is_empty() {
            return no(Why::Other, "There is nothing to say.");
        }
        let said = Said { text: text.to_owned(), files: pictures };
        queue::say(self.shared, said, input, now).await
    }

    async fn slash(&self, command: &str) -> Did {
        // What is picked from a list is picked with its button.
        let button = match command {
            "new" | "compact" => return self.run(command, Some(START)).await,
            "review" | "init" => return self.run(command, None).await,
            "quit" | "exit" => return self.quit().await,
            "stop" => return self.run("stop-background", None).await,
            "model" => "Model",
            "permissions" => "Permissions",
            "resume" => "Resume",
            "plan" => "Plan mode",
            _ => {
                let text = "Use the buttons for that, or type it in Terminal.";
                return no(Why::Unsupported, text);
            }
        };
        no(Why::Unsupported, format!("Use the {button} button for that."))
    }

    async fn quit(&self) -> Did {
        if !self.shared.state().quits {
            return no(Why::Unsupported, "Quit Codex at the computer.");
        }
        match self.shared.tell(self.on(), Down::Quit).await {
            Ok(()) => {
                // Codex itself doesn't say so, as it does when `/quit` ends it at the desk.
                self.shared.cx.nothing_to_open();
                Did::Done
            }
            Err(refused) => refused.did(),
        }
    }

    /// A button of the palette.
    async fn run(&self, button: &str, value: Option<&str>) -> Did {
        let id = match conversation(self.shared) {
            Ok(id) => id,
            Err(not_yet) => return not_yet,
        };
        let working = {
            let state = self.shared.state();
            state.thread.as_ref().is_some_and(|thread| thread.turn.is_some())
        };
        match button {
            "new" | "resume" | "compact" | "review" | "init" if working => {
                no(Why::NotNow, "Codex is working. Stop it first.")
            }
            "init" => {
                let said = Said { text: INIT.to_owned(), files: Vec::new() };
                let input = vec![json!({ "type": "text", "text": INIT })];
                queue::say(self.shared, said, input, false).await
            }
            "new" | "compact" if value != Some(START) && !self.shared.state().empty => {
                tap_again(if button == "new" { "New conversation" } else { "Summarise" })
            }
            "new" => self.restart(None).await,
            "resume" => match value {
                Some(other) => self.restart(Some(other.to_owned())).await,
                None => no(Why::Other, "Pick a conversation."),
            },
            "compact" => self.call("thread/compact/start", json!({ "threadId": id })).await,
            "sandbox" => {
                let missing = self.shared.state().sandbox;
                match missing.filter(|_| value == Some(sandbox::SET_UP)) {
                    Some(missing) => {
                        let set_up = sandbox::set_up(self.shared, self.on(), missing).await;
                        did(set_up.map(|()| Value::Null))
                    }
                    None => Did::Done,
                }
            }
            "stop-background" => {
                self.call("thread/backgroundTerminals/clean", json!({ "threadId": id })).await
            }
            "review" => {
                let target = json!({ "type": "uncommittedChanges" });
                self.call("review/start", json!({ "threadId": id, "target": target })).await
            }
            _ => match button.strip_prefix("skill/") {
                Some(skill) => self.use_skill(skill, value.unwrap_or_default()).await,
                None => self.change(button, value, &id).await,
            },
        }
    }

    async fn call(&self, method: &str, params: Value) -> Did {
        did(self.shared.call(self.on(), method, params).await)
    }

    /// Model, effort, permissions or plan mode.
    async fn change(&self, button: &str, value: Option<&str>, id: &str) -> Did {
        let change = {
            let state = self.shared.state();
            let settings = state.thread.as_ref().map(|thread| &thread.settings);
            value.zip(settings).and_then(|(value, now)| palette::change(button, value, now))
        };
        let Some(mut params) = change else {
            return no(Why::Unsupported, "Codex has no button like that.");
        };
        params["threadId"] = id.into();
        self.call("thread/settings/update", params).await
    }

    /// Codex's screen can only change conversation by starting again.
    async fn restart(&self, resume: Option<String>) -> Did {
        {
            // What is said from now on is for the conversation that comes.
            let left = self.shared.shown();
            let mut state = self.shared.state();
            let opened = state.opened;
            state.switching = left.map(|left| Switching { since: Instant::now(), left, opened });
        }
        match self.shared.tell(self.on(), Down::Restart { resume }).await {
            Ok(()) => Did::Done,
            Err(refused) => {
                if !refused.unsure() {
                    self.shared.state().switching = None;
                }
                refused.did()
            }
        }
    }

    async fn use_skill(&self, name: &str, text: &str) -> Did {
        let path = {
            let state = self.shared.state();
            let skill = state.skills.iter().find(|skill| skill["name"] == name);
            skill.and_then(|skill| skill["path"].as_str().map(str::to_owned))
        };
        let Some(path) = path else {
            return no(Why::NothingThere, "That skill isn't there any more.");
        };
        let mut input = vec![json!({ "type": "skill", "name": name, "path": path })];
        if !text.trim().is_empty() {
            input.push(json!({ "type": "text", "text": text }));
        }
        let said = Said { text: format!("${name} {text}"), files: Vec::new() };
        queue::say(self.shared, said, input, false).await
    }
}

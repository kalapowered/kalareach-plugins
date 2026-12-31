// SPDX-License-Identifier: Apache-2.0

//! What a person does from a phone: says something, or taps a button. Everything goes to the
//! server's API, so the screen at the computer shows it as it happens.

use crate::api::{Api, Refused};
use crate::items;
use crate::link::Down;
use crate::queue;
use crate::shared::Shared;
use kr_plugin::api::talk::{FileRef, Why};
use kr_plugin::api::{Did, On, Wish};
use kr_plugin::buttons::{START, tap_again};
use kr_plugin::sync::{Mutex, mpsc};
use kr_plugin::time::{Duration, Instant, now, timeout};
use kr_plugin::{Done, no, path, spawn};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;

/// Somebody who typed into OpenCode this recently is at the computer, and may have a draft there.
const AT_DESK: u64 = 2 * 60 * 1000;
/// How long a stop waits for what is just being sent, so that it stops that too.
const LANDS: Duration = Duration::from_secs(2);

pub fn gone() -> Did {
    no(Why::Gone, "OpenCode isn't reachable right now.")
}

fn did(result: Result<Value, Refused>) -> Did {
    match result {
        Ok(_) => Did::Done,
        Err(refused) => failed(refused),
    }
}

/// A phone never hears that something didn't happen when it may have.
pub fn failed(refused: Refused) -> Did {
    match refused.unsure {
        true => {
            let text = "OpenCode didn't answer. Check before you try again.".to_owned();
            Did::Unsure { text }
        }
        false => no(Why::Other, refused.words),
    }
}

/// Takes what the person wants, one after the other, but for a stop, which overtakes them all.
pub struct Acts {
    ways: Rc<Ways>,
    line: mpsc::UnboundedSender<Wished>,
    /// How many came.
    count: Cell<u64>,
}

struct Ways {
    shared: Rc<Shared>,
    /// Kept while one of them is done.
    busy: Mutex<()>,
    /// Which was the last when somebody pressed Stop.
    stopped: Cell<u64>,
}

struct Wished {
    number: u64,
    asked: Asked,
    /// How often somebody at the computer had changed the conversation by then.
    moved: u64,
    wish: Wish,
    done: Done,
}

/// Who wants something, and until when: after that nothing goes out for it any more.
#[derive(Clone, Copy)]
pub struct Asked {
    pub person: u64,
    pub by: Instant,
}

impl Acts {
    pub fn new(shared: Rc<Shared>) -> Acts {
        let (line, next) = mpsc::unbounded_channel();
        let ways = Rc::new(Ways { shared, busy: Mutex::new(()), stopped: Cell::new(0) });
        spawn(ways.clone().run(next));
        Acts { ways, line, count: Cell::new(0) }
    }

    pub fn take(&self, asked: Asked, wish: Wish, done: Done) {
        let ways = self.ways.clone();
        // Reading an output holds up nothing, and waits behind nothing.
        if let Wish::Output { item } = wish {
            spawn(async move {
                done.send(ways.act(asked).output(&item).await);
            });
            return;
        }
        let (starting, moved) = {
            let state = ways.shared.state();
            (state.starting, state.moved)
        };
        let stop = match &wish {
            Wish::Stop => true,
            Wish::Run { button, .. } => match button.as_str() {
                // The Stop of a start, which comes too late once OpenCode is up.
                "cancel" if !starting => {
                    done.send(no(Why::NotNow, "OpenCode has started already."));
                    return;
                }
                // Also while the server can't be reached: leaving doesn't need it.
                "quit" | "cancel" => {
                    spawn(async move {
                        done.send(ways.act(asked).quit().await);
                    });
                    return;
                }
                button => button == "stop",
            },
            _ => false,
        };
        if !stop {
            self.count.set(self.count.get() + 1);
            let number = self.count.get();
            let _ = self.line.send(Wished { number, asked, moved, wish, done });
            return;
        }
        ways.stopped.set(self.count.get());
        // The one that the person saw, whatever comes to the screen until we get to it.
        let session = ways.shared.state().current();
        spawn(async move {
            // `kr` has pressed nothing in any case: our manifest names no key. But where we were too
            // late, it has answered the person already, and only the stop itself still counts.
            let in_time = ways.shared.cx.on_it(asked.person).await;
            let act = Act { late: !in_time, ..ways.act(asked) };
            done.send(match starting {
                true => act.quit().await,
                false => {
                    // Kept until OpenCode has it, so that nothing said after it is stopped too.
                    let _busy = timeout(LANDS, ways.busy.lock()).await;
                    let session = session.or_else(|| ways.shared.state().current());
                    act.stop(session).await
                }
            });
        });
    }
}

impl Ways {
    fn act(&self, asked: Asked) -> Act<'_> {
        Act { ways: self, shared: &self.shared, asked, number: None, moved: None, late: false }
    }

    async fn run(self: Rc<Self>, mut next: mpsc::UnboundedReceiver<Wished>) {
        while let Some(Wished { number, asked, moved, wish, done }) = next.recv().await {
            let _busy = self.busy.lock().await;
            let moved = about_the_screen(&wish).then_some(moved);
            let act = Act { number: Some(number), moved, ..self.act(asked) };
            let did = match act.may() {
                Ok(()) => act.act(&wish).await,
                Err(why) => why,
            };
            // What became of it doesn't matter any more if somebody pressed Stop.
            let did = match act.may() {
                Err(why) if matches!(did, Did::No { .. }) => {
                    if let Wish::SendHeld { item, .. } = &wish {
                        self.shared.cx.hold(item);
                    }
                    why
                }
                _ => did,
            };
            done.send(did);
        }
    }
}

/// Whether it is for the conversation on the screen, whichever that is.
fn about_the_screen(wish: &Wish) -> bool {
    match wish {
        Wish::Say { .. } => true,
        Wish::Run { button, .. } => !matches!(button.as_str(), "new" | "resume"),
        _ => false,
    }
}

/// One thing that the person wants.
struct Act<'a> {
    ways: &'a Ways,
    shared: &'a Rc<Shared>,
    asked: Asked,
    /// Its place in the line. A Stop has none.
    number: Option<u64>,
    /// How often the conversation had changed when the person asked, for what is about the one that
    /// they saw.
    moved: Option<u64>,
    /// `kr` has given up on us for this Stop, and the person has their answer.
    late: bool,
}

impl Act<'_> {
    fn on(&self) -> On {
        match self.late {
            true => On::Stop,
            false => On::Person { person: self.asked.person },
        }
    }

    /// Whether it is still wanted. Asked again after everything that takes a while.
    fn may(&self) -> Result<(), Did> {
        if self.number.is_some_and(|number| number <= self.ways.stopped.get()) {
            return Err(no(Why::NotNow, "You stopped OpenCode before this was done."));
        }
        if self.moved.is_some_and(|moved| moved != self.shared.state().moved) {
            let why = "Another conversation came to the screen. Nothing was sent.";
            return Err(no(Why::NotNow, why));
        }
        // The phone waits no longer. `kr` stops the requests for it by itself, but not a message,
        // which can wait in its queue for as long as it likes.
        if Instant::now() >= self.asked.by {
            return Err(no(Why::NotNow, "That took too long, so nothing was sent. Try again."));
        }
        Ok(())
    }

    /// Has the one in the terminal end its screen. Nothing is typed, because a half-written line or
    /// an open box there would take the words for itself.
    async fn quit(&self) -> Did {
        let too_old = {
            let state = self.shared.state();
            state.joined && !state.quits
        };
        if too_old {
            return no(Why::Unsupported, "Quit OpenCode at the computer.");
        }
        if self.shared.ask(self.on(), Down::Quit).await { Did::Done } else { gone() }
    }

    fn api(&self) -> Result<Api, Did> {
        let state = self.shared.state();
        if state.starting {
            return Err(no(Why::NotNow, "OpenCode is still starting."));
        }
        state.api.clone().ok_or_else(gone)
    }

    async fn act(&self, wish: &Wish) -> Did {
        match wish {
            Wish::Say { text, files, now } => self.say(text, files, *now).await,
            Wish::Run { button, value } => self.run(button, value.as_deref()).await,
            Wish::SendHeld { item, .. } => queue::send(self.shared, item, self.asked.by).await,
            // OpenCode follows its own screen for these.
            _ => Did::Plain,
        }
    }

    async fn say(&self, text: &str, files: &[FileRef], now: bool) -> Did {
        let text = text.trim_end();
        if let Some((name, rest)) = slash(text) {
            if !files.is_empty() {
                let why = "A command can't take files. Send them without it.";
                return no(Why::Unsupported, why);
            }
            if matches!(name, "quit" | "exit") && rest.is_empty() {
                return self.quit().await;
            }
            return self.command(name, rest, now).await;
        }
        if text.is_empty() && files.is_empty() {
            return no(Why::Other, "There is nothing to say.");
        }
        let files: Vec<Value> = files.iter().filter_map(attached).collect();
        self.send(json!({ "text": text, "files": files }), now).await
    }

    /// A line that begins with a slash.
    async fn command(&self, name: &str, rest: &str, now: bool) -> Did {
        let known = self.shared.state().commands.iter().any(|command| command["name"] == name);
        let own = matches!(name, "new" | "compact");
        if !known && !own {
            return no(Why::Unsupported, "Use the buttons for that, or type it in Terminal.");
        }
        let session = self.shared.state().current();
        if let Some(session) = session.filter(|_| now) {
            self.shared.replaces(&session);
            let stopped = self.stop(Some(session.clone())).await;
            if !matches!(stopped, Did::Done) {
                self.shared.state().replacing.remove(&session);
                return stopped;
            }
            // Compact refuses a conversation that still works.
            self.shared.stopped(&session).await;
            if let Err(why) = self.may() {
                return why;
            }
        }
        match own {
            true => self.run(name, Some(START)).await,
            false => self.run(&format!("command/{name}"), Some(rest)).await,
        }
    }

    /// The conversation on the screen, or a new one.
    async fn session(&self, api: &Api) -> Result<String, Did> {
        let session = self.shared.state().current();
        match session {
            Some(session) => Ok(session),
            None => self.begin(api).await,
        }
    }

    /// Starts a conversation and puts it on the screen.
    async fn begin(&self, api: &Api) -> Result<String, Did> {
        let (agent, model) = {
            let state = self.shared.state();
            (state.agent.clone(), state.model.clone())
        };
        let mut body = json!({ "location": { "directory": api.folder() } });
        if !agent.is_empty() {
            body["agent"] = agent.into();
        }
        if let Some((provider, id)) = model {
            body["model"] = json!({ "providerID": provider, "id": id });
        }
        let made = api.post(self.on(), "/api/session", &body).await.map_err(failed)?;
        let id = made["id"].as_str().ok_or_else(gone)?;
        self.show(id).await;
        Ok(id.to_owned())
    }

    /// Follows a conversation, and has the screen show it unless somebody is busy with it.
    async fn show(&self, session: &str) {
        self.shared.follow(session);
        let came = self.shared.state().came;
        let desk = self.shared.cx.desk();
        // A time that is still to come is from before the clock went back.
        let ago = |time: u64| now().checked_sub(time);
        let since = |last: u64| last > came || ago(came).is_none();
        let lately = |last: u64| ago(last).is_some_and(|ago| ago < AT_DESK);
        let typed = desk.last.is_some_and(|last| since(last) && lately(last));
        if !(desk.window && typed) {
            self.shared.ask(self.on(), Down::Show { session: session.to_owned() }).await;
        }
    }

    /// Stops what OpenCode does in this conversation.
    async fn stop(&self, session: Option<String>) -> Did {
        let api = match self.api() {
            Ok(api) => api,
            Err(why) => return why,
        };
        let Some(session) = session else { return Did::Done };
        self.shared.stops(&session).await;
        let stopped = self.interrupt(&api, &session).await;
        if stopped.as_ref().is_err_and(|refused| !refused.unsure) {
            let stop = self.shared.stop_of(&session);
            self.shared.stop_is_done(stop);
        }
        did(stopped)
    }

    /// OpenCode leaves the dialog of a stopped turn standing on the screen, where it answers
    /// nothing, so what waits there is turned down first, which closes it.
    async fn interrupt(&self, api: &Api, session: &str) -> Result<Value, Refused> {
        let (permissions, forms) =
            kr_plugin::join!(api.list("/api/permission/request"), api.list("/api/form"));
        for (waiting, permission) in [(permissions, true), (forms, false)] {
            for request in waiting.unwrap_or_default() {
                let (Some(id), Some(of)) = (request["id"].as_str(), request["sessionID"].as_str())
                else {
                    continue;
                };
                // A helper of this conversation stops with it.
                if of != session {
                    let helper = api.get(&format!("/api/session/{of}")).await;
                    if !helper.is_ok_and(|helper| helper["parentID"] == session) {
                        continue;
                    }
                }
                // If somebody at the computer was first, there is nothing left to turn down.
                let path = format!("/api/session/{of}");
                let _ = match permission {
                    true => {
                        let path = format!("{path}/permission/{id}/reply");
                        api.post(self.on(), &path, &json!({ "decision": "reject" })).await
                    }
                    false => api.delete(self.on(), &format!("{path}/form/{id}")).await,
                };
            }
        }
        api.post(self.on(), &format!("/api/session/{session}/interrupt"), &json!({})).await
    }

    /// Sends a prompt. While the agent works it waits in the queue, or stops what it does now.
    async fn send(&self, mut body: Value, now: bool) -> Did {
        let api = match self.api() {
            Ok(api) => api,
            Err(why) => return why,
        };
        let session = match self.session(&api).await {
            Ok(session) => session,
            Err(why) => return why,
        };
        if let Err(why) = self.may() {
            return why;
        }
        // Whether it works right now is for OpenCode to say: what we heard may be a moment behind.
        // A queued prompt runs at once when it is idle, and there is nothing to interrupt then.
        if now {
            self.shared.replaces(&session);
            if let Err(refused) = self.interrupt(&api, &session).await {
                // Nothing is stopped, so the next stop holds what waits as any other does.
                self.shared.state().replacing.remove(&session);
                return no(Why::Other, refused.words);
            }
        }
        body["delivery"] = if now { "steer" } else { "queue" }.into();
        if let Err(why) = self.may() {
            return why;
        }
        let kept = queue::keep(self.shared, &session, body);
        match queue::give(self.shared, &api, &session, &kept, Some(self.asked.by)).await {
            Ok(()) => Did::Done,
            Err(refused) => {
                if !refused.unsure {
                    self.shared.cx.forget(&kept.id, "This wasn't sent.", true);
                }
                failed(refused)
            }
        }
    }

    /// A button.
    async fn run(&self, button: &str, value: Option<&str>) -> Did {
        let api = match self.api() {
            Ok(api) => api,
            Err(why) => return why,
        };
        let value = value.filter(|value| !value.is_empty());
        let pick = || no(Why::Other, "Pick one.");
        match button {
            "new" | "compact" if value != Some(START) && !self.shared.state().empty => {
                let new = button == "new";
                return tap_again(if new { "New conversation" } else { "Summarise" });
            }
            "new" => return self.begin(&api).await.map_or_else(|why| why, |_| Did::Done),
            "resume" => {
                let Some(other) = value else { return pick() };
                self.show(other).await;
                return Did::Done;
            }
            _ => {}
        }
        if let Some(skill) = button.strip_prefix("skill/") {
            let text = value.unwrap_or("Use this skill.");
            return self.send(json!({ "text": text, "skills": [{ "id": skill }] }), false).await;
        }
        if let Some(name) = button.strip_prefix("command/") {
            let session = match self.session(&api).await {
                Ok(session) => session,
                Err(why) => return why,
            };
            let body = json!({ "name": name, "text": value.unwrap_or_default() });
            return did(api
                .post(self.on(), &format!("/api/session/{session}/command"), &body)
                .await);
        }
        let (session, busy) = {
            let state = self.shared.state();
            let session = state.current();
            let busy = session.as_ref().is_some_and(|session| state.busy.contains(session));
            (session, busy)
        };
        let Some(session) = session else { return self.picks_first(button, value) };
        let path = format!("/api/session/{session}/{button}");
        let body = match button {
            "compact" if busy => return no(Why::NotNow, "OpenCode is working. Stop it first."),
            "compact" => json!({}),
            "model" => match value.and_then(|value| value.split_once('/')) {
                Some((provider, id)) => json!({ "model": { "providerID": provider, "id": id } }),
                None => return pick(),
            },
            "agent" => match value {
                Some(agent) => json!({ "agent": agent }),
                None => return pick(),
            },
            _ => return no(Why::Unsupported, "OpenCode has no button like that."),
        };
        did(api.post(self.on(), &path, &body).await)
    }

    /// Before the first message there is no conversation to change yet. The one that a phone's
    /// message begins gets these.
    fn picks_first(&self, button: &str, value: Option<&str>) -> Did {
        match (button, value.unwrap_or_default()) {
            ("model", value) => match value.split_once('/') {
                Some((provider, id)) => {
                    self.shared.state().model = Some((provider.to_owned(), id.to_owned()));
                }
                None => return no(Why::Other, "Pick one."),
            },
            ("agent", "") => return no(Why::Other, "Pick one."),
            ("agent", agent) => self.shared.state().agent = agent.to_owned(),
            _ => return no(Why::NotNow, "Say something first."),
        }
        self.shared.picked.notify_one();
        Did::Done
    }

    /// All of an output that a row has only the end of.
    async fn output(&self, row: &str) -> Did {
        let (running, sessions) = {
            let state = self.shared.state();
            (state.outputs.get(row).cloned(), state.shown.clone())
        };
        if let Some(text) = running {
            return Did::Text { text };
        }
        let api = match self.api() {
            Ok(api) => api,
            Err(why) => return why,
        };
        let message = row.split_once(':').map_or(row, |(message, _)| message);
        // It says nothing of which conversation it is from.
        for session in sessions.iter().rev() {
            let found = api.whole(&format!("/api/session/{session}/message/{message}")).await;
            if let Some(text) = found.ok().and_then(|message| items::whole(&message, row)) {
                return Did::Text { text };
            }
        }
        no(Why::NothingThere, "That output isn't there any more.")
    }
}

fn attached(file: &FileRef) -> Option<Value> {
    let uri = path::here().to_address(&file.path)?;
    let name = path::here().name(&file.path)?;
    Some(json!({ "uri": uri, "name": name }))
}

/// The command and what follows it in "/review the last change", but not in a path like "/tmp/a".
fn slash(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('/')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_:.".contains(c);
    (!name.is_empty() && name.chars().all(plain)).then_some((name, rest.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_command_from_a_path() {
        assert_eq!(slash("/compact"), Some(("compact", "")));
        assert_eq!(slash("/review the last one "), Some(("review", "the last one")));
        assert_eq!(slash("/tmp/a is broken"), None);
        assert_eq!(slash("a /new"), None);
    }
}

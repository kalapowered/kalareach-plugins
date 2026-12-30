// SPDX-License-Identifier: Apache-2.0

//! A Claude Code in a terminal of its own: in a pane of tmux, screen or zellij, or below anything
//! else that gives it one. The session's terminal belongs to that program, so Conversation can't
//! follow what is said there. What it asks reaches a phone all the same: its hook is enough to show
//! a question and to answer it.

use crate::asking::Asks;
use crate::follow::{Follow, Msg, how_it_ended, written};
use crate::sessions;
use kr_plugin::api::talk::What;
use kr_plugin::sync::mpsc;
use kr_plugin::time::{Duration, Instant, sleep};
use kr_plugin::{Event, Events, Hook, path, select};

/// How long one whose first hook has come may take to be seen in front.
const COMES: Duration = Duration::from_secs(1);
const SOON: Duration = Duration::from_millis(40);
/// Where an event has the folder that tells one Claude Code of a session from the others.
pub const PLACE: &str = "kr_place";

/// Where one is that isn't in front.
pub enum Place {
    /// It has a terminal of its own.
    Pane,
    /// It runs a conversation that another Claude Code shows, or it isn't known what it does: the
    /// computer alone shows it.
    Unknown,
}

impl Follow {
    /// Where this one is, once its first hook came. None: it is in front after all.
    pub async fn place(&self, hook: &Hook) -> Option<Place> {
        let config = self.config_of(hook);
        let about = sessions::of(&config, hook.about.pid).await.unwrap_or_default();
        if about.job_id.is_some() {
            return Some(Place::Unknown);
        }
        if self.process.elsewhere {
            return Some(Place::Pane);
        }
        let end = Instant::now() + COMES;
        while Instant::now() < end {
            if self.cx.front().is_some() {
                return None;
            }
            sleep(SOON).await;
        }
        Some(Place::Pane)
    }

    /// Goes on until it has ended, or until it is in front, where its whole conversation is
    /// followed. False: it has ended.
    pub async fn run_behind(
        mut self,
        first: Option<Hook>,
        mail: &mut mpsc::UnboundedReceiver<Msg>,
        events: &mut Events,
    ) -> bool {
        if let Some(first) = first {
            self.hook_behind(first).await;
        }
        loop {
            select! {
                event = events.next() => match event {
                    Some(Event::Hook(hook)) if hook.about.pid == self.process.pid => {
                        self.hook_behind(hook).await;
                    }
                    Some(Event::Hook(hook)) => hook.pass_on(),
                    Some(Event::Front) => {
                        self.close_asks();
                        return true;
                    }
                    // The session may be over while the pane goes on: then the desk asks.
                    Some(Event::Ended) | None => {
                        self.close_asks();
                        return false;
                    }
                    Some(_) => {}
                },
                message = mail.recv() => match message {
                    Some(message) => self.message(message).await,
                    None => return false,
                },
                batch = written(&mut self.lines) => match batch {
                    Some(batch) => self.take(&batch).await,
                    None => self.lines = None,
                },
            }
        }
    }

    async fn hook_behind(&mut self, hook: Hook) {
        let mut event = hook.json();
        let name = hook.about.name.clone();
        let tool = event["tool_name"].as_str().unwrap_or_default().to_owned();
        let agent = event["agent_id"].as_str().map(str::to_owned);
        // Where it began: a `cd` moves it later.
        let begins = || {
            let folder = event["cwd"].as_str().unwrap_or_default();
            let name = path::here().name(folder).filter(|_| folder != self.home);
            name.unwrap_or_default().to_owned()
        };
        let place = self.behind.clone().unwrap_or_else(begins);
        self.behind = Some(place.clone());
        event[PLACE] = place.as_str().into();
        if agent.is_none() {
            self.settings(&event);
        }
        match name.as_str() {
            "SessionStart" if matches!(event["source"].as_str(), Some("startup" | "resume")) => {
                let place = if place.is_empty() { String::new() } else { format!(" in {place}") };
                let text = format!(
                    "Claude Code runs{place}. What it asks comes here too. The rest is in Terminal."
                );
                let id = format!("claude-behind:{}", self.process.pid);
                self.cx.put(id, What::Note { text, bad: false });
            }
            "PreToolUse" => {
                self.called(agent, &tool, &event);
                self.follow_calls_in(event["transcript_path"].as_str()).await;
            }
            "PostToolUse" | "PostToolUseFailure" => {
                let call = event["tool_use_id"].as_str().unwrap_or_default();
                let how = how_it_ended(&tool, &event);
                self.settle_call(call, &agent, &tool, &event["tool_input"], &how);
            }
            "PermissionRequest" => {
                self.follow_calls_in(event["transcript_path"].as_str()).await;
                self.ask(Asks::new(hook, event));
            }
            "Stop" | "StopFailure" | "Interrupt" => self.settle_of(&None),
            "SubagentStop" => self.settle_of(&agent),
            "SessionEnd" => self.settle_all(),
            _ => {}
        }
    }
}

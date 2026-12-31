// SPDX-License-Identifier: Apache-2.0

//! One left arrow moves a conversation into Claude Code's background service. The Claude Code in
//! front only shows it from then on, or a list of all of them, and a process that isn't below it
//! runs it on. Its hooks are ours, and what the phone sends must not reach another conversation.

use crate::follow::Follow;
use crate::sessions::Process;
use crate::{screen, sessions};
use kr_plugin::api::talk::What;
use kr_plugin::process;
use kr_plugin::time::{Duration, Instant, now};
use std::collections::BTreeMap;

/// A process that turned out not to be ours is asked about again after this.
const AGAIN: Duration = Duration::from_secs(2);
/// How long something else has to be on the screen before Conversation says so.
const PASSING: Duration = Duration::from_millis(1500);

const LIST: &str = "Claude Code shows its list of conversations. Open this one in Terminal first.";
const OTHER: &str = "Claude Code shows another conversation. Open this one in Terminal first.";

#[derive(Default)]
pub struct Moved {
    /// The process in front whose conversation went into the background.
    pub viewer: Option<u32>,
    /// Where Claude Code keeps its files.
    pub config: String,
    strangers: BTreeMap<u32, Instant>,
    /// What the list and the line above the prompt call this conversation.
    name: String,
    /// What is on the screen instead of it, since when, and whether Conversation has said so.
    away: Option<(&'static str, Instant, bool)>,
}

impl Follow {
    /// Whether a hook of this process belongs to our conversation. One that runs below ours
    /// doesn't, and neither does another conversation from the list.
    pub async fn takes(&mut self, pid: u32, config: String) -> bool {
        if self.owner == Some(pid) {
            self.moved.config = config;
            return true;
        }
        if self.moved.strangers.get(&pid).is_some_and(|since| since.elapsed() < AGAIN) {
            return false;
        }
        let theirs = sessions::of(&config, pid).await.unwrap_or_default();
        let viewer = self.moved.viewer.or(self.owner);
        let shows = match viewer {
            Some(viewer) => sessions::of(&config, viewer).await.unwrap_or_default().parked_job_id,
            None => None,
        };
        let ours = match (&theirs.job_id, &shows) {
            (job, Some(shown)) => job.as_ref() == Some(shown),
            // `claude agents` and `claude attach` write nothing down about what they show. A Claude
            // Code with a conversation of its own shows that one.
            (Some(_), None) => {
                (self.moved.viewer.is_some() || !self.owner_lives().await) && self.shows(&theirs)
            }
            (None, None) => pid == self.process.pid || !self.owner_lives().await,
        };
        if !ours {
            self.moved.strangers.insert(pid, Instant::now());
            return false;
        }
        // The one that was shown before goes on without us.
        self.pass_on_asks().await;
        self.moved.viewer = match (&theirs.job_id, shows) {
            (None, _) => None,
            (Some(_), Some(_)) => viewer,
            (Some(_), None) => Some(self.process.pid),
        };
        if theirs.job_id.is_some() {
            self.moved.name = theirs.name.unwrap_or_default();
            // The same conversation in another file: nothing to say about that.
            self.path = None;
            self.calls.clear();
        }
        self.owner = Some(pid);
        self.about = None;
        self.moved.config = config;
        self.moved.strangers.clear();
        true
    }

    /// Whether the conversation of this process is the one on the screen, by its name.
    fn shows(&self, theirs: &Process) -> bool {
        let rows = self.screen.rows();
        let shown = screen::called(&rows).filter(|_| !screen::list(&rows));
        shown.zip(theirs.name.as_deref()).is_some_and(|(shown, name)| is_name(shown, name))
    }

    /// Whether the process whose hooks count still runs.
    pub async fn owner_lives(&self) -> bool {
        match self.owner {
            Some(owner) if owner == self.process.pid => !self.screen.ended.get(),
            Some(owner) => lives(owner).await,
            None => false,
        }
    }

    /// Whether this Claude Code runs in a pane, away from ours. A conversation in the background
    /// has another terminal too.
    pub async fn in_a_pane(&self, pid: u32, config: &str) -> bool {
        pid != self.process.pid
            && self.owner != Some(pid)
            && process::look(pid).await.ok().flatten().is_some_and(|process| process.elsewhere)
            && sessions::of(config, pid).await.unwrap_or_default().job_id.is_none()
    }

    /// Why what is typed wouldn't reach our conversation, as far as the screen says. While it
    /// shows neither a list nor a prompt, what it showed last still holds.
    pub async fn elsewhere(&mut self) -> Option<&'static str> {
        let rows = self.screen.rows();
        let found = if screen::list(&rows) {
            Some(Some(LIST))
        } else if screen::prompt(&rows).is_some() || screen::called(&rows).is_some() {
            let shown = screen::called(&rows).or_else(|| screen::above(&rows));
            let ours = match shown.filter(|_| self.moved.viewer.is_some()) {
                Some(shown) => self.is_called(shown).await,
                // A draft that is taller than the window hides whose conversation this is.
                None => self.moved.viewer.is_none() || !screen::hides_name(&rows),
            };
            Some((!ours).then_some(OTHER))
        } else {
            None
        };
        if let Some(found) = found {
            match (found, self.moved.away) {
                (Some(why), Some((old, ..))) if old == why => {}
                (Some(why), _) => self.moved.away = Some((why, Instant::now(), false)),
                (None, _) => self.moved.away = None,
            }
        }
        self.moved.away.map(|(why, ..)| why)
    }

    /// Something else is on the screen, as it was seen last.
    pub fn is_away(&self) -> bool {
        self.moved.away.is_some()
    }

    async fn is_called(&mut self, shown: &str) -> bool {
        if !is_name(shown, &self.moved.name) {
            // Claude Code names a conversation when it has read enough of it.
            self.read_about().await;
            let name = self.about.as_ref().and_then(|about| about.name.clone());
            self.moved.name = name.unwrap_or_default();
        }
        // Ultracode shows there only where no name does: with one, this is another conversation that
        // somebody has called so.
        let job = self.about.as_ref().and_then(|about| about.job_id.as_ref());
        let unnamed = self.moved.name.is_empty() || Some(&self.moved.name) == job;
        is_name(shown, &self.moved.name) || shown == screen::ULTRACODE && unnamed
    }

    /// Says in Conversation that the terminal shows something else, once it stays.
    pub async fn watch_shown(&mut self) {
        self.elsewhere().await;
        if let Some((why, since, said)) = &mut self.moved.away
            && !*said
            && since.elapsed() >= PASSING
        {
            *said = true;
            let text = if *why == LIST {
                "Claude Code shows its list of conversations in Terminal."
            } else {
                "Claude Code shows another conversation in Terminal."
            };
            let what = What::Note { text: text.to_owned(), bad: false };
            self.cx.put(format!("shown:{}", now()), what);
        }
    }

    /// The process in front has ended and the conversation hasn't.
    pub async fn left_behind(&self) {
        if self.moved.viewer.is_some() && self.owner_lives().await {
            let text = "The conversation goes on in the background. `claude agents` shows it.";
            let what = What::Note { text: text.to_owned(), bad: false };
            self.cx.put("claude:left", what);
        }
    }
}

/// Only a name that has no room is cut. "shop" is another conversation than "shop tests".
fn is_name(shown: &str, name: &str) -> bool {
    match shown.strip_suffix('…') {
        Some(cut) => name.trim_start().starts_with(cut.trim_end()),
        None => name.trim() == shown,
    }
}

async fn lives(pid: u32) -> bool {
    process::look(pid).await.is_ok_and(|process| process.is_some())
}

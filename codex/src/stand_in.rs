// SPDX-License-Identifier: Apache-2.0

//! `kr codex`, in the terminal. It starts a private app server, stands between it and the Codex
//! screen until that screen ends, and lets plain Codex run whenever it can't.

use crate::args::{self, Plan};
use crate::relay::{News, Relay, go_on_later};
use kr_plugin::stand_in::{Act, Frames, Happened, Side, StandIn, act, tell};
use kr_plugin::time::{Duration, Instant, sleep_until};
use kr_plugin::{Event, Events, fs, path, select};
use std::collections::BTreeMap;

/// How long the server may take to start before plain Codex runs instead. An old computer just
/// after a restart is slow, and so is a first start that a virus scanner looks at. A Codex that
/// runs without us is one that a phone can't talk to.
const READY: Duration = Duration::from_secs(10);
/// After this long, the terminal says that something is going on.
const QUIET: Duration = Duration::from_secs(2);
/// A configuration that is larger isn't one.
const CONFIG: u64 = 1 << 20;

/// `home`: Codex's own folder.
pub async fn run(about: StandIn, home: Option<&str>, mut events: Events) {
    let Some(plan) = args::plan(&about.args) else { return plain().await };
    let _ = act(Act::Go, &[]).await;
    let resume_cwd = match &plan.resume_cwd {
        Some(set) => Some(set.clone()),
        None => match home {
            Some(home) => configured_resume_cwd(home).await,
            None => None,
        },
    };
    let current = resume_cwd.as_deref() == Some("current");
    let mut relay = Relay::new(&about, &plan, !plan.folder && !current);
    let serve = Act::Serve {
        args: [vec!["app-server".to_owned()], plan.server.clone()].concat(),
        set: BTreeMap::new(),
        unset: Vec::new(),
        frames: Frames::Lines,
    };
    if act(Act::Listen { frames: Frames::WebSocket }, &[]).await.is_err()
        || act(serve, &[]).await.is_err()
    {
        return plain().await;
    }
    relay.knock();
    let mut show = Show::new(&about, plan, current);
    let begun = Instant::now();
    let mut quiet = true;
    loop {
        let event = select! {
            event = events.next() => event,
            () = sleep_until(begun + QUIET), if quiet && !show.started => {
                quiet = false;
                tell(Act::Say { text: "Starting Codex ...".to_owned() }, &[]);
                continue;
            }
            () = sleep_until(begun + READY), if !show.started => {
                // In the middle of its first start it may hold a lock that the plain Codex after it
                // would wait for. Its input closes, and it ends by itself.
                let _ = act(Act::EndServer { leave: true }, &[]).await;
                return plain().await;
            }
        };
        let Some(Event::StandIn(happened, tail)) = event else { return };
        let goes_on = match happened {
            Happened::Signal { code, .. } => {
                // In the middle of its first start it may hold a lock, as above.
                if !show.started {
                    let _ = act(Act::EndServer { leave: true }, &[]).await;
                }
                leave(code, None).await
            }
            Happened::Ended { side: Side::Screen, of, code } => show.ended(of, code).await,
            Happened::Ended { .. } => show.server_ended().await,
            other => {
                let mut goes_on = true;
                for news in relay.happened(other, &tail) {
                    goes_on = goes_on && show.hears(news).await;
                }
                goes_on
            }
        };
        if !goes_on {
            return;
        }
    }
}

async fn plain() {
    let _ = act(Act::Plain, &[]).await;
}

/// The end. It says no, as an answer to whether things go on.
async fn leave(code: i32, text: Option<String>) -> bool {
    let _ = act(Act::Leave { code, text }, &[]).await;
    false
}

/// `tui.resume_cwd` of the person's configuration.
async fn configured_resume_cwd(home: &str) -> Option<String> {
    let text = fs::read_to_string(&path::here().join(home, "config.toml"), CONFIG).await.ok()?;
    let config: toml::Table = toml::from_str(&text).ok()?;
    config.get("tui")?.get("resume_cwd")?.as_str().map(str::to_owned)
}

/// The Codex screen, which may be started again on another conversation.
struct Show {
    socket: String,
    folder: String,
    plan: Plan,
    /// An old conversation goes on in the folder that Codex is started in.
    current: bool,
    started: bool,
    /// The screen that runs now, by the request that started it.
    drawn: u64,
    /// Its words, and whether it is told the folder. Without `-C` the screen skips the question
    /// whether to trust the folder. An old conversation keeps the folder that it was saved with, so
    /// none is given where it may be another.
    words: Vec<String>,
    here: bool,
    /// What `codex resume` can go on with.
    conversation: Option<String>,
    /// A conversation has opened at some time, so the person's words may have been said.
    begun: bool,
    /// The same for the screen that runs now.
    opened: bool,
    /// Where to go back to if a screen that we started again doesn't get anywhere.
    back: Option<String>,
}

impl Show {
    fn new(about: &StandIn, plan: Plan, current: bool) -> Show {
        Show {
            socket: about.screen.clone(),
            folder: about.folder.clone(),
            words: plan.screen.clone(),
            here: !plan.folder && (current || !plan.elsewhere),
            plan,
            current,
            started: false,
            drawn: 0,
            conversation: None,
            begun: false,
            opened: false,
            back: None,
        }
    }

    /// Whether things go on, as with all that follow.
    async fn hears(&mut self, news: News) -> bool {
        match news {
            News::Ready => {
                self.started = true;
                self.draw().await
            }
            News::Conversation(id) => {
                (self.opened, self.begun) = (true, true);
                self.conversation = id;
                true
            }
            News::Restart(other) => {
                self.back = self.conversation.clone();
                self.here = !self.plan.folder && (self.current || other.is_none());
                self.words = match other {
                    None => self.plan.options.clone(),
                    Some(thread) => self.resume(thread),
                };
                self.draw().await
            }
            News::Quit => {
                let _ = act(Act::EndScreen, &[]).await;
                self.leaves(0).await
            }
        }
    }

    fn resume(&self, thread: String) -> Vec<String> {
        [self.plan.kept.clone(), vec!["resume".to_owned(), thread]].concat()
    }

    /// Starts the screen, in the place of one that runs.
    async fn draw(&mut self) -> bool {
        self.opened = false;
        let mut args = vec!["--remote".to_owned(), format!("unix://{}", self.socket)];
        if self.here {
            args.extend(["-C".to_owned(), self.folder.clone()]);
        }
        args.extend(self.words.iter().cloned());
        let draw = Act::Draw { args, set: BTreeMap::new(), unset: Vec::new() };
        match act(draw, &[]).await {
            Ok(number) => {
                self.drawn = number;
                true
            }
            Err(why) if self.begun => {
                leave(1, Some(format!("codex: it couldn't be started again ({why})"))).await
            }
            Err(_) => {
                plain().await;
                false
            }
        }
    }

    async fn ended(&mut self, of: u64, code: i32) -> bool {
        if of != self.drawn {
            return true; // another one is in its place already
        }
        // The person left it, or their terminal or system ended it.
        if code == 0 || code > 128 {
            return self.leaves(code).await;
        }
        if !self.opened
            && let Some(thread) = self.back.take()
        {
            self.words = self.resume(thread);
            self.here = !self.plan.folder && self.current;
            return self.draw().await;
        }
        if self.begun {
            return leave(code, None).await;
        }
        // An older Codex, or words or settings that only the plain one takes. Nothing was said.
        plain().await;
        false
    }

    async fn leaves(&self, code: i32) -> bool {
        let text = self.conversation.as_deref().filter(|_| code == 0).map(go_on_later);
        leave(code, text).await
    }

    async fn server_ended(&self) -> bool {
        if !self.started {
            plain().await;
            return false;
        }
        // A screen without its server only tries to reach it again and again.
        let _ = act(Act::EndScreen, &[]).await;
        if !self.begun {
            // Nothing was said, so plain Codex can take the same words.
            plain().await;
            return false;
        }
        let id = self.conversation.as_deref().unwrap_or_default();
        leave(
            1,
            Some(format!(
                "Codex stopped unexpectedly. To go on with it, run: codex resume \
            {id}"
            )),
        )
        .await
    }
}

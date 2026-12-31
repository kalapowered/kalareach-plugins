// SPDX-License-Identifier: Apache-2.0

//! What the follower looks at now and then: the screen, and what Claude Code writes down about itself.

use crate::follow::{Follow, Msg};
use crate::held::By;
use crate::{first_start, limit, page, say, screen, version};
use kr_plugin::api::talk::{SessionState, What};
use kr_plugin::time::{Duration, Instant, now};
use kr_plugin::{random, spawn};

/// How long without a single hook before Conversation says that it can't follow.
const SILENT: Duration = Duration::from_secs(20);
/// A Claude Code that hasn't asked for pastes after this long shows something else than its own
/// screens, and that may wait for a key too. One without a single hook by then may be too old.
const SLOW: Duration = Duration::from_secs(5);
/// How long it has to be written down as idle, or as busy: the word changes a moment after a hook.
const AT_REST: Duration = Duration::from_secs(3);
const AT_WORK: Duration = Duration::from_secs(1);

impl Follow {
    /// Claude Code has ended, and nothing more comes from it.
    pub async fn is_over(&mut self) {
        self.left_behind().await;
        if self.moved.viewer.is_some() && self.owner_lives().await {
            self.pass_on_asks().await;
        }
        self.close_asks();
        self.drop_waiting("Claude Code was closed before it took this.");
        self.hold_unsent();
        if !(self.moved.viewer.is_some() && self.owner_lives().await) {
            self.hold_waiting(now());
            for entry in self.reading.stop_background(now()) {
                self.cx.put(entry.id, entry.what);
            }
        }
        self.card.close(&self.cx);
        (self.yes_no, self.limit) = (None, None);
        self.watch_sign_in(&[]);
    }

    pub async fn watch(&mut self) {
        self.read_about().await;
        let rows = self.screen.rows();
        self.screen.is_still();
        self.watch_dialog(&rows);
        self.watch_limit(&rows);
        self.watch_sign_in(&rows);
        self.watch_shown().await;
        self.watch_summary(&rows);
        self.watch_connection(&rows);
        self.watch_effort(&rows);
        self.watch_ultracode(&rows);
        self.watch_work().await;
        // Shift+Tab at the desk has no hook, and only the footer says what is on.
        if !self.screen.is_typing()
            && let Some(mode) = screen::mode(&rows)
            && self.set_mode(mode)
        {
            self.palette();
        }
    }

    /// A phone can answer what is asked with a yes and a no. The question about a new folder comes
    /// before Claude Code starts.
    fn watch_dialog(&mut self, rows: &[String]) {
        let known = screen::dialog(rows);
        // Setting up, signing in and what else waits for a key come before the first hook. A phone
        // gets those, so it isn't for Conversation to say that it can't follow: also on a screen
        // under the greeting that isn't one we know.
        let waits = self.card.waits();
        let asks_first =
            known.is_some() || waits || first_start::greets(rows) && !screen::input(rows);
        // Once it is answered, the first hook has its own time to come.
        if std::mem::replace(&mut self.asks_first, asks_first) || asks_first {
            self.quiet_since = Instant::now();
        }
        let asks = known.and_then(|dialog| dialog.asks);
        let asks = asks.filter(|asks| **asks == screen::AUTO || self.connected.is_none());
        // Where another one follows at once, the first is over, and the next look finds the other.
        let asks = asks.filter(|asks| self.yes_no.as_ref().is_none_or(|(open, _)| open == asks));
        match (asks, self.yes_no.take()) {
            (Some(asks), None) => {
                // Under the id that the instance before this one asked the same under, if it did.
                let known = self.yes_no_id.take().filter(|(yes, _)| yes == asks.yes);
                let id = known.map_or_else(|| random::hex(16), |(_, id)| id);
                self.yes_no_id = Some((asks.yes.to_owned(), id.clone()));
                let settle = self.ask_yes_no(asks, id);
                self.yes_no = Some((asks, settle));
            }
            (Some(_), shown) => self.yes_no = shown,
            // Its task has ended if a phone answered it.
            (None, Some((_, settle))) => {
                self.yes_no_id = None;
                let _ = settle.send(());
            }
            (None, None) => {
                // One that was answered while kr was away won't be asked again.
                if self.connected.is_some() {
                    self.yes_no_id = None;
                }
                if self.connected.is_none() && !self.silent {
                    let quiet = self.quiet_since.elapsed();
                    if quiet > SLOW && !std::mem::replace(&mut self.version_asked, true) {
                        let (me, folder) = (self.me.clone(), self.started_in());
                        spawn(async move {
                            let why = version::too_old(&folder).await;
                            if let (Some(why), Some(me)) = (why, me.upgrade()) {
                                let _ = me.send(Msg::TooOld(why));
                            }
                        });
                    }
                    if quiet > SILENT {
                        self.is_silent(
                            "This Claude Code shows only in Terminal. Start it again to see its \
                             conversation here.",
                        );
                    }
                }
            }
        }
    }

    /// Conversation can't follow this one, and says so, unless it has connected meanwhile.
    pub fn is_silent(&mut self, why: &str) {
        if self.connected.is_none() {
            self.silent = true;
            self.cx.put("claude:connected", What::Note { text: why.to_owned(), bad: true });
        }
    }

    /// Summarising a conversation at rest takes a while, and only the screen says that it goes on.
    fn watch_summary(&mut self, rows: &[String]) {
        if screen::summarising(rows) {
            if self.working.is_none() {
                self.summarising = true;
                self.work();
                self.cx.line("Summarising the conversation");
            }
        } else if std::mem::take(&mut self.summarising) {
            // Subagents work on beside it, or the last of them has ended meanwhile, which nobody has
            // heard of.
            self.turn_over(
                self.helped.map_or(SessionState::Idle, |since| SessionState::Working { since }),
            );
        }
    }

    /// While it reaches no server, it says so only on the screen.
    fn watch_connection(&mut self, rows: &[String]) {
        let trouble = screen::tries_again(rows).filter(|_| self.working.is_some());
        if trouble != self.trouble {
            let line = trouble.as_ref().map(|why| format!("{why}. Claude Code tries again."));
            self.cx.line(line.unwrap_or_default());
            self.trouble = trouble;
        }
    }

    /// A hook tells of the effort only with the next message.
    fn watch_effort(&mut self, rows: &[String]) {
        let on = screen::effort_on(rows).filter(|on| *on != self.effort && !self.is_away());
        if let Some(on) = on {
            on.clone_into(&mut self.effort);
            self.palette();
        }
    }

    /// No hook tells of Ultracode, and it changes at the desk, by the settings and with the model.
    fn watch_ultracode(&mut self, rows: &[String]) {
        let told = self.reading.ultracode.take();
        if self.is_away() {
            return;
        }
        // A conversation may be called that.
        let called_so = || {
            let about = self.about.as_ref();
            about.and_then(|about| about.name.as_deref()) == Some(screen::ULTRACODE)
        };
        let shown = screen::ultracode(rows);
        let is = shown.filter(|on| !on || self.ultracode == Some(true) || !called_so()).or(told);
        if is.is_some() && is != self.ultracode {
            self.set_ultracode(is);
            self.palette();
        }
    }

    pub fn set_ultracode(&mut self, is: Option<bool>) {
        if self.ultracode.is_some() && self.ultracode != is {
            self.ultracode_changed = Some(Instant::now());
        }
        self.ultracode = is;
    }

    /// A hook can get lost, one that fires while the main process is away for one, and a long reply
    /// or a turn that follows an Esc at the desk has none. What Claude Code says below its prompt
    /// and writes down about itself then tells that it works, or that it has stopped.
    async fn watch_work(&mut self) {
        // Only the last instance knew that turn, and it may have ended since.
        let left = self.working.is_none() && (self.left_working || self.missed);
        let asks = !self.asks.is_empty();
        // After its answer only hooks run.
        let begins = !asks
            && self.working.is_none()
            && !self.missed
            && !self.reading.answered
            && !self.is_away()
            && self.runs();
        let rests = self.status() == Some(false);
        // The last subagent has ended, and no turn followed: such as when somebody stopped it.
        let helped = self.working.is_none() && self.helped.is_some();
        let runs = self.working.is_some() || helped;
        let silent = || self.status() == Some(true) && say::is_silent(&self.screen.rows());
        let over = left && (rests || self.missed || !self.runs() && !silent());
        let ends = !asks && (rests && runs || over);
        if !begins && !ends {
            self.differs_since = None;
            return;
        }
        let since = *self.differs_since.get_or_insert_with(Instant::now);
        if since.elapsed() <= if begins { AT_WORK } else { AT_REST } {
            return;
        }
        self.differs_since = None;
        if begins && self.holds_news() && self.reading.news {
            // It waited in the queue when the person stopped the turn, or began while nobody
            // listened, so no hook told of it.
            self.stop(By::Itself, None).await;
        } else if begins {
            self.work();
        } else {
            match (rests || self.missed || self.reading.answered) && !self.stopped {
                true => self.finished_long_ago(),
                false => self.turn_over(SessionState::Idle),
            }
        }
    }

    /// Puts whatever waits for a key on the phone, if no hook and no ask of ours says what it is.
    pub fn look_for_dialog(&mut self) {
        self.look_for_reasons();
        let stands = screen::helper_asks(&self.screen.rows());
        self.helper_asks = stands.then(|| self.helper_asks.unwrap_or_else(Instant::now));
        // While we type, for a message or a picker, what is on the screen is our doing.
        if self.screen.is_typing() {
            return;
        }
        if !self.asks.is_empty() || self.asks_without_hook() {
            self.card.close(&self.cx);
            return;
        }
        let rows = self.screen.rows();
        let waits = self.waits(&rows);
        if waits.is_some() && self.card.reads_on(self.screen.picture()) {
            return;
        }
        let last = self.card.page();
        let page = waits.and_then(|_| page::open(&rows, self.screen.cols(), last));
        match (waits, page) {
            (None, _) => self.card.close(&self.cx),
            (_, Some(page)) => self.card.reads(&self.cx, self.screen.picture(), page),
            (Some(text), None) => {
                // Before the first conversation, all that is asked stands below the greeting, also
                // where the shell's rows are still above it.
                let first = self.connected.is_none() && first_start::greets(&rows);
                let cut = limit::may_sell(&rows) || !(first || screen::top_in_view(&rows));
                self.card.look(&self.cx, self.screen.picture(), &rows, text, cut);
            }
        }
    }

    /// What to call it, if something on the screen waits for a key.
    fn waits(&self, rows: &[String]) -> Option<&'static str> {
        // Only what the person would see: a suspended one has left the terminal to the shell.
        let started = self.screen.paste() || self.born.elapsed() > SLOW;
        if self.cx.front().is_none()
            || !started
            || screen::input(rows)
            || screen::leaving(rows)
            // For a sign-in code Conversation has the page's link, a field and a button that goes
            // back. A card would add keys that do nothing there.
            || screen::asks_code(rows) && self.screen.link().is_some()
        {
            None
        } else if screen::list(rows) {
            Some("Claude Code shows its list of conversations.")
        } else {
            Some(screen::dialog(rows).map_or("", |dialog| dialog.text))
        }
    }
}

// SPDX-License-Identifier: Apache-2.0

//! What Claude Code waits for. An ask belongs to the hook process that brought it. Whoever answers
//! first wins: a phone, somebody at the desk, or Claude Code going on without it.
//!
//! A person only ever allows what they saw. So the id that the phones know says what is shown as
//! well as which hook asks: a question that reads differently is another question.

use crate::ask;
use crate::behind::PLACE;
use crate::follow::{Follow, Msg};
use crate::say;
use crate::screen;
use crate::shown::Screen;
use crate::tools;
use kr_plugin::api::Desk;
use kr_plugin::api::talk::{Answer, Ask, AskWhat, What};
use kr_plugin::sync::{mpsc, oneshot, watch};
use kr_plugin::text::short;
use kr_plugin::time::{Duration, Instant, now, sleep, timeout};
use kr_plugin::{AskTicket, Cx, Hook, HookReply, Reply, info, select, spawn};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Somebody who typed at the desk this recently is still there.
const AT_DESK: u64 = 120_000;
/// Somebody who typed has stopped for this long. Before that, the next key could answer a dialog that
/// comes up under their fingers.
const QUIET: Duration = Duration::from_secs(1);
/// That many times as long over a message that somebody has begun.
const THINKS: u32 = 3;
/// An answer that is older than this when the hook gets it isn't printed any more.
const OLD: Duration = Duration::from_secs(10);
/// How long the desk's dialog for a question may take to be drawn. Well before what waits on the
/// screen for a key gets a card of its own.
const DRAWN: Duration = Duration::from_millis(700);
const SOON: Duration = Duration::from_millis(30);
/// How long Claude Code may take to tell of a no at the desk.
const TELLS: Duration = Duration::from_secs(2);
/// A question that has waited this many milliseconds is about a call that is written down.
const AGAIN: u64 = 2000;
/// How long Claude Code waits for a hook that a person answers, in milliseconds: our own
/// `hooks.json` says so.
const PERSON: u64 = 86_400_000;
/// A hook of the person's own may allow it while the dialog is up. A phone that rang for that would
/// have nothing to ask, so a question comes there this much later.
const ALLOWS: Duration = Duration::from_millis(400);
/// How long an answer that is on its way may hold up what happens to the others.
const GIVES: Duration = Duration::from_secs(1);
/// The most of a reason that a card shows.
const REASON: usize = 2000;

/// A hook that asks, with what it asks about.
pub struct Asks {
    /// The hook's own id: it stays while the hook asks again after a restart.
    from: String,
    /// When its process started.
    since: u64,
    pid: u32,
    event: Value,
    reply: HookReply,
}

impl Asks {
    pub fn new(hook: Hook, event: Value) -> Asks {
        let Hook { about, reply, .. } = hook;
        Asks { from: about.id, since: about.since, pid: about.pid, event, reply }
    }

    /// Whether the hook has asked for this many milliseconds.
    fn has_asked_for(&self, limit: u64) -> bool {
        now().saturating_sub(self.since) >= limit
    }
}

/// An ask that waits.
pub struct Open {
    /// The hook that asks.
    from: String,
    /// The tool call that it is about, if it is known.
    call: Option<String>,
    tool: String,
    input: Value,
    /// The subagent that asks, or nothing for Claude Code itself.
    agent: Option<String>,
    item: String,
    title: String,
    detail: String,
    /// Whether the desk's dialog said why Claude Code asks, or that there is no reason.
    read: bool,
    /// Tells its task what became of it. Gone once it was decided.
    news: Option<mpsc::UnboundedSender<News>>,
}

/// The row of a question that was open when the last instance ended. Its hook may be gone by now:
/// then nobody asks again, and nothing else would tell the row that somebody answered at the desk.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    ask: String,
    call: Option<String>,
    agent: Option<String>,
    item: String,
    title: String,
    detail: String,
}

enum News {
    /// It was decided without us, with what was decided if that is known.
    Over(Option<String>),
    /// The desk says why Claude Code asks, which the card doesn't have.
    Why(String),
    /// Another instance is to ask it. Says when that has it.
    Elsewhere(oneshot::Sender<()>),
}

impl Open {
    fn settle(&mut self, how: Option<&str>) {
        if let Some(news) = self.news.take() {
            let _ = news.send(News::Over(how.map(str::to_owned)));
        }
    }
}

impl Follow {
    pub fn ask(&mut self, mut asks: Asks) {
        // Before anything waits: the call may be over by the time that the card is made.
        let waited = asks.has_asked_for(AGAIN);
        let Asks { from, since, event, .. } = &mut asks;
        let agent = event["agent_id"].as_str().map(str::to_owned);
        let tool = event["tool_name"].as_str().unwrap_or_default();
        let input = &event["tool_input"];
        let known = self.asking.get(from).cloned().or_else(|| self.call_of(&agent, tool, input));
        // One that asks again after a restart may be about a call that has ended, but not about one
        // that ended before it asked: a busy computer can bring a new one late too. A new one is about
        // a call that may not be written down yet.
        let again = waited && agent.is_none();
        let ended = || self.reading.ended_call(tool, input, *since).filter(|_| again);
        if let Some(call) = known.or_else(ended) {
            self.asking.insert(from.clone(), call.clone());
            event[CALL] = call.into();
        }
        // While a subagent in the background waits for us, the desk shows nothing of its question. For
        // somebody who is there, or with no phone that could answer, the hook ends without a word:
        // Claude Code draws its dialog, and the phones get that. But they keep one that they had before
        // a restart.
        let me = self.me.clone();
        let had = || {
            let id = card(&self.cx, &asks, &self.before_plan).id;
            self.rows.iter().any(|row| row.ask == id)
        };
        if agent.is_some() && (self.cx.no_phones() || self.is_at_desk() && !had()) {
            let (cx, screen, from) = (self.cx.clone(), self.screen.clone(), asks.from.clone());
            spawn(async move {
                let mut desk = cx.desks();
                select! {
                    () = is_quiet(&mut desk, &screen) => {
                        // They have left it since, or gone further up, and wouldn't see it.
                        if !cx.no_phones() && !shows_a_dialog(&screen) {
                            to_the_phones(&me, asks);
                        } else {
                            screen.lets_ask();
                        }
                    }
                    () = asks.reply.gone() => {}
                }
                never_asked(&me, from);
            });
            return;
        }
        // For a subagent in the background there is no dialog.
        if agent.is_some() || !ask::has_reason(&asks.event) {
            self.ask_phones(asks);
            return;
        }
        // The dialog of one with a terminal of its own isn't on this screen.
        let screen = self.behind.is_none().then(|| self.screen.clone());
        let from = asks.from.clone();
        spawn(async move {
            with_reason(screen, &me, asks).await;
            never_asked(&me, from);
        });
    }

    /// Whether somebody is at the desk, and would see a dialog there.
    fn is_at_desk(&self) -> bool {
        let desk = self.cx.desk();
        let since = desk.last.and_then(|typed| now().checked_sub(typed));
        desk.window
            && since.is_some_and(|since| since < AT_DESK)
            // The keys may be for another pane.
            && self.behind.is_none()
            // They have this session on a phone, where they can answer at once.
            && !self.cx.looked_at()
            && shows_a_dialog(&self.screen)
    }

    /// The desk shows one question at a time, so why it asks the others comes to light later.
    pub fn look_for_reasons(&mut self) {
        let unread = |open: &Open| !open.read && open.agent.is_none();
        if self.behind.is_some() || !self.asks.values().any(unread) {
            return;
        }
        let rows = self.screen.rows();
        for open in self.asks.values_mut().filter(|open| unread(open)) {
            let Some(why) = ask::reason(&rows, &open.tool, &open.input) else { continue };
            open.read = true;
            if let Some(news) = open.news.as_ref().filter(|_| !why.is_empty()) {
                let _ = news.send(News::Why(why));
            }
        }
    }

    pub fn ask_phones(&mut self, asks: Asks) {
        // Another conversation is shown since.
        if self.behind.is_none() && self.owner.is_some_and(|owner| owner != asks.pid) {
            self.asking.remove(&asks.from);
            return asks.reply.pass_on();
        }
        let call = asks.event[CALL].as_str().map(str::to_owned);
        // A hook of the person's own allowed it, or somebody at the desk was quick. Dropping the
        // hook leaves it at that.
        let over = |call: &&String| self.decided.contains(call) || self.reading.has_ended(call);
        let card = card(&self.cx, &asks, &self.before_plan);
        if let Some(call) = call.as_ref().filter(over) {
            self.asking.remove(&asks.from);
            // It was asked before a restart, and its row still waits.
            let item = format!("{call}/ask");
            self.rows.retain(|row| row.item != item);
            if self.cx.has(&item) {
                let (title, detail) = ask::headline(&card.what);
                let reply = Some("Answered at the computer".to_owned());
                self.cx.put(item, What::Asked { ask: card.id, title, detail, reply });
            }
            return;
        }
        self.put_card(call, card, asks);
    }

    /// The question reads differently than the one that was allowed: it takes its place.
    pub fn ask_again(&mut self, old: &str, asks: Asks) {
        match self.asks.get(old) {
            // Claude Code is gone.
            None => {}
            // Decided at the computer meanwhile.
            Some(open) if open.news.is_none() => {
                self.ask_over(old.to_owned(), Some("Answered at the computer".to_owned()), false);
            }
            // Not `ask_over`: the call and its row go on to the new card.
            Some(_) => {
                let call = self.asks.remove(old).and_then(|open| open.call);
                let card = card(&self.cx, &asks, &self.before_plan);
                self.put_card(call, card, asks);
            }
        }
    }

    fn put_card(&mut self, call: Option<String>, card: Ask, asks: Asks) {
        let Asks { from, event, .. } = &asks;
        let tool = event["tool_name"].as_str().unwrap_or_default().to_owned();
        let input = event["tool_input"].clone();
        let agent = event["agent_id"].as_str().map(str::to_owned);
        let id = card.id.clone();
        let (title, detail) = ask::headline(&card.what);
        // Claude Code can write the plan before this one into its transcript's line for the call.
        if tool == "ExitPlanMode"
            && let Some(call) = &call
            && let Some(plan) = input["plan"].as_str()
        {
            self.cx.put(call.clone(), What::Plan { text: plan.to_owned() });
        }
        // A question and its answer are one line of the conversation: the tool's own.
        let item = match &call {
            Some(call) if tool == "AskUserQuestion" => {
                self.reading.asked(call, &id);
                call.clone()
            }
            // Allowing a run is about that run's row, and a phone shows the two as one.
            Some(call) => format!("{call}/ask"),
            // By the hook: the same row, however often its card is made.
            None => format!("ask:{from}"),
        };
        self.rows.retain(|row| row.item != item);
        let line = What::Asked {
            ask: id.clone(),
            title: title.clone(),
            detail: detail.clone(),
            reply: None,
        };
        self.cx.put(item.clone(), line);
        let ticket = self.cx.ask(card);
        let (news, heard) = mpsc::unbounded_channel();
        let read = !ask::has_reason(event) || event[WHY].is_string();
        let news = Some(news);
        self.asking.remove(from);
        let from = from.clone();
        let agent_asks = agent.is_some();
        let open = Open { from, call, tool, input, agent, item, title, detail, read, news };
        self.asks.insert(id.clone(), open);
        let screen = self.behind.is_none().then(|| self.screen.clone());
        let helper = agent_asks.then(|| (self.cx.clone(), screen));
        spawn(wait(ticket, heard, asks, self.before_plan.clone(), id, helper, self.me.clone()));
        self.palette();
        self.keep();
    }

    /// The rows of all open questions, for the next instance.
    pub fn asked_rows(&self) -> Vec<Row> {
        // The answers to a question of Claude's are the row themselves, and the transcript has them.
        let open = self.asks.iter().filter(|(_, open)| open.call.as_ref() != Some(&open.item));
        let open = open.map(|(ask, open)| Row {
            ask: ask.clone(),
            call: open.call.clone(),
            agent: open.agent.clone(),
            item: open.item.clone(),
            title: open.title.clone(),
            detail: open.detail.clone(),
        });
        self.rows.iter().cloned().chain(open).collect()
    }

    /// Settles those that nobody asks again and that are answered.
    fn settle_rows(&mut self, over: impl Fn(&Follow, &Row) -> bool) {
        for row in std::mem::take(&mut self.rows) {
            if over(self, &row) {
                let Row { ask, item, title, detail, .. } = row;
                let reply = Some("Answered at the computer".to_owned());
                self.cx.put(item, What::Asked { ask, title, detail, reply });
            } else {
                self.rows.push(row);
            }
        }
    }

    /// What the transcript says about them.
    pub fn look_for_rows(&mut self) {
        self.settle_rows(|follow, row| {
            row.call.as_ref().is_some_and(|call| follow.reading.has_ended(call))
        });
    }

    /// The calls that are asked about, by hook, for the next instance.
    pub fn asked_calls(&self) -> BTreeMap<String, String> {
        let open = self.asks.values();
        let open = open.filter_map(|open| Some((open.from.clone(), open.call.clone()?)));
        let asking = self.asking.clone().into_iter();
        asking.filter(|(_, call)| !self.reading.has_ended(call)).chain(open).collect()
    }

    /// `phone`: a phone answered it, and Claude Code goes on with that now.
    pub fn ask_over(&mut self, ask: String, reply: Option<String>, phone: bool) {
        let Some(open) = self.asks.remove(&ask) else { return };
        let Open { call, item, title, detail, .. } = open;
        if let Some(call) = call.as_ref().filter(|_| phone) {
            self.reading.goes_on(call, now());
        }
        // That call was decided, so another one that is the same gets an ask of its own.
        self.calls.retain(|(.., running)| Some(running) != call.as_ref());
        let reply = Some(reply.unwrap_or_else(|| "Not answered".to_owned()));
        self.cx.put(item, What::Asked { ask, title, detail, reply });
        self.palette();
        self.keep();
    }

    /// The tool call that a request for permission is about. Claude Code doesn't name it, so it is
    /// the oldest one with this name and input that isn't decided and that no ask has yet: two that
    /// are the same are asked about in the order that they were made. A hook of the person's own may
    /// change the input after the call was made, so else it is the only one of this name. One that
    /// was decided before its question came here is found last.
    fn call_of(&self, agent: &Option<String>, tool: &str, input: &Value) -> Option<String> {
        let asked = |call: &str| {
            self.asks.values().any(|open| open.call.as_deref() == Some(call))
                || self.asking.values().any(|asking| asking == call)
        };
        let taken = |call: &str| asked(call) || self.decided.iter().any(|over| over == call);
        let named = || {
            let calls = self.calls.iter();
            calls.filter(|(of, name, _, call)| of == agent && name == tool && !taken(call))
        };
        if let Some((.., call)) = named().find(|(_, _, with, _)| with == input) {
            return Some(call.clone());
        }
        if agent.is_none()
            && let Some(call) = self.reading.open_call(tool, input, taken)
        {
            return Some(call);
        }
        let mut named = named();
        match (named.next(), named.next()) {
            (Some((.., call)), None) => Some(call.clone()),
            (Some(_), Some(_)) => None,
            (None, _) => {
                let mut calls = self.calls.iter().rev();
                let same = |(of, name, with, _): &&(Option<String>, String, Value, String)| {
                    of == agent && name == tool && with == input
                };
                let known = calls.find(same).map(|(.., call)| call.clone());
                // Of two that are the same, the other may be the one that waits.
                let runs = || {
                    let call = self.reading.open_call(tool, input, asked)?;
                    let other = self.reading.open_call(tool, input, |other| other == call);
                    other.is_none().then_some(call)
                };
                known.filter(|call| !asked(call)).or_else(|| runs().filter(|_| agent.is_none()))
            }
        }
    }

    /// What is asked about this call from now on comes too late.
    pub fn decided(&mut self, call: &str) {
        if self.decided.iter().any(|over| over == call) {
            return;
        }
        self.decided.push_back(call.to_owned());
        if self.decided.len() > 64 {
            self.decided.pop_front();
        }
    }

    /// A tool has run or failed, so what was asked about it is decided.
    pub fn settle_call(
        &mut self,
        call: &str,
        agent: &Option<String>,
        tool: &str,
        input: &Value,
        how: &str,
    ) {
        self.calls.retain(|(.., running)| running != call);
        self.decided(call);
        if let Some(open) = self.asks.values_mut().find(|open| open.call.as_deref() == Some(call)) {
            return open.settle(Some(how));
        }
        // An ask whose call isn't known is told by name and input, if they fit that one only.
        let mut same = self.asks.values_mut().filter(|open| {
            open.call.is_none() && open.agent == *agent && open.tool == tool && open.input == *input
        });
        if let (Some(open), None) = (same.next(), same.next()) {
            open.settle(Some(how));
        }
    }

    /// A tool that runs was allowed. The transcript says so before the tool is done.
    pub fn settle_started(&mut self, calls: &[String]) {
        // These two run while the person is asked.
        let asks = |tool: &str| matches!(tool, "AskUserQuestion" | "ExitPlanMode");
        for call in calls {
            let known = self.calls.iter().find(|(.., id)| id == call);
            let tool = known.map(|(_, tool, ..)| tool.as_str());
            if !tool.or_else(|| self.reading.tool_of(call)).is_some_and(asks) {
                self.decided(call);
            }
        }
        for open in self.asks.values_mut() {
            let runs = open.call.as_ref().is_some_and(|call| calls.contains(call));
            if runs && !asks(&open.tool) {
                open.settle(Some("Allowed"));
            }
        }
    }

    /// The asks of Claude Code itself, or of one subagent, are stale.
    pub fn settle_of(&mut self, agent: &Option<String>) {
        // Its calls are over too, also the ones that never got a result because they were refused.
        self.calls.retain(|(of, ..)| of != agent);
        self.settle_rows(|_, row| row.agent == *agent);
        self.asks.values_mut().filter(|open| open.agent == *agent).for_each(|open| {
            open.settle(None);
        });
    }

    /// The person said no at the desk, which ends the turn and whatever it asked about.
    pub fn denied_here(&mut self) {
        self.asks.values_mut().filter(|open| open.agent.is_none()).for_each(|open| {
            open.settle(Some("Denied"));
        });
    }

    pub fn settle_all(&mut self) {
        self.calls.clear();
        self.asks.values_mut().for_each(|open| open.settle(None));
    }

    /// Whoever asks goes on without the Claude Code in front, or behind another conversation there.
    /// Its own instance gets the questions, so that a phone can still answer them.
    pub async fn pass_on_asks(&mut self) {
        if self.asks.is_empty() {
            return;
        }
        let mut given = Vec::new();
        for (ask, open) in &mut self.asks {
            let Some(news) = open.news.take() else { continue };
            // Before the other instance has it: that one writes the same row again.
            let Open { item, title, detail, .. } = &*open;
            let (title, detail) = (title.clone(), detail.clone());
            let reply = Some("Asked again".to_owned());
            self.cx.put(item.clone(), What::Asked { ask: ask.clone(), title, detail, reply });
            let (gives, is_given) = oneshot::channel();
            let _ = news.send(News::Elsewhere(gives));
            given.push((ask.clone(), is_given));
        }
        for (ask, is_given) in given {
            // Otherwise a phone has answered it by now.
            if let Ok(Ok(())) = timeout(GIVES, is_given).await {
                self.asks.remove(&ask);
            }
        }
        self.palette();
        self.keep();
    }

    /// Claude Code is gone, and nothing more comes from this follower.
    pub fn close_asks(&mut self) {
        for (ask, mut open) in std::mem::take(&mut self.asks) {
            open.settle(None);
            let reply = Some("Claude Code was closed".to_owned());
            let Open { item, title, detail, .. } = open;
            self.cx.put(item, What::Asked { ask, title, detail, reply });
        }
    }
}

/// Its hook is over or its card is there: nothing waits for this one to be asked any more. After the
/// question itself, if that comes.
fn never_asked(me: &mpsc::WeakUnboundedSender<Msg>, from: String) {
    if let Some(me) = me.upgrade() {
        let _ = me.send(Msg::NotAsked(from));
    }
}

/// Until somebody presses a key in the window at the desk.
async fn is_typed_in(desk: &mut watch::Receiver<Desk>) {
    let before = desk.borrow_and_update().last;
    while desk.changed().await.is_ok() {
        if desk.borrow_and_update().last != before {
            return;
        }
    }
    std::future::pending().await
}

/// The desk shows no dialog for a subagent in the background. Until somebody comes back to it and
/// presses a key there, or until no phone is left that could answer.
async fn goes_to_the_desk(cx: &Cx, screen: Option<Screen>) {
    let (mut desk, mut still, mut phones) = (cx.desks(), cx.desks(), cx.phones());
    let comes_back = async {
        // The keys of one with a terminal of its own may be for another pane.
        let Some(screen) = &screen else { return std::future::pending().await };
        loop {
            is_typed_in(&mut desk).await;
            is_quiet(&mut desk, screen).await;
            // The phone's card stays while they only read further up.
            if shows_a_dialog(screen) {
                return;
            }
        }
    };
    let none_left = async {
        if phones.wait_for(|phones| phones.none).await.is_err() {
            return std::future::pending().await;
        }
        if let Some(screen) = &screen {
            is_quiet(&mut still, screen).await;
        }
    };
    select! {
        () = comes_back => {}
        () = none_left => {}
    }
    if let Some(screen) = &screen {
        screen.lets_ask();
    }
}

/// Whether somebody at the desk would see a dialog of Claude Code's come up: not while it is suspended,
/// where their keys are for the shell, nor further up.
fn shows_a_dialog(screen: &Screen) -> bool {
    screen.in_front() && !screen::scrolled(&screen.rows())
}

/// Until nobody has pressed one for a moment. Somebody who has begun a message may only think about its
/// next word, which a dialog that comes up under it would take for an answer.
async fn is_quiet(desk: &mut watch::Receiver<Desk>, screen: &Screen) {
    loop {
        let begun = screen::prompt(&screen.rows()).is_some_and(|held| !say::empty(&held));
        let quiet = if begun { QUIET * THINKS } else { QUIET };
        let typed = desk.borrow().last.unwrap_or_default();
        let left = quiet.saturating_sub(Duration::from_millis(now().saturating_sub(typed)));
        if left.is_zero() {
            return;
        }
        // What was typed may be on the screen by then.
        let _ = timeout(left, is_typed_in(desk)).await;
    }
}

/// Where an event has the tool call that it is about, as far as that is known.
const CALL: &str = "kr_call";
/// Where an event has what the desk's dialog says about why Claude Code asks.
const WHY: &str = "kr_why";

/// Gives the phones a question once the desk's dialog for it has been read.
async fn with_reason(screen: Option<Screen>, me: &mpsc::WeakUnboundedSender<Msg>, mut asks: Asks) {
    let began = Instant::now();
    let tool = asks.event["tool_name"].as_str().unwrap_or_default().to_owned();
    let read = |event: &Value| screen.is_none() || event[WHY].is_string();
    while began.elapsed() < if read(&asks.event) { ALLOWS } else { DRAWN } {
        if let Some(screen) = &screen
            && let Some(why) = ask::reason(&screen.rows(), &tool, &asks.event["tool_input"])
        {
            asks.event[WHY] = why.into();
        }
        select! {
            () = sleep(SOON) => {}
            () = asks.reply.gone() => return,
        }
    }
    to_the_phones(me, asks);
}

fn to_the_phones(me: &mpsc::WeakUnboundedSender<Msg>, asks: Asks) {
    if let Some(me) = me.upgrade() {
        let _ = me.send(Msg::Ask(Box::new(asks)));
    }
}

const MORE: &str = "There is more to read now. Look again.";
/// What a phone hears whose answer came after somebody at the desk had decided.
const LATE: &str = "That was answered at the computer already.";
const OLD_ANSWER: &str = "This came too late. Claude Code asks at the computer now.";

/// What a phone is shown of a request for permission now, under an id that says so. `back` is the
/// permission mode before a plan. `kr` looks itself at the files that it names, and again as the
/// answer comes.
fn card(cx: &Cx, asks: &Asks, back: &str) -> Ask {
    let event = &asks.event;
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let input = &event["tool_input"];
    // Where Claude Code is now: a `cd` moves it away from the session's folder.
    let folder = event["cwd"].as_str().unwrap_or_default();
    let suggestions = &event["permission_suggestions"];
    let mut files = ask::files(tool, input, folder);
    // A folder that Claude Code offers to work in can be a link too.
    let folders = ask::offered_folders(suggestions).into_iter();
    files.names.extend(folders.map(|folder| (folder.clone(), folder)));
    let mut what = ask::what(tool, input, suggestions, folder);
    if let AskWhat::Permission { detail, .. } = &mut what {
        // A `cd` moves where a command runs, and nothing in the command says so.
        if tools::runs_a_command(tool, input) && !folder.is_empty() && folder != cx.folder() {
            detail.push_str(&format!("\nin {folder}"));
        }
        if tool == "ExitPlanMode" {
            *detail = format!("{}\n\n{detail}", ask::after_plan(back));
        }
        // With the call itself, because a phone allows only what has been seen of that in full.
        if let Some(why) = ask::why(event, event[WHY].as_str()) {
            *detail = format!("{detail}\n\n{}", short(&why, REASON)).trim_start().to_owned();
        }
    }
    // One with a terminal of its own isn't the program of the session.
    let name = event[PLACE].as_str().map(|place| match place {
        "" => "Claude Code".to_owned(),
        place => format!("Claude Code in {place}"),
    });
    let folder = (!folder.is_empty()).then(|| folder.to_owned());
    let hook = Some(asks.from.clone());
    let id = shown_id(&asks.from, &what);
    Ask { id, name, folder, what, files: Some(files), hook }
}

/// The hook that asks and what is shown, as one number: what reads differently is another question.
fn shown_id(from: &str, what: &AskWhat) -> String {
    let shown = serde_json::to_vec(&(from, what)).expect("it is all JSON");
    // FNV-1a: the same in every version, so that a restart finds the question that is open.
    let number =
        shown.iter().fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128, |number, byte| {
            (number ^ u128::from(*byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        });
    format!("{number:032x}")
}

enum End {
    Phone(Option<Reply>),
    /// Claude Code has the phone's answer, in these words.
    Taken(String),
    /// Nobody can say whether Claude Code has it.
    Unsure(String),
    /// The phone's answer was too old by the time that it got to the hook, and the desk asks.
    TooLate,
    HookGone,
    Over(Option<String>),
    Why(String),
    Elsewhere(oneshot::Sender<()>),
    /// Somebody is at the desk again or no phone is left, and Claude Code asks at the desk.
    AtDesk,
}

impl From<Option<News>> for End {
    fn from(news: Option<News>) -> End {
        match news {
            Some(News::Why(why)) => End::Why(why),
            Some(News::Over(how)) => End::Over(how),
            Some(News::Elsewhere(given)) => End::Elsewhere(given),
            None => End::Over(None),
        }
    }
}

/// Waits for whoever decides first: a phone, or somebody at the desk. `helper`: a subagent asks, on
/// this screen if it is the session's.
async fn wait(
    mut ticket: AskTicket,
    mut heard: mpsc::UnboundedReceiver<News>,
    mut asks: Asks,
    back: String,
    id: String,
    helper: Option<(Cx, Option<Screen>)>,
    me: mpsc::WeakUnboundedSender<Msg>,
) {
    let at_desk = async {
        match helper {
            Some((cx, screen)) => goes_to_the_desk(&cx, screen).await,
            None => std::future::pending().await,
        }
    };
    // The question reads differently now, so it is another one.
    let again = |mut asks: Asks, why: String| {
        asks.event[WHY] = why.into();
        if let Some(me) = me.upgrade() {
            let _ = me.send(Msg::AskAgain { old: id.clone(), asks: Box::new(asks) });
        }
    };
    // A phone's answer comes first: what else has come by then is looked at with it, below.
    let end = select! {
        biased;
        reply = ticket.reply() => End::Phone(reply),
        news = heard.recv() => news.into(),
        () = asks.reply.gone() => End::HookGone,
        () = at_desk => End::AtDesk,
    };
    // A little early: Claude Code counts from before the hook has started to run.
    let waited_out = asks.has_asked_for(PERSON - 5000);
    // The phone that was too late hears of it only once it is written down who was faster.
    let mut late = None;
    let end = match end {
        End::Phone(Some(reply)) => {
            let yes = matches!(reply.answer, Answer::Allow { .. } | Answer::Replies { .. });
            let news = select! {
                biased;
                news = heard.recv() => Some(news.into()),
                () = asks.reply.gone() => Some(End::HookGone),
                () = std::future::ready(()) => None,
            };
            match news {
                Some(end @ (End::Over(_) | End::HookGone)) => {
                    late = Some(reply);
                    end
                }
                Some(End::Why(why)) if yes => {
                    reply.refused(MORE);
                    return again(asks, why);
                }
                _ => {
                    let event = &asks.event;
                    let tool = event["tool_name"].as_str().unwrap_or_default();
                    let (input, ways) = (&event["tool_input"], &event["permission_suggestions"]);
                    let helper = event["agent_id"].is_string();
                    let output = ask::output(&reply.answer, tool, input, ways, &back, helper);
                    let words = ask::in_words(&reply.answer);
                    let came = Instant::now();
                    match asks.reply.send(&reply, output).await {
                        Some(true) => {
                            reply.taken();
                            End::Taken(words)
                        }
                        // The hook has gone with it, and may have printed it. A no at the desk shows
                        // at once, and with a yes there the call goes on just as well. So the phone
                        // hears a moment later what became of it, rather than that nobody knows.
                        None => match timeout(TELLS, heard.recv()).await {
                            Ok(Some(News::Over(Some(how)))) => {
                                late = Some(reply);
                                End::Over(Some(how))
                            }
                            _ => {
                                reply.unsure();
                                End::Unsure(words)
                            }
                        },
                        // Claude Code reads what a hook has printed once that has ended by itself. It
                        // ends one only when the desk was faster, so then nothing was taken.
                        Some(false) => {
                            late = Some(reply);
                            match heard.try_recv() {
                                // Too late by a moment: it was the desk.
                                Ok(News::Over(how)) => End::Over(how),
                                // `kr` prints no answer that is as old as this one.
                                _ if came.elapsed() >= OLD => End::TooLate,
                                _ => End::HookGone,
                            }
                        }
                    }
                }
            }
        }
        End::Why(why) => return again(asks, why),
        End::Elsewhere(given) => {
            drop(ticket);
            asks.reply.pass_on();
            let _ = given.send(());
            return;
        }
        end => end,
    };
    let (too_late, phone) = (matches!(end, End::TooLate), matches!(end, End::Taken(_)));
    // The desk may still ask, and then a person has the question there alone.
    let lost = match &end {
        End::Phone(None) => Some("kr took it back"),
        End::Over(None) => Some("its turn was over"),
        End::AtDesk => Some("it is asked at the computer now"),
        End::HookGone if waited_out => Some("its hook waited as long as it may"),
        End::HookGone => Some("its hook ended"),
        _ => None,
    };
    if let Some(why) = lost {
        let after = now().saturating_sub(asks.since);
        info!("the question {id} is over after {after} ms without an answer: {why}");
    }
    let reply = match end {
        End::Taken(words) => Some(words),
        End::Unsure(words) => Some(format!("{words}, but it may not have arrived")),
        End::TooLate | End::Phone(_) | End::Over(None) | End::Why(_) | End::Elsewhere(_) => None,
        End::AtDesk => Some("Asked at the computer".to_owned()),
        // Claude Code also ends a hook that has waited as long as it may. Its dialog is still open
        // then, and nobody has decided.
        End::HookGone if waited_out => None,
        // Claude Code ends the hook when the person says no, or presses Esc.
        End::HookGone => {
            ticket.answered_here("Denied");
            Some("Denied at the computer".to_owned())
        }
        End::Over(Some(how)) => {
            ticket.answered_here(how.clone());
            Some(how)
        }
    };
    if let Some(late) = late {
        late.refused(if too_late { OLD_ANSWER } else { LATE });
    }
    if let Some(me) = me.upgrade() {
        let _ = me.send(Msg::AskOver { ask: id, reply, phone });
    }
}

// SPDX-License-Identifier: Apache-2.0

//! Stop, and the messages that waited then. Esc alone would run them at once, so Stop first takes
//! them back into the box, as Up does at the desk, and clears it. Where that can't be, as under a
//! dialog, it presses Esc again until nothing runs. Nothing sends them then until the person says
//! so. What it takes to send one is kept with its row.

use crate::dialog::STANDS;
use crate::follow::{Back, Follow, Msg, Now, Waiting};
use crate::say::{How, Said, UNTAKEN};
use crate::shown::{On, Screen, Turn, Wished};
use crate::transcript::Typed;
use crate::{limit, say, screen};
use kr_plugin::api::talk::Why;
use kr_plugin::api::{Did, Message, Not};
use kr_plugin::sync::{mpsc, oneshot};
use kr_plugin::time::{Duration, Instant, now, sleep};
use kr_plugin::{Cx, no, spawn};
use std::cell::Cell;

const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const ESC: &[u8] = b"\x1b";
/// Puts a half-typed line aside, and brings it back.
const STASH: &[u8] = b"\x13";

/// How long Claude Code may take to close what stood over its prompt after Esc, to begin what
/// waited, and to end a turn that a command holds up.
const CLOSES: Duration = Duration::from_millis(400);
const BEGINS: Duration = Duration::from_millis(150);
/// How long it may take to show what a key did, on a computer that is busy.
const SLOW: Duration = Duration::from_millis(1500);
const ENDS: Duration = Duration::from_secs(4);
/// How long it may take to write down what it has just taken.
const WRITES: Duration = Duration::from_secs(1);

/// Who stops Claude Code.
#[derive(Clone, Copy, PartialEq)]
pub enum By {
    Button,
    /// Esc as a key, which closes what stands over the prompt and no more.
    Key,
    /// The person, but `kr` has pressed Esc for it already. A second one could open a list.
    Host,
    /// A turn began by itself after a person's stop.
    Itself,
}

impl By {
    /// The keys for a person's Stop are ours to press. Else only what begins after it is stopped.
    fn presses(self) -> bool {
        matches!(self, By::Button | By::Key)
    }
}

enum Stopped {
    Rests,
    GoesOn,
    /// Claude Code isn't in front.
    Gone,
    /// It draws so much that no look fits, and nothing was pressed yet.
    Unpressed,
    /// Esc was pressed, and nothing says whether that has ended the turn.
    Unsure,
    /// Something else is on the screen.
    Elsewhere(&'static str),
}

pub type Follower = mpsc::WeakUnboundedSender<Msg>;

fn tell(me: &Follower, message: Msg) {
    if let Some(me) = me.upgrade() {
        let _ = me.send(message);
    }
}

/// The number of the next message that is typed.
pub fn serial() -> u64 {
    thread_local!(static SERIAL: Cell<u64> = const { Cell::new(0) });
    SERIAL.replace(SERIAL.get() + 1)
}

/// How things are, for whoever has the keyboard in hand: neither a stop nor a button that changes
/// the conversation comes between this and what is typed then.
pub async fn now_of(me: &Follower) -> Option<Now> {
    let (reply, answer) = oneshot::channel();
    tell(me, Msg::Now(reply));
    answer.await.ok()
}

/// The row of a message that didn't go to Claude Code at once.
pub struct Row {
    pub id: String,
    /// It waited for the answer to a question, and no person has sent it since.
    pub later: bool,
}

/// A message as the follower knows it while it is typed.
pub struct Told<'a> {
    me: &'a Follower,
    serial: u64,
}

impl Told<'_> {
    /// Whether all its words are in and only Enter is missing. Kept once this returns, so that a
    /// later instance never presses it for half a message, nor a second time.
    pub async fn whole(&self, whole: bool) {
        let (heard, told) = oneshot::channel();
        tell(self.me, Msg::Whole { serial: self.serial, whole, heard });
        let _ = told.await;
    }
}

/// Types a phone's message, told to the follower first, so that it knows it when Claude Code
/// writes it down.
pub async fn type_told(
    screen: &Turn,
    me: &Follower,
    row: Option<Row>,
    (text, files): (&str, &[String]),
    how: How,
) -> Said {
    let serial = serial();
    let (held, later) = (row.is_some(), row.as_ref().is_some_and(|row| row.later));
    let id = row.map(|row| row.id);
    let words = say::typed(text).trim().to_owned();
    // A command that was held, sent at rest.
    let command = held && how.idle && words.starts_with(['/', '!']);
    let files_of = files.to_vec();
    let typed = Typed { serial, id, words, files: files_of, at: now(), ..Typed::default() };
    let (heard, told) = oneshot::channel();
    tell(me, Msg::Typing(typed, heard));
    let _ = told.await;
    let submitted = screen.submitted();
    let said = say::message(screen, Some(&Told { me, serial }), text, files, how).await;
    let in_box = match said {
        Said::Sent => {
            tell(me, Msg::Sent { serial, command });
            return said;
        }
        Said::Entered => {
            // That Stop first waits until this is written down, to end it too.
            screen.let_go();
            let end = Instant::now() + ENDS;
            while Instant::now() < end {
                let submitted = screen.has_submitted(&say::tail(text), submitted);
                if submitted || !look(me).await.coming {
                    return Said::Sent;
                }
                sleep(Duration::from_millis(100)).await;
            }
            true
        }
        // A held message would be there twice, and one that was stopped isn't wanted, so the box is
        // emptied of it where that is sure.
        Said::Kept if held => !say::take_out(screen, how.idle).await,
        Said::Stopped => !say::take_out(screen, how.idle).await,
        _ => false,
    };
    let again = later && matches!(said, Said::Held | Said::Desk | Said::Late);
    tell(me, Msg::Unsent { serial, in_box, again });
    said
}

/// What waits in Claude Code's queue now, and whether it works.
async fn look(me: &Follower) -> Waiting {
    let (reply, answer) = oneshot::channel();
    tell(me, Msg::Queue(reply));
    answer.await.unwrap_or_default()
}

/// Done once the next instance would know how things are now.
pub async fn keep(me: &Follower) {
    let (kept, done) = oneshot::channel();
    tell(me, Msg::Keep(kept));
    let _ = done.await;
}

/// The same, once what a phone sent just before is written down.
async fn waiting(me: &Follower) -> Waiting {
    let end = Instant::now() + say::DRAW;
    loop {
        let waiting = look(me).await;
        if !waiting.coming || Instant::now() > end {
            return waiting;
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// What stands in the box at the desk, if it is these words: a long message shows its end, and a
/// picture alone has no words to look for. `was`: what stood there before. If that was somebody's,
/// it has to be all of the words, or a draft that ends the same would count.
fn in_box(screen: &Screen, words: &str, was: Option<&str>) -> Option<String> {
    let words = say::typed(words);
    let end = say::tail(&words);
    let clean = was.is_none_or(say::empty);
    let these = |held: &String| match end.is_empty() {
        true => clean && held.contains("[image#"),
        false if clean => held.ends_with(&end) || say::pasted_in(held),
        false => was != Some(held) && held.strip_prefix('❯') == Some(&say::packed(&words)),
    };
    screen::prompt(&screen.rows()).filter(these)
}

/// Takes what waits into the box, as Up does at the desk. Gives what the box shows then.
async fn take_back(screen: &Turn, me: &Follower, waits: &Waiting) -> Option<String> {
    let last = waits.queued.last()?;
    if !screen.press(UP).await {
        return None;
    }
    // Claude Code writes down each message that it takes back.
    let until = Instant::now() + say::DRAW;
    while Instant::now() < until {
        sleep(Duration::from_millis(100)).await;
        let now = look(me).await;
        // It began them before the key came, which then only recalls the last one.
        if now.left > waits.left {
            break;
        }
        if now.queued.is_empty()
            && let Some(back) = in_box(screen, last, None)
        {
            return Some(back);
        }
    }
    // Up did something else, such as recall an earlier message: undo it.
    screen.press(DOWN).await;
    None
}

/// Whether there is something for an Esc to end. At rest two of them open the list of what to go
/// back to, so only a person's first may go where that isn't sure. What just began takes a moment
/// to show.
async fn has_work(screen: &Screen, me: &Follower, by: By, first: bool) -> bool {
    let until = Instant::now() + CLOSES;
    loop {
        let now = look(me).await;
        // The person has said something meanwhile.
        if !by.presses() && !now.halted {
            return false;
        }
        // An Esc would end the wait for a limit. A turn that has only just begun says so in a moment.
        let rows = screen.rows();
        if limit::only_waits(&rows) || now.limited && !say::turns(&rows) {
            if !now.works || Instant::now() > until {
                return false;
            }
            sleep(Duration::from_millis(50)).await;
            continue;
        }
        // Twice in a row, such as from two phones, is too much where it isn't sure.
        let unsure = !now.rests || now.coming || !screen::input(&screen.rows());
        let unsure = first && !now.just && unsure;
        if now.works || now.begun.is_some() || unsure {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(50)).await;
    }
}

const IN_AGENT: &str =
    "Claude wasn't stopped: a subagent is open in Terminal. Choose \"main\" there first.";

/// What an Esc came to.
enum After {
    Rests,
    /// It only closed something in front of the work, or Claude Code went on with what waited.
    Again,
    GoesOn,
    Unsure,
}

/// `over`: something stood over the prompt. `before`: how things were. `was`: what stood in the
/// box.
async fn after_esc(
    screen: &Screen,
    me: &Follower,
    over: bool,
    before: &Waiting,
    was: Option<&str>,
) -> After {
    let pressed = Instant::now();
    loop {
        sleep(Duration::from_millis(50)).await;
        let now = look(me).await;
        let back = now.begun.as_ref().and_then(|last| in_box(screen, last, was));
        // The next turn: for what waited, or because work in the background has ended.
        let unasked = now.unasked > before.unasked;
        let rests = !now.works && !now.unsure;
        let quiet = rests && now.queued.is_empty() && now.begun.is_none() && !unasked;
        if back.is_some() || quiet {
            return After::Rests;
        }
        let since = pressed.elapsed();
        if (now.left > before.left || unasked) && since > BEGINS {
            return After::Again;
        }
        // What still waits may take longer to begin on a computer that is busy.
        let calm = if now.queued.is_empty() { CLOSES } else { SLOW };
        if since > calm && rests {
            return After::Rests;
        }
        // Not before the key has done something: the next one would come too late, and be one of
        // two at rest.
        let closed = screen::input(&screen.rows());
        if over && since > if closed { calm } else { SLOW } {
            return After::Again;
        }
        if since > ENDS {
            return if now.unsure { After::Unsure } else { After::GoesOn };
        }
    }
}

/// Stops Claude Code, and what waited doesn't run after it.
async fn stop_all(
    screen: &Turn,
    me: &Follower,
    // Whether the phones can show a held message as one: an app from before shows it as one that
    // waits, with no way to send it. And whether it may say no to a subagent's question.
    (by, draft, holds, may): (By, bool, bool, bool),
    back: &mut Back,
) -> Stopped {
    let mut now = waiting(me).await;
    // What somebody types from here on can stand in the box with what comes back into it, where the
    // sign of a paste looks like any other. Then all of it is theirs.
    let keys = screen.desk().keys;
    let ours = |_: &[String]| screen.desk().keys == keys;
    // Claude Code takes what still waits after an Esc, one after another or all at once, also the
    // news of what ended in the background. Stopped again before it has answered, it puts a
    // person's words back into the box.
    let mut most = now.queued.len() + 5;
    // What began by itself may only be stopped, by the key that stops.
    let person = by.presses();
    let (mut boxed, mut aside, mut up, mut first) = (None, false, person, person);
    let mut pressed = by == By::Host;
    let stopped = loop {
        // The person has said something meanwhile, and that turn is theirs.
        if !by.presses() && !now.halted {
            break Stopped::Rests;
        }
        let rows = screen.rows();
        let asks = |rows: &[String]| !may && screen.helper_asks(rows);
        if asks(&rows) {
            break Stopped::GoesOn;
        }
        let over = !screen::input(&rows);
        // Under a dialog nobody sees the box, and the keys at the desk tell whether it is empty.
        let mut was = screen::prompt(&rows).or_else(|| draft.then(String::new));
        // Where a dialog takes the keys, Up moves in it. What can't all be held stays with Claude
        // Code, which has more of it than kr.
        if !over && up && now.keeps && !now.queued.is_empty() {
            up = false;
            // What somebody left in the box at the desk is put aside and stays. Where a draft is
            // put aside already that would lose it, and then nothing can come back into the box.
            let theirs = was.as_deref().is_some_and(|held| !say::empty(held));
            if theirs && !say::stashed(&rows) {
                if !screen.press(STASH).await {
                    break Stopped::Gone;
                }
                aside = true;
                sleep(Duration::from_millis(150)).await;
                was = screen::prompt(&screen.rows());
            }
            if was.as_deref().is_none_or(say::empty) {
                let all = say::packed(&now.queued.concat());
                boxed = take_back(screen, me, &now).await;
                // Before the Esc: with words in the box nothing there says that a turn runs.
                if holds
                    && boxed.is_some()
                    && say::erase(screen, boxed.clone(), Some(all), ours).await.is_ok()
                {
                    boxed = None;
                }
                now = look(me).await;
            }
        }
        // As a key it goes where the person sends it.
        let key = first && by == By::Key;
        let after = if pressed {
            // What came of it: only another turn, or none that has ended, takes another one.
            match after_esc(screen, me, over, &now, was.as_deref()).await {
                After::Rests => After::Rests,
                After::Again | After::GoesOn | After::Unsure => After::Again,
            }
        } else if !key && !has_work(screen, me, by, first).await {
            // There nothing says whether it only waits for the limit, and that an Esc would end.
            if now.limited && now.works && screen.vim().is_some() {
                break Stopped::Unsure;
            }
            After::Rests
        } else if !key && screen.vim().is_some() && !screen.is_in_agents() {
            // With Vim keys the first Esc only leaves INSERT, and then the footer says what runs. What
            // stands over the prompt takes it before that.
            let covered = |rows: &[String]| {
                !screen::reads_paste(rows)
                    && (screen::mode(rows).is_none() || screen::panel(rows).is_some())
            };
            let was_covered = covered(&rows);
            let same = |rows: &[String]| screen.vim().is_some() && !asks(rows);
            let left = screen.press_on(ESC, same).await;
            most -= 1;
            if !screen.in_front() {
                break Stopped::Gone;
            }
            // Somebody at the desk may have left it just now.
            if most == 0 || left.is_err() && screen.vim().is_some() {
                break Stopped::GoesOn;
            }
            let went = |rows: &[String]| screen.vim().is_none() || was_covered && !covered(rows);
            // Another one before Claude Code has read this one could be one too many.
            if !screen.until(ENDS, went).await {
                break Stopped::GoesOn;
            }
            continue;
        } else {
            let waits = |rows: &[String]| !key && limit::only_waits(rows);
            let list = screen::list(&rows);
            let same = |rows: &[String]| screen::list(rows) == list && !waits(rows) && !asks(rows);
            match screen.press_on(ESC, same).await {
                Ok(()) => after_esc(screen, me, over, &now, was.as_deref()).await,
                // Somebody at the desk went there just now. `kr` mustn't press it either.
                Err(_) if screen.is_in_agents() => {
                    most -= 1;
                    if most > 0 && screen.leaves_agents().await {
                        continue;
                    }
                    break Stopped::Elsewhere(IN_AGENT);
                }
                Err(_) if asks(&screen.rows()) => break Stopped::GoesOn,
                // The turn is over, and an Esc would only end the wait for the limit.
                Err(_) if waits(&screen.rows()) => After::Rests,
                // `kr` would press it without a look, and somebody may be opening an agent.
                Err(_) if !key && screen::agents(&screen.rows()).is_some() => {
                    break Stopped::GoesOn;
                }
                Err(Not::Screen | Not::Late) if first => break Stopped::Unpressed,
                Err(_) => break Stopped::Gone,
            }
        };
        (first, pressed, most) = (false, false, most - 1);
        now = look(me).await;
        match after {
            After::Again if most > 0 => {}
            After::Unsure => break Stopped::Unsure,
            After::Again | After::GoesOn => break Stopped::GoesOn,
            After::Rests => {
                if boxed.is_none() {
                    let last = now.begun.as_ref();
                    boxed = last.and_then(|last| in_box(screen, last, was.as_deref()));
                }
                break Stopped::Rests;
            }
        }
    };
    if boxed.is_some() {
        *back = Back::InBox;
        // These words are the person's now: the next message mustn't take them for its own.
        *screen.last.borrow_mut() = None;
        let rests = matches!(stopped, Stopped::Rests);
        if holds && now.keeps && rests {
            // So that it doesn't read them as one with the Esc.
            sleep(CLOSES).await;
            if say::erase(screen, boxed, None, ours).await.is_ok() {
                *back = Back::Held;
            }
        }
    }
    // Where something stands in the box, this key would put that aside and lose what is aside.
    if aside && screen::prompt(&screen.rows()).is_some_and(|held| say::empty(&held)) {
        screen.press(STASH).await;
    }
    stopped
}

impl Follow {
    /// Stops Claude Code, and nothing that waits runs after it. `wish`: the person's, unless a turn
    /// that began by itself is stopped.
    pub async fn stop(&mut self, by: By, wish: Option<Wished>) {
        // On the full screen the person sees the list or the agent, and there it is only a key.
        if by == By::Key && self.screen.is_in_agents() {
            return wish.map_or((), |wish| wish.say(Did::Plain));
        }
        // With Vim keys it leaves INSERT, and stops nothing.
        let closes = by == By::Key
            && (self.screen.vim().is_some()
                || screen::panel(&self.screen.rows()).is_some()
                || self.elsewhere().await.is_some());
        let counts = by != By::Itself && !closes;
        if counts {
            self.stops += 1;
            self.screen.halts.set(self.stops);
            // Also while only subagents work: a report of theirs may begin a turn just now. And for a
            // turn that only the last instance knew.
            let works = self.working.is_some() || self.left_working || self.helped.is_some();
            if works || !self.asks.is_empty() {
                self.halts();
            }
            self.drop_waiting(UNTAKEN);
            self.hold_later();
            self.keep();
        }
        let (halts, number) = (self.holds_news(), self.stops);
        // One that has only just come up waits for its own answer, though Claude Code goes on then:
        // nobody has seen it yet.
        let may = match by {
            By::Button => self.helper_asks.is_some_and(|since| since.elapsed() >= STANDS),
            By::Key | By::Host => true,
            By::Itself => false,
        };
        let (screen, me, holds) = (self.screen.clone(), self.me.clone(), self.cx.shows_held());
        spawn(async move {
            // Nothing else is being typed once this has the keyboard, and then it is known what
            // waits.
            let turn = match &wish {
                Some(wish) if by.presses() => screen.turn_for(wish).await,
                _ => screen.turn(On::Stop).await,
            };
            let turn = turn.map(Turn::at_once);
            let stopped = match turn {
                None if screen.is_in_agent() => Stopped::Elsewhere(IN_AGENT),
                None => Stopped::Gone,
                // The person sees what it closes, maybe before we do.
                Some(screen) if closes => match screen.press_on(ESC, |_| true).await {
                    Ok(()) => Stopped::Rests,
                    Err(_) => Stopped::Gone,
                },
                Some(screen) => match now_of(&me).await {
                    None => Stopped::Gone,
                    // Its keys would reach another conversation, or close the list.
                    Some(Now { elsewhere: Some(why), .. }) => Stopped::Elsewhere(why),
                    Some(now) => {
                        let mut back = Back::Begun;
                        tell(&me, Msg::Taking { halts: halts && by != By::Itself });
                        let how = (by, now.draft, holds, may);
                        let stopped = stop_all(&screen, &me, how, &mut back).await;
                        let rests = matches!(stopped, Stopped::Rests);
                        tell(&me, Msg::Took { back, rests });
                        stopped
                    }
                },
            };
            if counts {
                // Where we couldn't press the key, `kr` does, and that Stop counts too.
                let rests = matches!(stopped, Stopped::Rests | Stopped::Unpressed);
                tell(&me, Msg::Stopped { number, rests });
            }
            let Some(wish) = wish else { return };
            wish.say(match stopped {
                Stopped::Rests => Did::Done,
                Stopped::Unpressed => Did::Plain,
                Stopped::GoesOn => no(Why::NotNow, "Claude Code still works. Tap Stop again."),
                Stopped::Unsure => no(
                    Why::NotNow,
                    "It isn't clear whether Claude Code has stopped. Look in Terminal.",
                ),
                Stopped::Gone => no(Why::Gone, "Claude Code isn't in front now."),
                Stopped::Elsewhere(why) => no(Why::NotNow, why),
            });
        });
    }

    /// Settles what was being typed as the last instance ended, once Claude Code has had the time to
    /// write it down.
    pub fn finish_left(&mut self) {
        if self.left.is_empty() || self.born.elapsed() < WRITES || self.cx.front().is_none() {
            return;
        }
        let left = std::mem::take(&mut self.left);
        let typed = self.reading.typed.iter().filter(|typed| !typed.taken);
        let left = typed.filter(|typed| left.contains(&typed.serial)).cloned().collect();
        spawn(finish(self.screen.clone(), self.me.clone(), left));
    }

    /// "Send" on a held message: Claude Code takes it at once, or queues it if it works again. It is
    /// held again where that fails.
    pub async fn send_held(&mut self, id: String, wish: Wished) {
        if let Some(why) = self.held().await {
            self.cx.hold(&id);
            return wish.say(no(Why::NotNow, why));
        }
        let (cx, screen, me) = (self.cx.clone(), self.screen.clone(), self.me.clone());
        let stops = self.stops;
        // It isn't one of those that go in by themselves.
        self.sending_later = true;
        spawn(async move {
            let got = match screen.turn_with(&id, &wish).await {
                Some(screen) => {
                    let row = Row { id: id.clone(), later: false };
                    claimed(&cx, &screen, &me, row, stops).await
                }
                None => Err(screen.no_turn()),
            };
            if got.is_err() && cx.waiting(&id).is_some() {
                cx.hold(&id);
            }
            wish.say(got.map_or_else(|why| why, say::did));
            tell(&me, Msg::LaterSent);
        });
    }

    /// Claude Code has its answer, and the first message that waited for that comes now.
    pub fn send_later(&mut self, id: String) {
        let (cx, screen, me) = (self.cx.clone(), self.screen.clone(), self.me.clone());
        let stops = self.stops;
        spawn(async move {
            let sent = match screen.turn(On::Message { item: id.clone() }).await {
                Some(screen) => {
                    let row = Row { id: id.clone(), later: true };
                    claimed(&cx, &screen, &me, row, stops).await.is_ok()
                }
                // It goes on waiting, unless the way to Claude is only for a person to go.
                None => !screen.is_in_agent(),
            };
            // Nobody waits to hear of it: one that can't be sent has a held message's buttons.
            if !sent {
                cx.hold(&id);
            }
            tell(&me, Msg::LaterSent);
        });
    }
}

/// Types a message that waited or was held, if it may be sent now.
async fn claimed(cx: &Cx, screen: &Turn, me: &Follower, row: Row, stops: u64) -> Result<Said, Did> {
    let now = now_of(me).await;
    if now.as_ref().is_some_and(|now| now.stops != stops) {
        return Err(no(Why::NotNow, UNTAKEN));
    }
    let Some(Now { conversation: Some(conversation), elsewhere: None, draft, idle, .. }) = now
    else {
        let text = "Claude Code is in another conversation, so this wasn't sent.";
        return Err(no(Why::NotNow, text));
    };
    // A Stop holds it, and then only a person sends it.
    if row.later && cx.is_held(&row.id) {
        return Err(no(Why::NotNow, UNTAKEN));
    }
    let message = cx.claim(&row.id, &conversation)?;
    let files = files_of(&message);
    let what = (message.said.text.as_str(), files.as_slice());
    let how = How { draft, idle, now: false };
    Ok(type_told(screen, me, Some(row), what, how).await)
}

/// What the instance before this one was typing as it ended, and Claude Code hasn't written down.
async fn finish(screen: Screen, me: Follower, left: Vec<Typed>) {
    for typed in left {
        let Typed { serial, id, words, conversation, desk, at, whole, .. } = typed;
        let ours = |now: &Now| {
            let there = screen.desk();
            let quiet = there.keys == desk && there.last.is_none_or(|last| last <= at);
            quiet && conversation.is_some() && now.conversation == conversation
        };
        let Some(item) = id else {
            // Its phone has heard that it should try again. The next message empties the box first.
            let there = screen::prompt(&screen.rows());
            let ours = now_of(&me).await.is_some_and(|now| ours(&now));
            if ours && say::stands(&there, &words).is_some() {
                *screen.last.borrow_mut() = there;
            }
            tell(&me, Msg::Unsent { serial, in_box: false, again: false });
            continue;
        };
        let said = match (screen.turn(On::Message { item }).await, now_of(&me).await) {
            (Some(screen), Some(now)) if now.elsewhere.is_none() => {
                let told = whole.then_some(Told { me: &me, serial });
                say::finish(&screen, &words, now.idle, ours(&now), told).await
            }
            _ => Said::Held,
        };
        tell(
            &me,
            match said {
                Said::Sent => Msg::Sent { serial, command: words.starts_with(['/', '!']) },
                _ => {
                    let in_box = matches!(said, Said::Kept | Said::Entered);
                    Msg::Unsent { serial, in_box, again: false }
                }
            },
        );
    }
}

/// The files of a message that waits, as the phone sent them.
fn files_of(message: &Message) -> Vec<String> {
    message.said.files.iter().map(|file| file.path.clone()).collect()
}

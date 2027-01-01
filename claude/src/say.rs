// SPDX-License-Identifier: Apache-2.0

//! A message from a phone, typed into Claude Code as somebody at the desk would.

use crate::held::Told;
use crate::screen::{self, Vim};
use crate::shown::Turn;
use kr_plugin::api::talk::Why;
use kr_plugin::api::{Did, Not, Os, Typed};
use kr_plugin::time::{Duration, Instant, sleep};
use kr_plugin::{no, path};
use std::cell::Cell;

/// How long Claude Code may take to draw what was typed.
pub const DRAW: Duration = Duration::from_secs(2);
/// How long it may take to clear its prompt once it has Enter.
const TAKE: Duration = Duration::from_secs(5);
/// The same for a picture, until Claude Code has read it.
const READS: Duration = Duration::from_secs(20);
/// The same for what ends it. It says nothing until then, and may need a while.
const LEAVE: Duration = Duration::from_secs(20);
/// How long it may take to draw the rest of a prompt that is drawn by halves.
const HALF: Duration = Duration::from_millis(500);
/// How often the prompt is looked at anew where it changed just before Enter.
const LOOKS: u8 = 3;
const LEAVES: [&str; 8] = ["/exit", "/quit", "exit", "quit", ":q", ":q!", ":wq", ":wq!"];
/// How long `kr` may take to see that something else is in front.
const SEES: Duration = Duration::from_millis(500);
/// What a phone hears of a message that Stop came before.
pub const UNTAKEN: &str = "You stopped Claude Code before it took this.";

/// Ctrl+U deletes back to the start of the line, and from there the break before it: so many are
/// enough for twenty lines, and many more in one go are taken for a paste. In Vim's normal mode the
/// cursor stands on the last letter, and Ctrl+K takes that. In an empty prompt they do nothing, where
/// Ctrl+C stops all agents that work in the background.
const ERASE: [u8; 40] = {
    let mut keys = [0x15; 40];
    keys[39] = 0x0b;
    keys
};

/// Words of the dialogs that can open while a message is typed: the rest of it would answer them.
const DIALOG: [&str; 4] = ["Esc to cancel", "Enter to confirm", "Enter to select", "\u{276f} 1. "];

/// The same of the list of the agents, where somebody at the desk can go meanwhile: an "x" there
/// stops one.
const AGENTS: [&str; 2] = ["↑/↓ to select", "enter to view"];

/// What became of a message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    /// Claude Code took it from its prompt.
    Sent,
    /// The words are still in the prompt, unsent.
    Kept,
    /// Something else was in front, so nothing was typed.
    Held,
    /// Somebody's unsent words stand in the prompt and couldn't be put aside: nothing was typed.
    Occupied,
    /// Somebody types at the desk at this moment: nothing was typed.
    Desk,
    /// It took too long, and nothing was typed.
    Late,
    /// Claude Code ended or stopped reading midway, and the rest was thrown away.
    Cut,
    /// The person pressed Stop while this was typed.
    Stopped,
    /// The same just after Enter: nobody has seen yet whether Claude Code took it.
    Entered,
}

/// How things are as a message is typed.
#[derive(Clone, Copy, Default)]
pub struct How {
    /// Somebody typed at the desk since the last message.
    pub draft: bool,
    /// No turn runs.
    pub idle: bool,
    /// Don't wait for what Claude Code does at the moment.
    pub now: bool,
}

/// Types a message and sends it. Every key goes to Claude Code alone: once it has ended or left the
/// terminal to another program, the rest is dropped, or a shell would run it.
pub async fn message(
    screen: &Turn,
    told: Option<&Told<'_>>,
    text: &str,
    files: &[String],
    how: How,
) -> Said {
    let How { draft, idle, now } = how;
    // A picture that is read only now would come into the box beside this message.
    let read = |rows: &[String]| !screen::reads_paste(rows);
    if !screen.until(READS, read).await {
        return if screen.is_stopped() { Said::Stopped } else { Said::Late };
    }
    // A key at the desk from here on can add to the message.
    screen.drawn().await;
    let keys = screen.desk().keys;
    // Something may have come up while this waited for its turn at the keyboard.
    if !screen::input(&screen.rows()) {
        return Said::Held;
    }
    let rows = screen.rows();
    if screen::command_prompt(&rows) || screen.vim() == Some(Vim::Visual) {
        return Said::Occupied;
    }
    let named = |rows: &[String]| screen::named(rows).map(str::to_owned);
    let (name, hidden) = (named(&rows), screen::hides_name(&rows));
    // Where a tall prompt hides the name or leaves less of it, it is the same conversation while
    // nobody types.
    let still = || screen.desk().keys == keys;
    let here = |rows: &[String]| {
        is_here(rows, name.as_deref(), still())
            || (hidden || screen::hides_name(rows)) && still() && takes(rows)
    };
    let mut there = screen::prompt(&rows);
    let ours = screen.last.borrow().clone();
    // Claude Code puts a message back into its prompt when a hook of the person's blocks it, and what
    // Claude hasn't answered yet when somebody stops it. This one would be added to it. So the
    // prompt is emptied, but only at rest and only while it is exactly what was said. The sign of a
    // paste or a picture may stand for something of the person's own.
    let unheard: String = screen.unheard.borrow().iter().map(|(_, text)| text.as_str()).collect();
    let is_unheard = |held: &str| {
        !unheard.is_empty() && !empty(held) && !pasted_in(held) && is_only(held, &unheard, &[])
    };
    let returned = there.is_some() && there == ours || there.as_deref().is_some_and(is_unheard);
    let clear = returned && !draft && idle && !turns(&rows);
    // A draft that the person put aside with Ctrl+S themselves: another Ctrl+S would bring it back
    // under the message, or lose it for a line that stands there. So bring it back first, and it
    // is theirs like any other line.
    if !clear && stashed(&rows) {
        if !there.as_deref().is_some_and(empty) {
            return Said::Occupied;
        }
        if let Err(why) = screen.press_on(b"\x13", here).await {
            return untyped(why);
        }
        sleep(Duration::from_millis(150)).await;
        there = screen::prompt(&screen.rows());
    }
    let mut aside = false;
    if clear {
        if let Err(why) = erase(screen, there.clone(), None, here).await {
            return untyped(why);
        }
        screen.unheard.borrow_mut().clear();
    } else if there.as_deref() != Some("❯") {
        // Whatever stands there is somebody's, or an example that Claude Code shows in an empty
        // prompt, where this key does nothing. Ctrl+S puts it aside, and Claude Code brings it
        // back after the message.
        if let Err(why) = screen.press_on(b"\x13", here).await {
            return untyped(why);
        }
        sleep(Duration::from_millis(150)).await;
        // With more rows than are in view it is no example, so the key does something.
        let tall = |held: &str| held.starts_with(screen::MORE);
        let gone = |rows: &[String]| !screen::prompt(rows).as_deref().is_some_and(tall);
        if there.as_deref().is_some_and(tall) && !screen.until(DRAW, gone).await {
            return Said::Occupied;
        }
        let left = screen::prompt(&screen.rows());
        if left.as_deref().is_some_and(pasted_in) {
            return Said::Occupied;
        }
        aside = left != there;
    }
    // Now all of it is in view.
    let shown = named(&screen.rows());
    if (hidden || shown != name) && !still() {
        return Said::Desk;
    }
    let name = shown.or(name);
    let here = |rows: &[String]| {
        is_here(rows, name.as_deref(), still())
            || screen::hides_name(rows) && still() && takes(rows)
    };
    // There the words would be a command of the person's shell, waiting for their Enter.
    if screen::command_prompt(&screen.rows()) {
        return Said::Occupied;
    }
    if let Err(why) = inserts(screen, here).await {
        if aside {
            bring_back(screen).await;
        }
        let theirs = why == Not::Screen && here(&screen.rows());
        return if theirs { Said::Desk } else { untyped(why) };
    }
    let reads = Cell::new(false);
    for file in files {
        // As a file that is dragged in, so that a picture is attached.
        let pasted = format!("\x1b[200~{} \x1b[201~", dragged(file, path::here().0));
        if screen.press_on(pasted.as_bytes(), here).await.is_err() {
            return Said::Cut;
        }
        sleep(Duration::from_millis(150)).await;
        reads.set(reads.get() || screen::reads_paste(&screen.rows()));
    }
    let words = typed(text);
    let before = screen::prompt(&screen.rows());
    // With no key at the desk it is Claude Code that writes there: what it suggests, or how to take
    // back what waits.
    let ready = |rows: &[String]| {
        let now = screen::prompt(rows);
        let same = now == before || now.as_deref().is_some_and(empty);
        here(rows) && screen.takes_words() && (same || screen.desk().keys == keys)
    };
    // What somebody typed since would be sent with it, or sends itself with their Enter.
    let added = || {
        let bare = before.as_deref().is_none_or(empty);
        screen.desk().keys != keys && !bare && (aside || before != there)
    };
    if files.is_empty() && added() {
        return Said::Desk;
    }
    // `kr` compares them without the case and the spaces.
    let ours = packed(&words);
    let unless = DIALOG.iter().chain(&AGENTS).filter(|dialog| !ours.contains(&packed(dialog)));
    let unless = unless.map(|dialog| (*dialog).to_owned()).collect();
    // A line break is Ctrl+J, which starts a new line and sends nothing.
    match screen.write(&words, unless, ready).await {
        Typed::Read => {}
        Typed::No { why } if files.is_empty() => {
            let rows = screen.rows();
            let theirs = screen.is_in_agents() || here(&rows) && !ready(&rows);
            if aside {
                bring_back(screen).await;
            }
            return if theirs && why == Not::Screen { Said::Desk } else { untyped(why) };
        }
        Typed::No { why: Not::Screen | Not::Desk } => return kept(screen).await,
        Typed::Part { .. } => {
            // So that the box can be emptied of it, where nothing else stands there.
            sleep(Duration::from_millis(150)).await;
            let part = |held: &String| {
                let (there, words) = (bare(held), packed(&words));
                let is = match held.starts_with(screen::MORE) {
                    true => words.contains(there),
                    false => words.starts_with(there),
                };
                !there.is_empty() && is
            };
            *screen.last.borrow_mut() = screen::prompt(&screen.rows()).filter(part);
            return kept(screen).await;
        }
        _ => return Said::Cut,
    }
    if let Some(told) = told {
        told.whole(true).await;
    }
    // While it reads a picture there is time to take words out at the desk.
    let whole = |held: &str| {
        !reads.get() || held.starts_with(screen::MORE) || held.contains(&packed(&words))
    };
    let ours =
        |held: &str| screen.desk().keys == keys || is_only(held, &words, files) && whole(held);
    let stood = before.as_deref();
    let here = (name.as_deref(), &still as &dyn Fn() -> bool);
    enter(screen, told, (&words, stood), (files, &reads), here, (aside, now), ours).await
}

/// With Vim keys each letter is a command in NORMAL, so the prompt goes to INSERT first.
async fn inserts(screen: &Turn, here: impl Fn(&[String]) -> bool) -> Result<(), Not> {
    if screen.takes_words() {
        return Ok(());
    }
    let was = screen::prompt(&screen.rows());
    let same =
        |rows: &[String]| here(rows) && screen.vim().is_none() && screen::prompt(rows) == was;
    screen.press_on(b"i", same).await?;
    // The person has switched Vim keys off since, and it is a letter like any other.
    let wrote = |rows: &[String]| screen::prompt(rows).is_some_and(|held| held == "❯i");
    let took = |rows: &[String]| match screen.vim() {
        Some(Vim::Insert) => Some(true),
        _ => wrote(rows).then_some(false),
    };
    if screen.seen(DRAW, took).await.ok_or(Not::Late)? {
        return Ok(());
    }
    screen.has_vim.set(false);
    screen.press_on(b"\x7f", |rows| here(rows) && wrote(rows)).await?;
    screen.until(DRAW, |rows| !wrote(rows)).await.then_some(()).ok_or(Not::Late)
}

/// Whether what stands in the prompt can be this message, where its signs aren't drawn as they were
/// typed: each of its letters is there, in whatever order the terminal has them. `was`: what stood
/// there before.
fn can_be(held: &str, words: &str, was: Option<&str>) -> bool {
    let mut there: Vec<char> = held.chars().collect();
    // Of a long one only the end may be in view.
    let cut = held.starts_with(screen::MORE) || held.ends_with('…') && !words.ends_with('…');
    let words = if cut { tail(words) } else { packed(words) };
    let mut letters = words.chars().filter(|c| c.is_alphanumeric());
    let mut takes = |letter: char| {
        there.iter().position(|one| *one == letter).map(|at| there.swap_remove(at)).is_some()
    };
    pasted_in(held) || was != Some(held) && letters.all(&mut takes)
}

/// Whether all of these files stand in the prompt, each as a picture or as its path, as far as that is
/// in view.
fn are_there(held: &str, words: &str, files: &[String]) -> bool {
    let signs = |text: &str| text.matches("[image#").count();
    let path = |file: &&String| {
        held.contains(&packed(&dragged(file, path::here().0))) || held.contains(&packed(file))
    };
    let there = signs(held).saturating_sub(signs(&packed(words)));
    held.starts_with(screen::MORE) || there + files.iter().filter(path).count() >= files.len()
}

/// Whether nothing but this message stands in the prompt, as far as that is in view.
fn is_only(held: &str, words: &str, files: &[String]) -> bool {
    let signs = |held: &str, sign: &str| {
        let mut parts = held.split(sign);
        let first = parts.next().unwrap_or_default().to_owned();
        parts.fold(first, |all, part| all + part.split_once(']').map_or(part, |(_, rest)| rest))
    };
    let words = packed(words);
    let mut rest = signs(bare(held), "[image#");
    for file in files {
        for path in [packed(&dragged(file, path::here().0)), packed(file)] {
            rest = rest.replacen(&path, "", 1);
        }
    }
    let plain = signs(&rest, "[pastedtext#");
    match plain == rest {
        true => rest == words || rest.chars().count() > 24 && words.ends_with(&rest),
        false => words.contains(&plain),
    }
}

/// Brings back the line of somebody's that was put aside for a message, if nothing stands there now.
async fn bring_back(screen: &Turn) {
    let brings =
        |rows: &[String]| stashed(rows) && screen::prompt(rows).is_some_and(|held| empty(&held));
    if screen.leaves_agents().await && screen.until(DRAW, brings).await {
        let _ = screen.press_on(b"\x13", brings).await;
    }
}

/// Whether Claude Code's prompt takes what is typed. One key at the desk opens the list of
/// conversations, whose prompt starts another one.
fn takes(rows: &[String]) -> bool {
    screen::input(rows) && !screen::list(rows)
}

/// The same in the conversation that is called so there. `still`: nobody has typed since. Two names
/// can begin alike, and one that is cut doesn't tell them apart.
fn is_here(rows: &[String], name: Option<&str>, still: bool) -> bool {
    let shown = screen::named(rows);
    let cut = |(shown, name)| still && screen::same_name(shown, name);
    takes(rows) && (shown == name || shown.zip(name).is_some_and(cut))
}

/// What becomes of a message whose first key wasn't typed.
fn untyped(why: Not) -> Said {
    match why {
        Not::Screen => Said::Held,
        Not::Desk => Said::Desk,
        // Stopped, or held or forgotten meanwhile.
        Not::Stopped => Said::Stopped,
        Not::Late => Said::Late,
        _ => Said::Cut,
    }
}

/// Sends what stands in the prompt, once these words are seen there. `was`: what stood there before
/// them. `reads`: Claude Code has said that it reads a picture of the `files`. `aside`: a line of
/// somebody's was put aside for them. `still`: nobody has typed since the conversation had this name.
/// `ours`: whether this in the prompt is the message and nothing else.
async fn enter(
    screen: &Turn,
    told: Option<&Told<'_>>,
    (words, was): (&str, Option<&str>),
    (files, reads): (&[String], &Cell<bool>),
    (name, still): (Option<&str>, &dyn Fn() -> bool),
    (aside, now): (bool, bool),
    ours: impl Fn(&str) -> bool,
) -> Said {
    // Enter has to reach Claude Code on its own. What it reads in one go with the words, it takes
    // for a paste, and there Enter only starts a new line. So first see that it has drawn them.
    let end = tail(words);
    // Once a line was put aside, a paste in the prompt says nothing about this message.
    let held = |rows: &[String]| {
        !end.is_empty()
            && screen::prompt(rows)
                .is_some_and(|held| held.ends_with(&end) || !aside && pasted_in(&held))
    };
    let drawn = !end.is_empty() && screen.until(DRAW, held).await;
    // With Vim keys letters can have been commands. Without them they are in the prompt, also where a
    // terminal draws them so that they can't be found.
    let unsure = screen.has_vim.get() && !end.is_empty();
    let went_in =
        |rows: &[String]| screen::prompt(rows).is_some_and(|held| can_be(&held, words, was));
    if unsure && !drawn {
        // On a computer that is busy it can take longer.
        screen.until(TAKE, |rows| !takes(rows) || went_in(rows)).await;
    }
    sleep(Duration::from_millis(150)).await;
    // A message taller than the window hides the name. Then its own last words say that it is here.
    let here = |rows: &[String]| {
        let hides = || screen::hides_name(rows) && still() && held(rows) && takes(rows);
        is_here(rows, name, still()) || hides()
    };
    let as_seen = |rows: &[String], entered: &Option<String>| {
        here(rows)
            && !screen::reads_paste(rows)
            && match entered {
                Some(entered) => screen::prompt(rows).as_ref() == Some(entered),
                None => screen::mode(rows).is_some(),
            }
    };
    // It takes no Enter while it reads a picture, and between two of them it doesn't say that it does.
    let has_read = |rows: &[String]| {
        reads.set(reads.get() || screen::reads_paste(rows));
        !reads.get()
            || !screen::reads_paste(rows)
                && screen::prompt(rows).is_none_or(|held| are_there(&held, words, files))
    };
    let end_of_reading = Instant::now() + READS;
    let mut looks = 0;
    let (entered, stood, marked, before) = loop {
        let left = end_of_reading.saturating_duration_since(Instant::now());
        if !screen.until(left, has_read).await {
            return if screen.is_stopped() { Said::Stopped } else { kept(screen).await };
        }
        // Somebody at the desk can be in the list of the agents since, and Enter opens one there.
        if !screen.leaves_agents().await {
            return if screen.is_stopped() { Said::Stopped } else { kept(screen).await };
        }
        // Neither the words nor the footer of the prompt: something else is in front, and Enter
        // would answer it.
        let rows = screen.rows();
        // A dialog above the prompt leaves the words in it, and takes the key all the same.
        if !here(&rows) || !(drawn && held(&rows)) && screen::mode(&rows).is_none() {
            return kept(screen).await;
        }
        let stands = screen::prompt(&rows);
        // Without words only what it looks like tells whether somebody has added to it.
        let entered = stands.clone().filter(|_| held(&rows) || end.is_empty() && reads.get());
        if unsure && entered.is_none() && !went_in(&rows) {
            return kept(screen).await;
        }
        // Somebody has typed meanwhile, and the message isn't all that stands there.
        if !ours(entered.as_deref().unwrap_or_default()) {
            return kept(screen).await;
        }
        // What was put aside comes back once the message is taken, and can look just like it: then
        // only the notice that goes with it says so, and nothing in the prompt is this message.
        let marked = aside && stashed(&rows);
        screen.last.borrow_mut().clone_from(if aside { &None } else { &entered });
        let before = screen.submitted();
        if let Some(told) = told.filter(|_| looks == 0) {
            told.whole(false).await;
        }
        // Only while the prompt is what was just seen.
        match screen.press_calmly(b"\r", |rows| as_seen(rows, &entered)).await {
            Ok(()) => break (entered, stands, marked, before),
            // Claude Code writes "[Image #1]" in place of a picture's path once it has read the
            // file, which can be just now.
            Err(Not::Screen) if looks < LOOKS => looks += 1,
            Err(Not::Stopped) => return Said::Stopped,
            Err(Not::Screen | Not::Desk | Not::Late) => return kept(screen).await,
            Err(_) => return Said::Cut,
        }
        sleep(Duration::from_millis(150)).await;
    };
    // Taken once the prompt is no longer what it was at Enter: Claude Code may bring a paste back
    // at once, which looks much the same. `/exit` ends it, and its screen stays as it was. A message
    // that a hook of the person's refuses is back in the prompt sooner than anybody looks.
    let opens_tasks = ["/tasks", "/bashes"].iter().any(|name| words.starts_with(name));
    let late = Cell::new(false);
    let sent = |rows: &[String]| {
        // It began to read just before this Enter, and only the picture is new in the prompt.
        late.set(late.get() || screen::reads_paste(rows));
        let gone = match &entered {
            Some(_) if late.get() && held(rows) => false,
            Some(entered) => screen::prompt(rows).as_ref() != Some(entered),
            None if unsure => screen::prompt(rows) != stood,
            None => !held(rows),
        };
        // A key of the desk's was there just before Enter, which then opened the tasks. The words
        // are still in the prompt, behind them.
        let hidden = screen::lists_tasks(rows) && !opens_tasks;
        let told = screen.has_submitted(&end, before);
        !hidden && (gone || marked && !stashed(rows)) || told || screen.ended.get()
    };
    let leaves = LEAVES.contains(&words.trim());
    let mut taken = screen.until(if leaves { LEAVE } else { TAKE }, sent).await;
    if !taken && screen.is_stopped() {
        return Said::Entered;
    }
    // Once more, if the prompt is still exactly that: no dialog is in front then.
    let rows = screen.rows();
    if !taken && screen::mode(&rows).is_some() && screen::panel(&rows).is_none() {
        let same = |rows: &[String]| as_seen(rows, &entered);
        taken = screen.press_calmly(b"\r", same).await.is_ok() && screen.until(TAKE, sent).await;
    }
    if taken && now {
        // Claude Code's "send now": Ctrl+X Ctrl+S.
        screen.press(b"\x18\x13").await;
    }
    if taken { Said::Sent } else { Said::Kept }
}

/// The words, or the first of them, stand in the prompt, unless Claude Code has just ended: then only
/// its last picture has them, and the shell writes below it before anybody hears of the end.
async fn kept(screen: &Turn) -> Said {
    let began = Instant::now();
    // `kr` sees soon that something else is in front, and then whether the process has ended.
    while began.elapsed() < if screen.in_front() { SEES } else { TAKE } {
        if screen.ended.get() {
            return Said::Cut;
        }
        sleep(Duration::from_millis(50)).await;
    }
    Said::Kept
}

/// Goes on with a message that was being typed when the plugin ended. Words are typed only once: if
/// all of them stand in the prompt they are sent, and else they are taken out again. `ours`: nobody
/// has typed since, and it is the same conversation. What stands there is somebody's otherwise.
/// `whole`: all of its words went in, and Enter wasn't pressed on them. One that a hook of the
/// person's refused stands there too, and is theirs to send again.
pub async fn finish(
    screen: &Turn,
    words: &str,
    idle: bool,
    ours: bool,
    whole: Option<Told<'_>>,
) -> Said {
    let rows = screen.rows();
    let there = screen::prompt(&rows);
    match stands(&there, words) {
        Some(all) if !ours => {
            if all {
                Said::Kept
            } else {
                Said::Held
            }
        }
        Some(all) => {
            *screen.last.borrow_mut() = there;
            if all {
                let Some(told) = whole else { return Said::Kept };
                let (name, aside) = (screen::named(&rows), stashed(&rows));
                let keys = screen.desk().keys;
                let still = || screen.desk().keys == keys;
                let ours = |_: &str| still();
                let here = (name, &still as &dyn Fn() -> bool);
                let reads = Cell::new(false);
                let no_files = (&[][..], &reads);
                let sent =
                    enter(screen, Some(&told), (words, None), no_files, here, (aside, false), ours);
                return sent.await;
            }
            if !take_out(screen, idle).await {
                return Said::Kept;
            }
            bring_back(screen).await;
            Said::Held
        }
        // Something of its files may be left there.
        None if there.as_deref().is_some_and(pasted_in) => Said::Kept,
        None => Said::Held,
    }
}

/// What is in view of the prompt, without its sign.
fn bare(held: &str) -> &str {
    held.strip_prefix(screen::MORE).unwrap_or(held.trim_start_matches('❯'))
}

/// Whether the prompt holds all of these words, or only the first of them. None if it is something
/// else that stands there.
pub fn stands(there: &Option<String>, words: &str) -> Option<bool> {
    let there = there.as_deref()?;
    let (held, words) = (bare(there), packed(words));
    if held.is_empty() {
        None
    } else if held == words || held.chars().count() > 24 && words.ends_with(held) {
        // Of a long one only the end is in view.
        Some(true)
    } else if there.starts_with(screen::MORE) {
        words.contains(held).then_some(false)
    } else {
        words.starts_with(held).then_some(false)
    }
}

/// What a phone that sent a message hears.
pub fn did(said: Said) -> Did {
    match said {
        Said::Sent => Did::Done,
        Said::Kept => {
            no(Why::NotNow, "Your message is in Claude Code's box, but not sent. Look in Terminal.")
        }
        Said::Occupied => no(
            Why::NotNow,
            "Something is typed in Claude Code's box already. Send or clear it in Terminal, then \
             send this again.",
        ),
        Said::Held => no(Why::NotNow, "Claude Code asks something in Terminal. Answer that first."),
        Said::Desk => no(
            Why::NotNow,
            "Somebody types at the computer now, so nothing was typed. Send it again.",
        ),
        Said::Late => {
            no(Why::NotNow, "Claude Code was too busy, so nothing was typed. Send it again.")
        }
        Said::Cut => {
            no(Why::Gone, "Claude Code stopped reading. The rest of the message was dropped.")
        }
        Said::Stopped | Said::Entered => no(Why::NotNow, UNTAKEN),
    }
}

/// Empties the prompt of the message that was just typed and not taken, where that is sure: the
/// prompt is exactly what it was at Enter, nothing is in front of it and no turn runs.
pub async fn take_out(screen: &Turn, idle: bool) -> bool {
    let ours = screen.last.borrow().clone();
    let sure = |rows: &[String]| {
        idle && screen::mode(rows).is_some() && screen::panel(rows).is_none() && !turns(rows)
    };
    erase(screen, ours, None, sure).await.is_ok()
}

/// Empties the prompt of these words, which it shows now, as long as this is so. `all`: every word
/// that is in it, where that is known, as it may have more than it shows.
pub async fn erase(
    screen: &Turn,
    words: Option<String>,
    all: Option<String>,
    so: impl Fn(&[String]) -> bool,
) -> Result<(), Not> {
    let mut held = words.ok_or(Not::Screen)?;
    let (mut pressed, mut lost) = (false, false);
    loop {
        let is = |rows: &[String]| screen::prompt(rows).as_ref() == Some(&held);
        match screen.press_on(&ERASE, |rows| is(rows) && so(rows)).await {
            Ok(()) => {}
            // It has drawn on since the last look.
            Err(Not::Screen) if pressed && !is(&screen.rows()) && so(&screen.rows()) => {}
            Err(why) => return Err(why),
        }
        pressed = true;
        // The keys take the end away first.
        let is_left = |now: &str| {
            let more = held.starts_with(screen::MORE);
            now != "❯"
                && (now.starts_with(screen::MORE)
                    || held.starts_with(now)
                    || more && all.as_ref().is_none_or(|all| all.contains(bare(now))))
        };
        let now = screen.seen(DRAW, |rows| screen::prompt(rows).filter(|now| *now != held)).await;
        // On a busy computer the box can be drawn by halves: its first rows as they are now, and
        // below them still what was there.
        let left = match &now {
            Some(now) if is_left(now) || empty(now) => Some(now.clone()).filter(|now| is_left(now)),
            Some(_) => {
                screen.seen(HALF, |rows| screen::prompt(rows).filter(|now| is_left(now))).await
            }
            None => None,
        };
        match (now, left) {
            (_, Some(left)) => (held, lost) = (left, false),
            (Some(_), None) => return Ok(()),
            (None, None) if lost => return Err(Not::Late),
            // Just after an Esc it may not take a key.
            (None, None) => lost = true,
        }
    }
}

/// Types the sign-in code into the field that asks for it, as a paste, and Enter after it.
pub async fn code(screen: &Turn, code: &str) -> Did {
    if !screen::asks_code(&screen.rows()) {
        return no(Why::NotNow, "Nothing was sent: Claude Code doesn't ask for a code now.");
    }
    // Ctrl+U first: what was left in the field is not part of it.
    let pasted = if screen.paste() {
        format!("\x15\x1b[200~{code}\x1b[201~")
    } else {
        format!("\x15{code}")
    };
    for keys in [pasted.as_str(), "\r"] {
        match screen.press_on(keys.as_bytes(), screen::asks_code).await {
            Ok(()) => sleep(Duration::from_millis(300)).await,
            Err(Not::Stopped) => return no(Why::NotNow, UNTAKEN),
            Err(_) => return no(Why::Gone, "Claude Code isn't in front now."),
        }
    }
    Did::Done
}

/// The last words of a message, as the screen is read: enough to know it by.
pub fn tail(words: &str) -> String {
    let packed: Vec<char> = packed(words).chars().collect();
    packed[packed.len().saturating_sub(24)..].iter().collect()
}

/// A message as the prompt is read.
pub fn packed(words: &str) -> String {
    words.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// Whether nothing stands in the prompt. While messages wait, it says there how to take them back.
pub fn empty(held: &str) -> bool {
    held == "❯" || held.contains("pressuptoeditqueued")
}

/// Whether the prompt shows the sign of a paste or a picture, which stands for more than it shows.
pub fn pasted_in(held: &str) -> bool {
    held.contains("[pastedtext#") || held.contains("[image#")
}

/// What Claude Code says below its prompt, without spaces.
fn footer(rows: &[String]) -> String {
    screen::footer(rows).concat().split_whitespace().collect()
}

/// Whether Claude Code holds a draft that somebody put aside. It says so below its prompt, or,
/// where other notices are there, on the row above it.
pub fn stashed(rows: &[String]) -> bool {
    let top = screen::box_of(rows).map_or(0, |(top, _)| top);
    let above = rows[..top].iter().rev().find(|row| !row.trim().is_empty());
    let above = above.is_some_and(|row| row.trim_end().ends_with("draft stashed"));
    above || footer(rows).contains("draftstashed")
}

/// Whether the footer says that a turn runs. A narrow terminal cuts these words.
pub fn turns(rows: &[String]) -> bool {
    let (footer, words) = (footer(rows), "esctointerrupt");
    // Where it waits for a limit to end, "esc to cancel" is cut there too.
    let waits = footer.to_lowercase().contains("continuingautom");
    let least = if waits { "esctoi" } else { "e" };
    let cut = |part: &str| {
        part.split_once('…')
            .is_some_and(|(cut, _)| cut.starts_with(least) && words.starts_with(cut))
    };
    footer.contains(words) || footer.split('·').any(cut)
}

/// Whether the footer can't say that a turn runs: with somebody's words in the prompt, with the
/// cursor on the tasks or an agent opened, and where a narrow terminal has cut it.
pub fn is_silent(rows: &[String]) -> bool {
    let held = screen::prompt(rows).is_some_and(|held| !empty(&held));
    let opened = || screen::agents(rows).is_some_and(|agents| agents.opened);
    held || is_cut(rows) || screen::on_tasks(rows) || opened()
}

/// A narrow terminal has cut the footer before the place where it says that a turn runs. That
/// stands before "← for agents", "↓ to manage" and "? for shortcuts", and after "3 shells", which
/// is the last at 40 columns, without any "…".
fn is_cut(rows: &[String]) -> bool {
    let last = screen::last_hint(rows);
    match last.strip_suffix('…') {
        Some(cut) => !cut.starts_with(['←', '↓', '?']) && !cut.starts_with("es"),
        None => last.starts_with(|c: char| c.is_ascii_digit()),
    }
}

/// The text as keys that only write it.
pub fn typed(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    let text: String = text.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    let text = text.trim();
    match text.chars().next() {
        // A first "!" would run a shell command without asking anybody.
        Some('!') => format!(" {text}"),
        // A last "\" would turn Enter into a line break. A last digit would rate the session, if
        // Claude Code asks just then how it went.
        _ if text.ends_with(|c: char| c == '\\' || c.is_ascii_digit()) => format!("{text} "),
        _ => text.to_owned(),
    }
}

/// A path as a terminal writes it when the file is dragged in.
fn dragged(path: &str, os: Os) -> String {
    if os == Os::Windows {
        return format!("\"{path}\"");
    }
    let mut out = String::with_capacity(path.len());
    for c in path.chars().filter(|c| !c.is_control()) {
        if " \\'\"()[]{}<>&;|*?$`!#~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The files from phones that stand before the words of a message as [`dragged`] wrote them, and the
/// words alone. `folder`: where such files land.
pub fn files_first<'a>(text: &'a str, folder: &str) -> (Vec<String>, &'a str) {
    let os = path::here().0;
    let (mut files, mut words) = (Vec::new(), text);
    while let Some((file, rest)) = undragged(words, os)
        && file.strip_prefix(folder).is_some_and(|name| name.starts_with(['/', '\\']))
    {
        files.push(file);
        words = rest.trim_start();
    }
    (files, words)
}

/// The path that [`dragged`] wrote at the start of this, and what follows it.
fn undragged(text: &str, os: Os) -> Option<(String, &str)> {
    if os == Os::Windows {
        let (path, rest) = text.strip_prefix('"')?.split_once('"')?;
        return Some((path.to_owned(), rest));
    }
    let mut path = String::new();
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => path.extend(chars.next().map(|(_, c)| c)),
            _ if c == ' ' || c.is_control() => return Some((path, &text[at..])),
            _ => path.push(c),
        }
    }
    Some((path, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_footer_that_is_cut_does_not_say_that_nothing_runs() {
        let cut = |footer: &str| {
            let rule = "─".repeat(44);
            is_cut(&[rule.clone(), "❯".into(), rule, footer.into()])
        };
        for footer in [
            "  ⏵⏵ bypass permissions on (shift+tab to cy…",
            "  ⏵⏵ bypass permissions on · 5 background ta…",
            "  ⏵⏵ bypass permissions on · 5 background tasks · …",
            "  ⏸ manual mode on · 5 background tasks · /tasks to s…",
            "  ⏵⏵ bypass permissions on · 3 shells · …",
            "  ⏵⏵ bypass permissions on · 3 shells",
            "  ⏵⏵ bypass permissions on · 3",
        ] {
            assert!(cut(footer), "{footer}");
        }
        for footer in [
            "  ⏵⏵ bypass permissions on · 3 shells · ↓ to m…",
            "  ⏸ manual mode on · 3 shells · esc to interrup…",
            "  ⏸ manual mode on · ? for short…",
            "  ⏸ manual mode on · ← for ag…",
            "  ⏵⏵ bypass permissions on · esc …",
            "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
            "  ⏸ manual mode on · ↓ to manage",
        ] {
            assert!(!cut(footer), "{footer}");
        }
    }

    #[test]
    fn a_message_is_typed_so_that_it_is_only_words() {
        assert_eq!(typed("!ls"), " !ls");
        assert_eq!(typed("C:\\"), "C:\\ ");
        assert_eq!(typed("2"), "2 ");
        assert_eq!(typed("fix it\r\n"), "fix it");
    }

    #[test]
    fn a_dragged_file_is_known_again() {
        // Such as a picture of the screen: a Mac puts a narrow space before "PM".
        for path in [
            "/tmp/a/notes.txt",
            "/tmp/a/Gr\u{f6}\u{df}e & Co's (1).txt",
            "/tmp/a/4.31\u{202f}PM.txt",
        ] {
            let said = format!("{} what is this?", dragged(path, Os::Linux));
            let (found, rest) = undragged(&said, Os::Linux).unwrap();
            assert_eq!((&*found, rest), (path, " what is this?"));
        }
        let said = r#""C:\Temp\my notes.txt" what is this?"#;
        let (found, rest) = undragged(said, Os::Windows).unwrap();
        assert_eq!((&*found, rest), (r"C:\Temp\my notes.txt", " what is this?"));
        assert!(undragged("what is this?", Os::Windows).is_none());
    }

    #[test]
    fn a_turn_and_a_paste_show_on_the_screen() {
        let rows = |footer: &str| {
            let rule = "\u{2500}".repeat(20);
            ["esc to interrupt", &rule, "\u{276f} [Pasted text #1 +40 lines]", &rule, footer]
                .map(str::to_owned)
        };
        assert!(turns(&rows("  manual mode on \u{b7} esc to interrupt")));
        assert!(turns(&rows("  bypass permissions on \u{b7} esc to i\u{2026}")));
        assert!(!turns(&rows("  bypass permissions on \u{b7} \u{2193} to man\u{2026}")));
        // Only the footer says it, not what the conversation shows above the prompt.
        assert!(!turns(&rows("  manual mode on")));
        assert!(!turns(&rows("  Continuing automatically at 3pm \u{b7} esc to\u{2026}")));
        assert!(stashed(&rows("  ? for shortcuts      draft stashed ")));
        assert!(!stashed(&rows("  ? for shortcuts")));
        let mut above = rows("  ? for shortcuts");
        above[0] = "              \u{25d0} medium \u{b7} /effort \u{b7} draft stashed".to_owned();
        assert!(stashed(&above));
        assert!(pasted_in(&screen::prompt(&rows("")).unwrap()));
    }
}

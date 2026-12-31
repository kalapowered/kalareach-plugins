// SPDX-License-Identifier: Apache-2.0

//! Somebody at the desk looks into one of Claude Code's subagents, walks away and goes on from the
//! phone. What the phone sends is for Claude, and its Stop ends no subagent.

use kr_plugin::api::talk::Answer;
use kr_plugin::api::{Did, Not, Phones, Row, Screen, Stands, Typed, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// So many of the subagents 2.1.358 shows at once, below the conversation itself.
const SHOWN: usize = 5;

struct Desk {
    subagents: usize,
    /// Commands run in the background too, and whether the cursor is on them.
    tasks: bool,
    on_tasks: bool,
    /// Which of them is on the screen.
    opened: usize,
    /// Where the cursor is, if it is in the list.
    cursor: Option<usize>,
    /// What stands in the prompt, and in which row of that the cursor is.
    held: String,
    row: usize,
    aside: String,
    /// The terminal is so narrow that no words say where the cursor is, or that a turn runs.
    narrow: bool,
    /// The window has so many rows below the prompt.
    low: Option<usize>,
    /// The person has a status line of their own.
    status: bool,
    /// It shows what plays, with a sign that Claude Code has for the mode.
    song: bool,
    /// The prompt takes a command of the shell's.
    shell: bool,
    /// The list of the tasks stands in place of the prompt.
    listed: bool,
    /// The terminal's own cursor is never shown.
    hides: bool,
    /// It doesn't follow the keys that lead back.
    stays: bool,
    /// It follows Enter late, and until then the list is gone from the screen.
    half: bool,
    entered: bool,
    /// It draws only when the test says so.
    late: bool,
    /// The conversation is so long that it takes a while to draw anew once it is chosen.
    long: bool,
    /// The conversation has a name, which stands where a subagent's would.
    named: bool,
    /// What each of them was told, and which was stopped.
    told: Vec<(usize, String)>,
    stopped: Vec<usize>,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk {
            subagents: 2,
            tasks: false,
            on_tasks: false,
            opened: 0,
            cursor: None,
            held: String::new(),
            row: 0,
            aside: String::new(),
            narrow: false,
            low: None,
            status: false,
            song: false,
            shell: false,
            listed: false,
            hides: false,
            stays: false,
            half: false,
            entered: false,
            late: false,
            long: false,
            named: false,
            told: Vec::new(),
            stopped: Vec::new(),
        }
    }
}

impl Desk {
    fn key(&mut self, bytes: &[u8]) {
        if self.stays {
            return assert!(matches!(bytes, b"\x1b[A" | b"\x1b[B" | b"\r"), "{bytes:?} went in");
        }
        if self.listed {
            panic!("{bytes:?} went into the list of the tasks");
        }
        let rows = self.held.lines().count().max(1);
        match (bytes, self.cursor) {
            (b"\x1b[B", None) if self.row + 1 < rows => self.row += 1,
            (b"\x1b[B", None) if self.tasks && !self.on_tasks => self.on_tasks = true,
            (b"\x1b[B", None) => (self.cursor, self.on_tasks) = (Some(0), false),
            (b"\x1b[A" | b"\x1b", None) if self.on_tasks => self.on_tasks = false,
            (b"\x1b[A", Some(0)) if self.tasks => (self.cursor, self.on_tasks) = (None, true),
            (b"\x1b[B", Some(at)) => self.cursor = Some((at + 1).min(self.subagents)),
            (b"\x1b[A", Some(at)) => self.cursor = at.checked_sub(1),
            (b"\x1b[A", None) => panic!("an older message was recalled"),
            (b"\r", Some(_)) if self.half => self.entered = true,
            (b"\r", Some(at)) => self.opened = at,
            (b"\r", None) if self.on_tasks => (self.listed, self.on_tasks) = (true, false),
            (b"\r", None) => {
                self.told.push((self.opened, std::mem::take(&mut self.held)));
                self.held = std::mem::take(&mut self.aside);
            }
            (b"\x1b", Some(_)) => self.cursor = None,
            (b"\x1b", None) => self.stopped.push(self.opened),
            (b"\x13", _) => self.aside = std::mem::take(&mut self.held),
            (words, _) if words[0] >= b' ' => {
                (self.cursor, self.on_tasks) = (None, false);
                self.held.push_str(&String::from_utf8_lossy(words));
            }
            (other, cursor) => panic!("{other:?} was typed at {cursor:?}"),
        }
    }

    fn draw(&self, screen: &mut Screen) {
        let rule = "─".repeat(60);
        let above = match self.opened {
            0 if self.named => format!("{rule} Shop ─"),
            0 => rule.clone(),
            _ => format!("{rule} Look at the till ─"),
        };
        let held = match (self.held.as_str(), self.opened) {
            ("", 0) => String::new(),
            ("", _) => "Message @general-purpose…".to_owned(),
            (held, _) => held.replace('\n', "\n  "),
        };
        let works = if self.stopped.contains(&self.opened) { "" } else { " · esc to interrupt" };
        let below = match (self.cursor, self.opened) {
            (None, _) if self.narrow => "  ⏸ manual mode on · 3 background tasks · …".to_owned(),
            (None, _) if self.on_tasks => {
                "  ⏸ manual mode on · 3 background tasks · enter to view tasks".to_owned()
            }
            (None, 0) => format!("  ⏸ manual mode on{works} · ↓ to manage"),
            (None, _) => "  ⏸ manual mode on · esc to stop · ↓ to manage".to_owned(),
            (Some(0), 0) => "  ↑/↓ to select".to_owned(),
            (Some(0), _) => "  ↑/↓ to select · enter to view".to_owned(),
            (Some(at), opened) if at == opened => {
                "  ↑/↓ to select · ctrl+x ctrl+k to stop all agents".to_owned()
            }
            _ => "  enter to view · x to stop · ctrl+x ctrl+k to stop all agents".to_owned(),
        };
        let stashed = if self.aside.is_empty() { "" } else { "   draft stashed" };
        let status = match self.song {
            true => "  ⏸ A song · Somebody\n",
            false if self.status => "  shop on main · 12% used\n",
            false => "",
        };
        let mut text =
            format!("● STARTED\n{above}\n❯\u{a0}{held}\n{rule}\n{status}{below}{stashed}\n");
        if self.shell {
            text = format!("● STARTED\n{above}\n!\u{a0}{held}\n{rule}\n  ! for shell mode\n");
        }
        let above = self.cursor.unwrap_or(0).saturating_sub(SHOWN);
        let last = (above + SHOWN).min(self.subagents);
        for at in std::iter::once(0).chain(above + 1..=last) {
            let cursor = if self.cursor == Some(at) { '❯' } else { ' ' };
            let sign = if self.opened == at { '●' } else { '◯' };
            let name = match (at, above) {
                (0, 0) => "main".to_owned(),
                (0, _) => format!("main                    ↑ {above} more"),
                _ => "general-purpose  Sleeping via Bash    1m 1s · ↓ 10.0k tokens".to_owned(),
            };
            text += &format!("\n{cursor} {sign} {name}");
        }
        if self.subagents == 0 {
            text.truncate(text.find("\n\n").unwrap());
        }
        if last < self.subagents {
            text += &format!("\n  ↓ {} more", self.subagents - last);
        }
        if self.listed {
            let hint =
                "↑/↓ to navigate · x to stop · f to foreground · enter to view · esc to close";
            text = format!("● STARTED\n  Shells\n  ❯ ● sleep 280   running\n\n  {hint}");
        }
        if let Some(low) = self.low {
            let (all, below) = text.rsplit_once(&format!("\n{rule}\n")).unwrap();
            let below: Vec<&str> = below.lines().take(low).collect();
            text = format!("{all}\n{rule}\n{}", below.join("\n"));
        }
        if self.half && self.entered {
            text.truncate(text.find("\n\n").unwrap());
        }
        let row = |(at, text): (u16, &str)| (at, Row { text: text.to_owned(), ..Row::default() });
        screen.rows = (0..).zip(text.lines()).map(row).collect();
        screen.paste = true;
        let in_prompt = self.cursor.is_none() && !self.on_tasks;
        screen.cursor_shown = in_prompt && !self.hides;
        screen.cursor = (if in_prompt { 2 + self.row as u16 } else { 0 }, 2);
    }
}

fn at_the_desk(desk: Desk) -> (Kr, Rc<RefCell<Desk>>) {
    let desk = Rc::new(RefCell::new(desk));
    let typed = desk.clone();
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(|_, _| (b"{}".to_vec(), 0))
        .on_type(move |screen, bytes| {
            typed.borrow_mut().key(bytes);
            if typed.borrow().long && bytes == b"\r" && typed.borrow().cursor == Some(0) {
                let row = |at| (at, Row { text: "● One line more.".to_owned(), ..Row::default() });
                screen.rows = (0..40).map(row).collect();
                typed.borrow_mut().late = true;
            } else if !typed.borrow().late {
                typed.borrow().draw(screen);
            }
        })
        .start();
    let first = desk.clone();
    kr.change(|screen| first.borrow().draw(screen));
    let path = "/home/me/.claude/projects/-work/s.jsonl";
    kr.files.insert(path.to_owned(), Vec::new());
    let begins = json!({ "cwd": "/work", "source": "startup", "transcript_path": path });
    kr.hook_tells("SessionStart", &begins);
    kr.pass(Duration::from_secs(1));
    (kr, desk)
}

#[test]
fn a_message_goes_to_claude_and_not_to_the_subagent_on_the_screen() {
    for cursor in [None, Some(0), Some(2)] {
        let (mut kr, desk) = at_the_desk(Desk { opened: 2, cursor, ..Desk::default() });
        kr.say("Say hello.");
        kr.pass(Duration::from_secs(3));
        assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())], "{cursor:?}");
        assert!(desk.borrow().stopped.is_empty());
    }
}

#[test]
fn the_way_back_is_found_from_the_end_of_a_long_list() {
    for cursor in [15, 20] {
        let last = Desk { subagents: 20, opened: cursor, cursor: Some(cursor), ..Desk::default() };
        let (mut kr, desk) = at_the_desk(last);
        kr.say("Say hello.");
        kr.pass(Duration::from_secs(6));
        assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())], "{cursor}");
        assert!(desk.borrow().stopped.is_empty());
    }
}

/// Outside the full screen all of it is drawn anew then: first what was said, then the prompt, and the
/// list last, with the cursor still in it.
#[test]
fn the_way_back_goes_on_once_a_long_conversation_is_drawn() {
    // How long after the prompt the list comes.
    for (stops, lists) in [(false, 100), (true, 100), (false, 1200), (true, 1200)] {
        let on = Desk { opened: 2, cursor: Some(2), long: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(on);
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        let wish = if stops { kr.stop() } else { kr.say("Say hello.") };
        kr.until("Enter", |_| desk.borrow().late);
        kr.pass(Duration::from_secs(1));
        assert!(kr.did(wish).is_none(), "{:?}", kr.did(wish));
        (desk.borrow_mut().late, desk.borrow_mut().subagents) = (false, 0);
        desk.borrow_mut().cursor = None;
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_millis(lists));
        assert!(desk.borrow().told.is_empty() && desk.borrow().stopped.is_empty(), "{lists}");
        (desk.borrow_mut().cursor, desk.borrow_mut().subagents) = (Some(0), 2);
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_secs(5));
        assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
        match stops {
            true => assert_eq!(desk.borrow().stopped, [0]),
            false => assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]),
        }
    }
}

/// Stop finds neither the prompt nor the list then, and its Esc would only leave the list.
#[test]
fn a_stop_waits_for_a_long_conversation_that_a_message_has_led_to() {
    // Whether the prompt is there by then, and only the list isn't.
    for prompt in [false, true] {
        let (mut kr, desk) =
            at_the_desk(Desk { opened: 2, cursor: Some(2), long: true, ..Desk::default() });
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        let message = kr.say("Say hello.");
        kr.until("Enter", |_| desk.borrow().late);
        if prompt {
            (desk.borrow_mut().late, desk.borrow_mut().subagents) = (false, 0);
            desk.borrow_mut().cursor = None;
            kr.change(|screen| desk.borrow().draw(screen));
        }
        kr.pass(Duration::from_millis(300));
        let stop = kr.stop();
        kr.pass(Duration::from_secs(1));
        assert!(desk.borrow().stopped.is_empty(), "{prompt}");
        (desk.borrow_mut().late, desk.borrow_mut().subagents) = (false, 2);
        desk.borrow_mut().cursor = Some(0);
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_secs(5));
        assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
        assert_eq!(desk.borrow().stopped, [0]);
        assert!(!matches!(kr.did(message), Some(Did::Done)), "{:?}", kr.did(message));
        assert!(desk.borrow().told.is_empty());
    }
}

/// Nobody sees what they do there before it is drawn, such as going on to another conversation.
#[test]
fn nothing_is_typed_after_somebody_typed_while_a_long_conversation_was_drawn() {
    let (mut kr, desk) =
        at_the_desk(Desk { opened: 2, cursor: Some(2), long: true, ..Desk::default() });
    let message = kr.say("Say hello.");
    kr.until("Enter", |_| desk.borrow().late);
    kr.pass(Duration::from_millis(500));
    kr.typed_at_the_desk();
    kr.pass(Duration::from_millis(500));
    (desk.borrow_mut().late, desk.borrow_mut().cursor) = (false, Some(0));
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(6));
    assert!(matches!(kr.did(message), Some(Did::No { .. })), "{:?}", kr.did(message));
    assert!(desk.borrow().told.is_empty());
}

/// Of two rows, so Down goes through them first.
#[test]
fn a_draft_at_the_desk_stays_when_the_phone_leads_back() {
    let held = "A half line\nand one more".to_owned();
    let (mut kr, desk) = at_the_desk(Desk { opened: 1, held: held.clone(), ..Desk::default() });
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(1));
    kr.say("Say hello.");
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
    assert_eq!(desk.borrow().held, held);
}

/// As in the terminal of a phone: with room for the hint below the prompt, and for none or some of
/// the list.
#[test]
fn the_way_back_is_found_in_a_low_window() {
    for (low, cursor, status) in [
        (1, 2, false),
        (1, 5, false),
        (1, 0, false),
        (2, 2, true),
        (3, 2, false),
        (4, 5, false),
        (5, 5, true),
    ] {
        for (tasks, held) in [(false, ""), (true, ""), (false, "A half line")] {
            for message in [true, false] {
                let cursor = Some(cursor);
                let low = Some(low);
                let at = Desk { subagents: 6, opened: 2, cursor, low, status, ..Desk::default() };
                let (mut kr, desk) = at_the_desk(Desk { tasks, held: held.to_owned(), ..at });
                if message {
                    kr.say("Say hello.");
                    kr.pass(Duration::from_secs(8));
                    assert_eq!(
                        desk.borrow().told,
                        [(0, "Say hello.".to_owned())],
                        "{low:?} {cursor:?}"
                    );
                    assert!(desk.borrow().stopped.is_empty());
                } else {
                    kr.hook_tells(
                        "UserPromptSubmit",
                        &json!({ "cwd": "/work", "prompt": "Make it" }),
                    );
                    kr.stop();
                    kr.pass(Duration::from_secs(8));
                    assert_eq!(desk.borrow().stopped, [0], "{low:?} {cursor:?} {tasks} {held}");
                }
                assert_eq!(desk.borrow().held, held);
            }
        }
    }
}

/// Nor is one that somebody has begun at the desk.
#[test]
fn a_message_that_begins_like_an_opened_subagent_is_none() {
    let words = "Message @anna that the release is out";
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, ..Desk::default() });
    let wish = kr.say(words);
    kr.pass(Duration::from_secs(3));
    assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
    assert_eq!(desk.borrow().told, [(0, words.to_owned())]);
    let held = words.to_owned();
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, held, ..Desk::default() });
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    let stop = kr.stop();
    kr.pass(Duration::from_secs(3));
    assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
    assert_eq!(desk.borrow().stopped, [0]);
}

#[test]
fn a_status_line_that_begins_like_the_hint_is_not_the_hint() {
    let desk = || Desk { subagents: 6, song: true, ..Desk::default() };
    for cursor in [None, Some(0), Some(2)] {
        let held = "A half line".to_owned();
        let (mut kr, desk) = at_the_desk(Desk { opened: 2, cursor, held, low: Some(2), ..desk() });
        kr.say("Say hello.");
        kr.pass(Duration::from_secs(5));
        assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())], "{cursor:?}");
        assert!(desk.borrow().stopped.is_empty());
    }
    let (mut kr, desk) = at_the_desk(Desk { tasks: true, on_tasks: true, ..desk() });
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.stop();
    kr.pass(Duration::from_secs(3));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// Without that row nobody knows where a key goes.
#[test]
fn nothing_is_typed_where_a_low_window_hides_whose_prompt_it_is() {
    for (held, low) in [("", 0), ("A half line", 0), ("", 1)] {
        let (cursor, low, status) = (Some(2), Some(low), low > 0);
        let desk = Desk { opened: 2, cursor, low, status, stays: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(Desk { held: held.to_owned(), ..desk });
        let wish = kr.say("Say hello.");
        kr.pass(Duration::from_secs(20));
        assert!(matches!(kr.did(wish), Some(Did::No { .. })), "{:?}", kr.did(wish));
        assert!(desk.borrow().told.is_empty() && desk.borrow().stopped.is_empty());
    }
}

#[test]
fn a_stop_ends_what_claude_does_and_no_subagent() {
    for (opened, cursor) in [(1, None), (0, Some(1))] {
        let (mut kr, desk) = at_the_desk(Desk { opened, cursor, ..Desk::default() });
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        let stop = kr.stop();
        kr.pass(Duration::from_secs(3));
        assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
        assert_eq!(desk.borrow().stopped, [0], "{opened} {cursor:?}");
    }
}

/// With commands in the background the cursor has one more place, above the list. Esc only leaves
/// that.
#[test]
fn the_tasks_above_the_list_are_on_the_way_too() {
    for (opened, on_tasks, cursor) in
        [(0, true, None), (1, true, None), (1, false, None), (1, false, Some(1))]
    {
        let desk = Desk { opened, on_tasks, cursor, tasks: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(desk);
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        kr.stop();
        kr.pass(Duration::from_secs(3));
        assert_eq!(desk.borrow().stopped, [0], "{opened} {on_tasks} {cursor:?}");
        assert!(!desk.borrow().on_tasks);
    }
}

/// A program may hide the terminal's cursor for reasons of its own. Up in the prompt recalls an
/// older message.
#[test]
fn a_hidden_cursor_in_a_narrow_terminal_brings_no_key_into_the_prompt() {
    let desk = Desk { tasks: true, narrow: true, hides: true, ..Desk::default() };
    let (mut kr, desk) = at_the_desk(desk);
    kr.say("Say hello.");
    kr.pass(Duration::from_secs(3));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
}

/// No words say there that the cursor is on the tasks, where Esc stops nothing and Enter opens them.
#[test]
fn the_way_back_goes_past_the_tasks_in_a_narrow_terminal() {
    for message in [true, false] {
        let desk = Desk { tasks: true, narrow: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(desk);
        let path = "/home/me/.claude/sessions/4242.json".to_owned();
        kr.files.insert(path, br#"{ "name": "Shop", "status": "busy" }"#.to_vec());
        kr.hook_of(4242, "UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        kr.pass(Duration::from_secs(1));
        (desk.borrow_mut().opened, desk.borrow_mut().cursor) = (2, Some(2));
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_secs(1));
        if message {
            kr.say("Say hello.");
            kr.pass(Duration::from_secs(5));
            assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
            assert!(desk.borrow().stopped.is_empty());
        } else {
            kr.stop();
            kr.pass(Duration::from_secs(2));
            assert_eq!(desk.borrow().stopped, [0]);
        }
    }
}

/// Where the cursor was never seen in the prompt, the first Esc only leaves the tasks. The phone
/// doesn't hear that it is done, and the next Stop ends that.
#[test]
fn a_stop_is_not_done_while_claude_goes_on_in_a_narrow_terminal() {
    // Also an instance that only knows that Claude worked before it.
    for restarted in [None, Some(1), Some(20)] {
        let desk = Desk { on_tasks: true, tasks: true, narrow: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(desk);
        let path = "/home/me/.claude/sessions/4242.json".to_owned();
        kr.files.insert(path, br#"{ "name": "Shop", "status": "busy" }"#.to_vec());
        kr.hook_of(4242, "UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        kr.pass(Duration::from_secs(1));
        if let Some(seconds) = restarted {
            kr.restart();
            kr.pass(Duration::from_secs(seconds));
        }
        let stop = kr.stop();
        kr.pass(Duration::from_secs(20));
        let Some(Did::No { text, .. }) = kr.did(stop) else {
            panic!("{restarted:?} {:?}", kr.did(stop))
        };
        assert_eq!(text, "It isn't clear whether Claude Code has stopped. Look in Terminal.");
        assert!(desk.borrow().stopped.is_empty() && !desk.borrow().on_tasks);
        kr.stop();
        kr.pass(Duration::from_secs(20));
        assert_eq!(desk.borrow().stopped, [0]);
    }
}

const REPORTS: &str = "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n\
                       <summary>Background command \"Wait\" completed</summary>\n\
                       </task-notification>";

/// That one waits in Claude Code's queue while Claude works.
fn report_waits(kr: &mut Kr) {
    report_comes(kr);
    kr.pass(Duration::from_millis(300));
}

/// Claude Code takes it out of the queue, to begin its turn.
fn report_leaves(kr: &mut Kr) {
    let left = json!({
        "type": "queue-operation", "operation": "dequeue", "timestamp": "2026-01-01T00:01:01.500Z",
        "sessionId": "s",
    });
    kr.append("/home/me/.claude/projects/-work/s.jsonl", format!("{left}\n"));
}

fn report_comes(kr: &mut Kr) {
    let queued = json!({
        "type": "queue-operation", "operation": "enqueue", "timestamp": "2026-01-01T00:01:00.500Z",
        "sessionId": "s", "content": REPORTS,
    });
    kr.append("/home/me/.claude/projects/-work/s.jsonl", format!("{queued}\n"));
}

/// The phone says that Claude wasn't stopped, and the person lets it go on. What is reported to it
/// later begins its turn, and nobody stops that.
#[test]
fn a_stop_that_came_to_nothing_ends_no_later_turn() {
    // How long after the Stop a new instance goes on, if one does.
    for restarted in [None, Some(100), Some(30_000)] {
        for refused in [false, true] {
            let stuck = Desk { opened: usize::from(!refused), stays: !refused, ..Desk::default() };
            let (mut kr, desk) = at_the_desk(stuck);
            kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
            if refused {
                kr.next_typed(Typed::No { why: Not::Late });
            }
            let stop = kr.stop();
            kr.pass(Duration::from_millis(restarted.unwrap_or(30_000)));
            if restarted.is_some() {
                kr.restart();
            }
            assert!(matches!(kr.did(stop), Some(Did::No { .. })), "{:?}", kr.did(stop));
            (desk.borrow_mut().opened, desk.borrow_mut().stays) = (0, false);
            kr.change(|screen| desk.borrow().draw(screen));
            kr.pass(Duration::from_secs(1));
            kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
            kr.pass(Duration::from_secs(5));
            assert!(desk.borrow().stopped.is_empty(), "{restarted:?} {refused}");
        }
    }
}

/// It draws too fast for a look, or the computer is too busy. What is reported to Claude later begins
/// no turn then either.
#[test]
fn a_stop_that_is_left_to_kr_counts_like_any_other() {
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, ..Desk::default() });
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    kr.next_typed(Typed::No { why: Not::Late });
    let stop = kr.stop();
    kr.pass(Duration::from_secs(3));
    assert!(matches!(kr.did(stop), Some(Did::Plain)), "{:?}", kr.did(stop));
    assert!(desk.borrow().stopped.is_empty());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// The turn began before that, and nothing has told the new instance of it yet.
#[test]
fn a_stop_right_after_an_update_counts_like_any_other() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    kr.pass(Duration::from_secs(1));
    kr.restart();
    let stop = kr.stop();
    kr.pass(Duration::from_secs(3));
    assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
    assert_eq!(desk.borrow().stopped, [0]);
    desk.borrow_mut().stopped.clear();
    kr.change(|screen| desk.borrow().draw(screen));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// As after an Esc at the desk: whoever leads others from the phone waits for what they report.
#[test]
fn what_is_reported_long_after_a_stop_begins_its_turn() {
    // After how many seconds a new instance goes on, if one does.
    for restarts in [None, Some(0), Some(20)] {
        let (mut kr, desk) = at_the_desk(Desk::default());
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        report_waits(&mut kr);
        let stop = kr.stop();
        kr.until("an answer", |kr| kr.did(stop).is_some());
        assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
        assert_eq!(desk.borrow().stopped, [0]);
        desk.borrow_mut().stopped.clear();
        kr.change(|screen| desk.borrow().draw(screen));
        if let Some(after) = restarts {
            kr.pass(Duration::from_secs(after));
            kr.restart();
        }
        kr.pass(Duration::from_secs(20 - restarts.unwrap_or(0)));
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
        kr.pass(Duration::from_secs(5));
        assert!(desk.borrow().stopped.is_empty(), "{restarts:?}");
    }
}

/// The phone has sent Stop, and its Esc isn't there yet.
#[test]
fn what_comes_to_wait_before_the_esc_of_a_stop_begins_no_turn() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    let asked = json!({
        "type": "user", "uuid": "u", "timestamp": "2026-01-01T00:01:00.000Z", "sessionId": "s",
        "message": { "role": "user", "content": "Make it" },
    });
    kr.append("/home/me/.claude/projects/-work/s.jsonl", format!("{asked}\n"));
    kr.pass(Duration::from_secs(1));
    let stop = kr.stop();
    report_comes(&mut kr);
    kr.until("an answer", |kr| kr.did(stop).is_some());
    assert_eq!(desk.borrow().stopped, [0]);
    desk.borrow_mut().stopped.clear();
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_millis(300));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// Claude Code writes down that it works.
fn is_busy(kr: &mut Kr) {
    let path = "/home/me/.claude/sessions/4242.json".to_owned();
    kr.files.insert(path, br#"{ "name": "Shop", "status": "waiting" }"#.to_vec());
}

/// What a subagent in the background asks stands in place of the prompt.
fn subagent_asks(above: &str) -> String {
    let (rule, dashes) = ("─".repeat(100), "╌".repeat(100));
    format!(
        "{above}\n\n{rule}\n Bash command · from the general-purpose agent\n Look\n\n{dashes}\n \
         ls\n{dashes}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel"
    )
}

/// The dialog has come up while the person's finger was on its way. The next Stop ends that too,
/// whatever else the phone has to answer.
#[test]
fn a_stop_says_no_to_no_question_that_has_only_just_come_up() {
    for other in [false, true] {
        let (mut kr, desk) = at_the_desk(Desk::default());
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        is_busy(&mut kr);
        if other {
            let input = json!({ "command": "ls" });
            let asks = json!({ "agent_id": "a1", "tool_name": "Bash", "tool_input": input });
            kr.hook("PermissionRequest", &asks);
            kr.pass(Duration::from_secs(1));
        }
        assert_eq!(kr.asks.len(), usize::from(other));
        kr.draw(&subagent_asks("● Working"));
        for (stands, stopped) in [(200, vec![]), (1500, vec![0])] {
            kr.pass(Duration::from_millis(stands));
            let stop = kr.stop();
            kr.pass(Duration::from_millis(500));
            assert_eq!(desk.borrow().stopped, stopped, "{other} {stands}");
            if stopped.is_empty() {
                let Some(Did::No { text, .. }) = kr.did(stop) else { panic!("{:?}", kr.did(stop)) };
                assert_eq!(text, "Claude Code still works. Tap Stop again.");
            }
        }
    }
}

/// The hook has ended for its dialog, which isn't drawn yet. Claude Code would take the Esc for it.
#[test]
fn a_stop_says_no_to_no_question_that_is_about_to_come_up() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(5));
    let input = json!({ "command": "ls" });
    let asks = json!({ "agent_id": "a1", "tool_name": "Bash", "tool_input": input });
    kr.hook("PermissionRequest", &asks);
    kr.pass(Duration::from_millis(50));
    assert_eq!(kr.printed.last().map(|(_, words)| words.as_slice()), Some(&b""[..]));
    kr.stop();
    kr.pass(Duration::from_millis(800));
    assert!(desk.borrow().stopped.is_empty() && kr.asks.is_empty());
    // Nothing came up after all, and the next one goes in.
    kr.stop();
    kr.pass(Duration::from_secs(1));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// The conversation itself asks, and Claude has written what stands above a subagent's question.
#[test]
fn a_stop_ends_a_question_of_the_conversation_at_once() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    is_busy(&mut kr);
    let words = "● Bash command · from the general-purpose agent";
    kr.draw(
        &subagent_asks(words)
            .replace("\n Bash command · from the general-purpose agent", "\n Bash command"),
    );
    kr.pass(Duration::from_millis(200));
    kr.stop();
    kr.pass(Duration::from_secs(1));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// A subagent asks at the desk when a report begins the turn that the Stop holds back. An Esc would
/// say no to that question, which nobody has seen.
#[test]
fn a_question_of_a_subagent_right_after_a_stop_waits_for_its_answer() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    let stop = kr.stop();
    kr.until("an answer", |kr| kr.did(stop).is_some());
    assert_eq!(desk.borrow().stopped, [0]);
    desk.borrow_mut().stopped.clear();
    is_busy(&mut kr);
    kr.draw(&subagent_asks("● Working"));
    report_leaves(&mut kr);
    let begins = json!({
        "type": "user", "uuid": "r", "timestamp": "2026-01-01T00:01:02.000Z", "sessionId": "s",
        "message": { "role": "user", "content": REPORTS },
    });
    kr.append("/home/me/.claude/projects/-work/s.jsonl", format!("{begins}\n"));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(8));
    assert!(desk.borrow().stopped.is_empty());
    assert!(kr.card.as_ref().is_some_and(|card| card.text.starts_with("A subagent")));
}

/// Neither two in a row nor one at rest holds back what comes after them.
#[test]
fn another_stop_keeps_no_later_report_back() {
    for rests in [false, true] {
        let (mut kr, desk) = at_the_desk(Desk::default());
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        if rests {
            report_waits(&mut kr);
        }
        let mut stops = vec![kr.stop()];
        if rests {
            kr.until("an answer", |kr| kr.did(stops[0]).is_some());
            report_leaves(&mut kr);
            kr.change(|screen| desk.borrow().draw(screen));
            kr.pass(Duration::from_secs(20));
        }
        stops.push(kr.stop());
        kr.until("both answers", |kr| stops.iter().all(|stop| kr.did(*stop).is_some()));
        desk.borrow_mut().stopped.clear();
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_millis(500));
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
        kr.pass(Duration::from_secs(5));
        assert!(desk.borrow().stopped.is_empty(), "{rests}");
    }
}

/// Whoever stops Claude while much happens doesn't lose what comes a moment later.
#[test]
fn what_did_not_wait_when_stop_came_begins_its_turn_at_once() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    let stop = kr.stop();
    kr.until("an answer", |kr| kr.did(stop).is_some());
    assert_eq!(desk.borrow().stopped, [0]);
    desk.borrow_mut().stopped.clear();
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_millis(300));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert!(desk.borrow().stopped.is_empty());
}

/// The first one did stop Claude, and that one still counts.
#[test]
fn a_second_stop_that_came_to_nothing_takes_nothing_from_the_first() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    kr.stop();
    kr.pass(Duration::from_secs(3));
    assert_eq!(desk.borrow().stopped, [0]);
    (desk.borrow_mut().opened, desk.borrow_mut().stays) = (1, true);
    kr.change(|screen| desk.borrow().draw(screen));
    let stop = kr.stop();
    kr.until("an answer", |kr| kr.did(stop).is_some());
    assert!(matches!(kr.did(stop), Some(Did::No { .. })), "{:?}", kr.did(stop));
    (desk.borrow_mut().opened, desk.borrow_mut().stays) = (0, false);
    desk.borrow_mut().stopped.clear();
    kr.change(|screen| desk.borrow().draw(screen));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// The keys of somebody who moves in the list go on while the way back is walked.
#[test]
fn somebody_who_moves_in_the_list_only_makes_the_way_back_longer() {
    let (mut kr, desk) =
        at_the_desk(Desk { subagents: 6, opened: 2, cursor: Some(5), ..Desk::default() });
    kr.say("Say hello.");
    for cursor in [4, 6, 3, 5] {
        kr.pass(Duration::from_millis(30));
        desk.borrow_mut().cursor = Some(cursor);
        kr.typed_at_the_desk();
        kr.change(|screen| desk.borrow().draw(screen));
    }
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
    assert!(desk.borrow().stopped.is_empty());
}

/// Enter would open that subagent, with the message in its prompt.
#[test]
fn enter_waits_for_somebody_who_goes_into_the_list_after_the_words() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.say("Say hello.");
    for _ in 0..200 {
        kr.pass(Duration::from_millis(5));
        if !desk.borrow().held.is_empty() {
            break;
        }
    }
    desk.borrow_mut().cursor = Some(2);
    kr.typed_at_the_desk();
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
}

/// Then nothing at all goes in, and the phone says so and keeps the words.
#[test]
fn where_the_subagent_stays_on_the_screen_nothing_is_typed() {
    for cursor in [None, Some(0), Some(1)] {
        let stuck = Desk { opened: 1, cursor, stays: true, ..Desk::default() };
        let (mut kr, desk) = at_the_desk(stuck);
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        let said = kr.say("Say hello.");
        kr.pass(Duration::from_secs(30));
        let stop = kr.stop();
        kr.pass(Duration::from_secs(30));
        for wish in [said, stop] {
            let Some(Did::No { text, .. }) = kr.did(wish) else { panic!("{:?}", kr.did(wish)) };
            assert!(text.ends_with("a subagent is open in Terminal. Choose \"main\" there first."));
        }
        assert!(desk.borrow().told.is_empty() && desk.borrow().stopped.is_empty());
    }
}

#[test]
fn a_picture_that_is_half_drawn_is_no_way_back() {
    let (mut kr, desk) = at_the_desk(Desk { opened: 1, half: true, ..Desk::default() });
    kr.say("Say hello.");
    kr.pass(Duration::from_secs(1));
    assert!(desk.borrow().entered && desk.borrow().held.is_empty());
    // Now it has followed.
    (desk.borrow_mut().half, desk.borrow_mut().opened) = (false, 0);
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(3));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
}

/// The screen still shows the cursor on the conversation when it is back in the prompt already.
#[test]
fn enter_goes_in_only_once_the_list_rests() {
    let held = "A half line".to_owned();
    let (mut kr, desk) = at_the_desk(Desk { opened: 1, held: held.clone(), ..Desk::default() });
    kr.typed_at_the_desk();
    desk.borrow_mut().cursor = Some(0);
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(1));
    desk.borrow_mut().cursor = None;
    kr.say("Say hello.");
    kr.pass(Duration::from_millis(50));
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
    assert_eq!(desk.borrow().held, held);
}

/// `kr` lets no Enter through for a message before its words, so that one can't open the
/// conversation. A person who taps "Send" can.
#[test]
fn a_message_that_waited_for_an_answer_is_held_while_a_subagent_is_open() {
    let (mut kr, desk) = at_the_desk(Desk { opened: 1, ..Desk::default() });
    kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let asks = json!({
        "cwd": "/work", "tool_name": "Bash", "tool_input": { "command": "touch it" },
        "transcript_path": "/home/me/.claude/projects/-work/s.jsonl", "tool_use_id": "t1",
    });
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.hook_tells("PreToolUse", &asks);
    kr.hook("PermissionRequest", &asks);
    kr.pass(Duration::from_secs(45));
    kr.say("Say hello.");
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.waits.len(), 1, "{:?} {:?}", desk.borrow().told, kr.items);
    let ask = kr.asks[0].id.clone();
    kr.answer(&ask, Answer::Allow { always: None });
    kr.pass(Duration::from_secs(5));
    assert_eq!(kr.waits[0].stands, Stands::Held);
    assert!(desk.borrow().told.is_empty() && desk.borrow().cursor.is_none());
    let item = kr.waits[0].item.clone();
    // On its way back it waits until nobody types, and doesn't go in by itself meanwhile.
    kr.typed_at_the_desk();
    let wish = kr.send_held(&item);
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())], "{:?}", kr.did(wish));
    assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
    assert!(kr.waits.is_empty() || kr.waits[0].stands != Stands::Held);
}

/// `kr` presses Esc itself where the plugin leaves that to it, and there it would stop the subagent.
#[test]
fn a_subagent_opened_just_before_the_esc_of_a_stop_goes_on() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    let opens = desk.clone();
    kr.before_typed(move |screen| {
        opens.borrow_mut().opened = 1;
        opens.borrow().draw(screen);
    });
    let stop = kr.stop();
    kr.pass(Duration::from_secs(5));
    assert!(!matches!(kr.did(stop), Some(Did::Plain)));
    assert_eq!(desk.borrow().stopped, [0], "{:?}", kr.did(stop));
}

/// Down goes through each row of it first, and the terminal's own cursor shows that.
#[test]
fn the_way_back_through_a_long_draft_takes_no_time() {
    let held = ["one", "two", "three", "four", "five", "six", "seven", "eight"].join("\n");
    let (mut kr, desk) = at_the_desk(Desk { opened: 1, held: held.clone(), ..Desk::default() });
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(2));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    let stop = kr.stop();
    kr.pass(Duration::from_millis(1500));
    assert_eq!(desk.borrow().stopped, [0], "{:?}", kr.did(stop));
    assert_eq!(desk.borrow().held, held);
}

/// The list follows a moment after the name of the subagent.
#[test]
fn a_subagent_that_is_just_being_opened_gets_no_message() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    (desk.borrow_mut().opened, desk.borrow_mut().half, desk.borrow_mut().entered) = (1, true, true);
    kr.change(|screen| desk.borrow().draw(screen));
    kr.say("Say hello.");
    kr.pass(Duration::from_millis(150));
    desk.borrow_mut().half = false;
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(4));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
}

/// Their Up is on its way when the screen still shows the cursor on the conversation. Enter would
/// send their half line to the subagent.
#[test]
fn enter_waits_for_a_key_of_the_desk_that_is_drawn_late() {
    let held = "A half line".to_owned();
    let on = Desk { opened: 1, held: held.clone(), cursor: Some(0), ..Desk::default() };
    let (mut kr, desk) = at_the_desk(on);
    kr.typed_at_the_desk();
    desk.borrow_mut().cursor = None;
    kr.say("Say hello.");
    kr.pass(Duration::from_millis(700));
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
    assert_eq!(desk.borrow().held, held);
}

/// A turn that begins by itself after a Stop ends too. Only Esc may go in for that, and in the list
/// it leaves that first.
#[test]
fn a_turn_after_a_stop_ends_also_with_the_cursor_in_the_list() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    kr.stop();
    kr.pass(Duration::from_secs(3));
    assert_eq!(desk.borrow().stopped, [0]);
    (desk.borrow_mut().cursor, desk.borrow_mut().stopped) = (Some(1), Vec::new());
    kr.change(|screen| desk.borrow().draw(screen));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// It began in time, and only its Esc has to wait.
#[test]
fn a_turn_right_after_a_stop_ends_however_long_its_esc_waits() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    report_waits(&mut kr);
    let stop = kr.stop();
    kr.until("an answer", |kr| kr.did(stop).is_some());
    kr.pass(Duration::from_millis(4500));
    (desk.borrow_mut().cursor, desk.borrow_mut().stopped) = (Some(1), Vec::new());
    kr.change(|screen| desk.borrow().draw(screen));
    desk.borrow_mut().late = true;
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": REPORTS }));
    kr.pass(Duration::from_millis(700));
    desk.borrow_mut().late = false;
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// The same with somebody who was in the prompt a moment ago: their keys aren't on the screen yet,
/// and Enter would open the subagent that they are on.
#[test]
fn enter_waits_for_the_keys_of_somebody_who_leaves_the_prompt() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.say("Say hello.");
    for _ in 0..200 {
        kr.pass(Duration::from_millis(5));
        if !desk.borrow().held.is_empty() {
            break;
        }
    }
    desk.borrow_mut().cursor = Some(2);
    kr.typed_at_the_desk();
    kr.pass(Duration::from_millis(700));
    assert_eq!(desk.borrow().opened, 0);
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
}

/// Their Up comes in the moment in which the plugin only looks whether the list rests.
#[test]
fn enter_waits_for_a_key_that_comes_while_the_list_rests() {
    let held = "A half line".to_owned();
    let on = Desk { opened: 1, held: held.clone(), cursor: Some(0), ..Desk::default() };
    let (mut kr, desk) = at_the_desk(on);
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(2));
    kr.say("Say hello.");
    kr.pass(Duration::from_millis(80));
    kr.typed_at_the_desk();
    desk.borrow_mut().cursor = None;
    kr.pass(Duration::from_millis(700));
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, "Say hello.".to_owned())]);
    assert_eq!(desk.borrow().held, held);
}

/// The key of the message isn't drawn yet when the Stop goes on with the way back. The same once more
/// would be in the prompt, and Enter would send the half line to the subagent.
#[test]
fn a_stop_waits_for_the_key_of_a_message_on_its_way_back() {
    let held = "A half line".to_owned();
    let on = Desk { opened: 1, held: held.clone(), cursor: Some(1), ..Desk::default() };
    let (mut kr, desk) = at_the_desk(on);
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(2));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    desk.borrow_mut().late = true;
    kr.say("Say hello.");
    kr.pass(Duration::from_millis(100));
    assert_eq!(desk.borrow().cursor, Some(0));
    kr.stop();
    kr.pass(Duration::from_millis(500));
    let first = Desk { opened: 1, held: held.clone(), cursor: Some(0), ..Desk::default() };
    kr.change(|screen| first.draw(screen));
    kr.pass(Duration::from_millis(400));
    desk.borrow_mut().late = false;
    kr.change(|screen| desk.borrow().draw(screen));
    kr.pass(Duration::from_secs(5));
    assert!(desk.borrow().told.is_empty(), "{:?}", desk.borrow().told);
    assert_eq!((desk.borrow().stopped.as_slice(), desk.borrow().held.as_str()), (&[0][..], &*held));
}

/// On the full screen the person sees where the key goes, and nothing leads them away from there.
#[test]
fn esc_on_the_full_screen_stays_a_key_in_the_list_and_in_a_subagent() {
    for (opened, cursor) in [(0, Some(1)), (1, None)] {
        let (mut kr, desk) = at_the_desk(Desk { opened, cursor, ..Desk::default() });
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        let key = kr.wish(Wish::Keys { keys: vec!["esc".to_owned()] });
        kr.pass(Duration::from_secs(3));
        assert!(matches!(kr.did(key), Some(Did::Plain)), "{:?}", kr.did(key));
        assert_eq!((desk.borrow().opened, desk.borrow().cursor), (opened, cursor));
        assert!(desk.borrow().stopped.is_empty());
    }
}

/// The Enter at the desk that opens it is on its way when the phone's Stop comes.
#[test]
fn a_stop_waits_a_moment_for_somebody_who_opens_a_subagent() {
    // The computer can be so busy that Claude Code draws it late.
    for drawn in [150, 700, 900] {
        let (mut kr, desk) = at_the_desk(Desk::default());
        kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
        desk.borrow_mut().opened = 1;
        kr.typed_at_the_desk();
        kr.stop();
        kr.pass(Duration::from_millis(drawn));
        assert!(desk.borrow().stopped.is_empty(), "{drawn}");
        kr.change(|screen| desk.borrow().draw(screen));
        kr.pass(Duration::from_secs(4));
        assert_eq!(desk.borrow().stopped, [0], "{drawn}");
    }
}

/// A mouse that moves counts as typed too. The phone hears that Claude goes on, and the next tap
/// ends that.
#[test]
fn a_stop_beside_the_list_goes_in_only_once_the_desk_rests() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.typed_at_the_desk();
    let stop = kr.stop();
    for _ in 0..30 {
        kr.typed_at_the_desk();
        kr.pass(Duration::from_millis(100));
    }
    let Some(Did::No { text, .. }) = kr.did(stop) else { panic!("{:?}", kr.did(stop)) };
    assert_eq!(text, "Claude Code still works. Tap Stop again.");
    assert!(desk.borrow().stopped.is_empty());
    let stop = kr.stop();
    kr.pass(Duration::from_millis(1500));
    assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// Without subagents there is nothing that such a mouse could keep it from.
#[test]
fn a_stop_waits_for_no_mouse_where_no_list_is() {
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, ..Desk::default() });
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.typed_at_the_desk();
    kr.stop();
    kr.pass(Duration::from_millis(100));
    assert_eq!(desk.borrow().stopped, [0]);
}

/// Somebody presses "!" there in the moment in which the words go in. They stand in the box then as
/// a command of the shell's, and no Enter follows.
#[test]
fn a_long_message_after_an_exclamation_mark_is_not_sent() {
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, ..Desk::default() });
    let words = "touch it. ".repeat(20);
    let types = desk.clone();
    kr.before_typed(move |_| types.borrow_mut().shell = true);
    let wish = kr.say(&words);
    kr.pass(Duration::from_millis(150));
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(20));
    assert!(desk.borrow().shell && desk.borrow().held.starts_with("touch it."));
    let Some(Did::No { text, .. }) = kr.did(wish) else { panic!("{:?}", kr.did(wish)) };
    assert!(text.starts_with("Your message is in Claude Code's box, but not sent."), "{text}");
    assert!(desk.borrow().told.is_empty());
}

/// `kr` presses it without a look where the plugin leaves that to it.
#[test]
fn an_esc_that_is_refused_beside_the_list_is_not_left_to_kr() {
    let (mut kr, desk) = at_the_desk(Desk::default());
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "Make it" }));
    kr.next_typed(Typed::No { why: Not::Late });
    let stop = kr.stop();
    kr.pass(Duration::from_secs(5));
    let Some(Did::No { text, .. }) = kr.did(stop) else { panic!("{:?}", kr.did(stop)) };
    assert_eq!(text, "Claude Code still works. Tap Stop again.");
    assert!(desk.borrow().stopped.is_empty());
}

/// The first piece of it stands in the prompt when `kr` looks for the words of a dialog.
#[test]
fn a_long_message_can_have_the_words_of_the_list_in_it() {
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, ..Desk::default() });
    let words = format!("Enter to view it, ESC to cancel. {}", "And so on, please. ".repeat(20));
    kr.say(&words);
    kr.pass(Duration::from_secs(5));
    assert_eq!(desk.borrow().told, [(0, words.trim().to_owned())]);
}

/// Its name stands where a subagent's would. That it is none has to be found out only once.
#[test]
fn a_conversation_with_a_name_takes_messages_without_a_pause() {
    let (mut kr, desk) = at_the_desk(Desk { subagents: 0, named: true, ..Desk::default() });
    kr.say("Say hello.");
    kr.pass(Duration::from_secs(4));
    kr.say("And once more.");
    kr.pass(Duration::from_millis(700));
    assert_eq!(desk.borrow().told.len(), 2);
}

/// Then it opens the tasks, and the words stay in the prompt behind them.
#[test]
fn a_message_is_not_sent_when_the_desk_goes_to_the_tasks_just_before_enter() {
    for (words, theirs) in [("Say hello.", ""), ("/review", ""), ("Say hello.", "A half line")] {
        let on = Desk { tasks: true, held: theirs.to_owned(), ..Desk::default() };
        let (mut kr, desk) = at_the_desk(on);
        let wish = kr.say(words);
        for _ in 0..100 {
            kr.pass(Duration::from_millis(10));
            if desk.borrow().held == words {
                break;
            }
        }
        let goes = desk.clone();
        kr.before_typed(move |_| goes.borrow_mut().on_tasks = true);
        kr.pass(Duration::from_secs(20));
        assert!(desk.borrow().listed && desk.borrow().told.is_empty());
        assert!(
            matches!(kr.did(wish), Some(Did::No { .. })),
            "{words} {theirs} {:?}",
            kr.did(wish)
        );
    }
}

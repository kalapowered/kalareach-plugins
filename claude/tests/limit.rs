// SPDX-License-Identifier: Apache-2.0

//! What a phone gets once a limit of the account is reached: the menu that Claude Code opens, without
//! the rows that cost money.

mod support;

use kr_plugin::api::talk::{Answer, Ask, AskWhat, QuestionReply, SessionState, What};
use kr_plugin::api::{Did, Row, Screen, Taken, Want};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use support::Scene;

const LIMIT: &str = "You've hit your weekly limit · resets Jan 2, 2027 at 3pm";
const STOP: &str = "Stop and wait for limit to reset";
const WAIT: &str = "Wait here, then continue automatically at Jan 2, 2027 at 3pm";
const PROMPT: &str = "❯ hello\n────────\n❯\n────────\n  ⏸ manual mode on";
const FUNDS: &str = "Add funds to continue with usage credits";

/// Its text, and the whole row of each choice.
fn question(ask: &Ask) -> (&str, Vec<&str>) {
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    let names = questions[0].choices.iter().map(|choice| choice.id.as_str()).collect();
    (&questions[0].text, names)
}

fn picks(ask: &Ask, name: &str) -> Answer {
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    let choice = questions[0].choices.iter().find(|choice| choice.id == name).unwrap();
    let question = questions[0].id.clone();
    let choices = vec![choice.id.clone()];
    Answer::Replies { replies: vec![QuestionReply { question, choices, text: None }] }
}

#[test]
fn from_a_phone_it_can_wait_and_go_on_by_itself() {
    let mut scene = Scene::open("limit");
    scene.to("ready");
    scene.kr.say("Reply with exactly: hello");
    scene.to("the menu");
    let ask = scene.asked();
    let text = format!("{LIMIT}. Adding funds is only possible at the computer.");
    assert_eq!(question(&ask), (text.as_str(), vec![STOP, WAIT]));
    // The phone rings for the question, and not for the end of the turn as well.
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    assert!(scene.kr.card.is_none(), "{:?}", scene.kr.card);
    // Words would answer the menu.
    let wish = scene.kr.say("And then?");
    assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
    scene.kr.answer(&ask.id, picks(&ask, WAIT));
    scene.to("it waits");
    assert!(matches!(scene.kr.answered.last(), Some((_, Taken::Taken))), "{:?}", scene.kr.answered);
    // For two days it neither works nor needs anybody.
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    assert!(scene.kr.asks.is_empty() && scene.kr.card.is_none());
    let asked = format!("asked -> {WAIT}");
    let goes_on = "note: Claude Code will continue automatically at Jan 2, 2027 at 3pm.";
    let short = scene.in_short();
    assert!(short.contains(&asked), "{short:?}");
    assert!(short.iter().any(|row| row.starts_with(goes_on)), "{short:?}");

    // A message meanwhile is refused as the first was, and the phone hears of that.
    scene.kr.say("Reply with exactly: again");
    scene.to("refused again, and it still waits");
    let state = &scene.kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
    assert!(scene.kr.asks.is_empty(), "{:?}", scene.kr.asks);
    scene.to("it waits no more");
    let last = scene.in_short().pop().unwrap();
    assert!(last.starts_with("note: Automatic continue cancelled"), "{last}");
    assert_eq!(scene.said(), ["Reply with exactly: hello", "Reply with exactly: again"]);
}

/// The menu with these rows, and the cursor on one of them.
fn shows(names: &[&str], at: usize) -> String {
    let cursor = |row| if row == at { "❯" } else { " " };
    let name = |(row, name)| format!("  {} {}. {name}\n", cursor(row), row + 1);
    let names: String = names.iter().enumerate().map(name).collect();
    let rule = "─".repeat(100);
    format!(
        "❯ hello\n  ⎿  {LIMIT}\n{rule}\n  What do you want to do?\n\n{names}\n  enter to confirm · esc \
         to cancel"
    )
}

/// What stands below the prompt while it waits.
const WAITS: &str = "  ⚠ Usage limit reached · limit resets Jan 2, 2027 at 3pm\n    Continuing \
                     automatically at Jan 2, 2027 at 3pm · esc to cancel\n  ⏸ manual mode on";
const RULES: &str = "────────\n❯\n────────\n";

type Picked = Rc<RefCell<Option<&'static str>>>;

fn at_menu(names: &'static [&'static str]) -> (Kr, Picked) {
    let (mut kr, taken) = menu_opens(names, false);
    kr.pass(Duration::from_secs(4));
    (kr, taken)
}

/// Claude Code's menu, with these rows, just after a turn. It has taken the last Enter on the row
/// that is returned. `stuck`: it draws nothing for a key.
fn menu_opens(names: &'static [&'static str], stuck: bool) -> (Kr, Picked) {
    let (mut kr, taken) = works(names, stuck);
    kr.draw(&shows(names, 0));
    fails(&mut kr);
    (kr, taken)
}

fn fails(kr: &mut Kr) {
    let said = format!("{LIMIT} (Africa/Cairo) · out of usage credits");
    let failed = json!({ "cwd": "/work", "error": "rate_limit", "last_assistant_message": said });
    kr.hook_tells("StopFailure", &failed);
}

/// A turn runs that will end at the limit.
fn works(names: &'static [&'static str], stuck: bool) -> (Kr, Picked) {
    let draw = |screen: &mut Screen, text: &str| {
        let row = |(at, text): (u16, &str)| (at, Row { text: text.to_owned(), ..Row::default() });
        screen.rows = (0..).zip(text.lines()).map(row).collect();
        screen.paste = true;
    };
    let taken = Rc::new(RefCell::new(None));
    let (mut at, takes) = (0_usize, taken.clone());
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(|_, _| (Vec::new(), 1))
        .on_type(move |screen, bytes| {
            match bytes {
                b"\x1b[A" => at = at.saturating_sub(1),
                b"\x1b[B" => at = (at + 1).min(names.len() - 1),
                b"\r" => *takes.borrow_mut() = Some(names[at]),
                b"\x1b" => *takes.borrow_mut() = Some("esc"),
                other => panic!("{other:?} was typed"),
            }
            let closed = takes.borrow().is_some();
            if !stuck {
                draw(screen, &if closed { PROMPT.to_owned() } else { shows(names, at) });
            }
        })
        .start();
    kr.change(|screen| draw(screen, PROMPT));
    let path = "/home/me/.claude/projects/-work/s.jsonl";
    let begins = json!({ "cwd": "/work", "source": "startup", "transcript_path": path });
    kr.hook_tells("SessionStart", &begins);
    kr.pass(Duration::from_secs(1));
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "hello" }));
    (kr, taken)
}

#[test]
fn no_way_leads_to_a_row_that_costs_money() {
    // Wherever that row stands, and with the cursor on it.
    let menus: [&[&str]; 3] = [&[STOP, WAIT, FUNDS], &[FUNDS, STOP, WAIT], &[STOP, FUNDS, WAIT]];
    for names in menus {
        for (wanted, denies) in [(STOP, false), (WAIT, false), (STOP, true)] {
            let (mut kr, taken) = at_menu(names);
            let ask = kr.asks[0].clone();
            assert_eq!(question(&ask).1, [STOP, WAIT]);
            let no = Answer::Deny { say: None };
            kr.answer(&ask.id, if denies { no } else { picks(&ask, wanted) });
            kr.pass(Duration::from_secs(5));
            assert_eq!(*taken.borrow(), Some(wanted), "{names:?}");
            assert!(matches!(kr.answered.last(), Some((_, Taken::Taken))), "{:?}", kr.answered);
            // It stopped at the limit, as it says without a menu.
            let state = &kr.shows.state;
            assert!(
                matches!(state, Some(SessionState::Finished { failed: true, .. })),
                "{state:?}"
            );
        }
    }
}

#[test]
fn a_menu_with_nothing_for_free_can_only_be_closed() {
    // Neither `kr` nor the manifest has a word of these.
    let (kr, _) = at_menu(&["Upgrade to Team", "Get more usage"]);
    assert!(kr.asks.is_empty(), "{:?}", kr.asks);
    let card = kr.card.as_ref().expect("a card of the screen");
    assert!(card.only_back, "{card:?}");
    // It rings, and not the end of the turn as well.
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
}

#[test]
fn a_menu_that_is_drawn_otherwise_can_only_be_closed() {
    let sells = shows(&["Upgrade to Team", "Get more usage"], 0);
    let known = shows(&[STOP, WAIT, FUNDS], 0);
    let agrees = "  By continuing you agree to the terms.\n\n  What do you want to do?";
    for menu in [
        // The conversation has a name, which stands below.
        format!("{sells}\n{} my work ─", "─".repeat(88)),
        known.replace("  What do you want to do?", agrees),
        known.replace("enter to confirm", "enter to agree"),
    ] {
        let (mut kr, _) = works(&[], false);
        kr.draw(&menu);
        fails(&mut kr);
        kr.pass(Duration::from_secs(4));
        assert!(kr.asks.is_empty(), "{menu}\n{:?}", kr.asks);
        assert!(kr.card.as_ref().is_some_and(|card| card.only_back), "{menu}\n{:?}", kr.card);
    }
}

/// The menu has rung. `kr` rings for an end only after it has seen the work.
#[test]
fn what_is_picked_at_the_limit_rings_no_more() {
    for names in [&[STOP, WAIT], &["Upgrade to Team", "Get more usage"]] {
        let (mut kr, _) = at_menu(names);
        let from = kr.wants.len();
        match kr.asks.first().cloned() {
            Some(ask) => kr.answer(&ask.id, picks(&ask, STOP)),
            None => kr.draw(PROMPT),
        }
        kr.pass(Duration::from_secs(5));
        let state = &kr.shows.state;
        assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
        let works = |want: &Want| matches!(want, Want::Show(show) if matches!(show.state, Some(SessionState::Working { .. })));
        assert!(!kr.wants[from..].iter().any(works), "{:?}", &kr.wants[from..]);
    }
}

/// The hook that says that the turn is over may come after the menu.
#[test]
fn the_phone_rings_once_also_where_the_menu_comes_first() {
    let (mut kr, _) = works(&[STOP, WAIT], false);
    kr.draw(&shows(&[STOP, WAIT], 0));
    kr.pass(Duration::from_secs(1));
    assert_eq!((kr.asks.len(), &kr.shows.state), (1, &Some(SessionState::Idle)));
    fails(&mut kr);
    kr.pass(Duration::from_secs(4));
    assert_eq!((kr.asks.len(), &kr.shows.state), (1, &Some(SessionState::Idle)));
}

#[test]
fn a_menu_that_comes_a_moment_later_is_asked_too() {
    let (mut kr, _) = works(&[STOP, WAIT], false);
    fails(&mut kr);
    kr.pass(Duration::from_millis(500));
    assert!(matches!(kr.shows.state, Some(SessionState::Working { .. })), "{:?}", kr.shows.state);
    kr.draw(&shows(&[STOP, WAIT], 0));
    kr.pass(Duration::from_secs(1));
    assert_eq!((kr.asks.len(), &kr.shows.state), (1, &Some(SessionState::Idle)));
    // Without one, it is a turn that failed.
    let (mut kr, _) = works(&[], false);
    fails(&mut kr);
    kr.pass(Duration::from_secs(2));
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
}

#[test]
fn no_esc_of_ours_ends_the_wait() {
    let (mut kr, _) = at_menu(&[STOP, WAIT]);
    kr.typed_at_the_desk();
    let waits = format!("❯ hello\n{RULES}{WAITS}");
    kr.draw(&waits);
    kr.pass(Duration::from_secs(4));
    // A message meanwhile is refused. A Stop that comes just then has nothing to stop.
    kr.hook_tells("UserPromptSubmit", &json!({ "cwd": "/work", "prompt": "again" }));
    fails(&mut kr);
    let stop = kr.stop();
    kr.pass(Duration::from_secs(5));
    assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
    assert!(kr.typed.is_empty(), "{:?}", kr.typed);
}

#[test]
fn a_draft_at_the_desk_hides_that_it_waits_and_ends_nothing() {
    let (mut kr, _) = at_menu(&[STOP, WAIT]);
    kr.typed_at_the_desk();
    kr.draw(&format!("❯ hello\n{RULES}{WAITS}"));
    kr.pass(Duration::from_secs(4));
    kr.typed_at_the_desk();
    kr.draw("❯ hello\n────────\n❯ and then\n────────\n  ⏸ manual mode on");
    kr.pass(Duration::from_secs(10));
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
    // Another conversation has no such limit.
    let clear = json!({ "cwd": "/work", "source": "clear",
                        "transcript_path": "/home/me/.claude/projects/-work/t.jsonl" });
    kr.hook_tells("SessionStart", &clear);
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(4));
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
}

/// The cursor may stand on another row by the time that the next key is read.
#[test]
fn nothing_is_confirmed_unless_the_cursor_is_seen_to_move() {
    let (mut kr, taken) = menu_opens(&[STOP, WAIT, FUNDS], true);
    kr.pass(Duration::from_secs(4));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, WAIT));
    kr.pass(Duration::from_secs(10));
    assert_eq!(*taken.borrow(), None);
    let typed: Vec<_> = kr.typed.iter().map(|typing| typing.bytes.clone()).collect();
    assert_eq!(typed, [b"\x1b[B"]);
    assert!(matches!(kr.answered.last(), Some((_, Taken::Refused { .. }))), "{:?}", kr.answered);
    // Claude Code may still take that key, and the cursor would be on the row that costs money by the
    // time of the next Enter. So it isn't asked again, also not by the next instance.
    for _ in 0..2 {
        assert!(kr.asks.is_empty(), "{:?}", kr.asks);
        assert!(kr.card.as_ref().is_some_and(|card| card.only_back), "{:?}", kr.card);
        kr.restart();
        kr.pass(Duration::from_secs(4));
    }
    // Until the cursor is seen somewhere else.
    // Each instance of a test makes the same ids.
    kr.answered.clear();
    kr.draw(&shows(&[STOP, WAIT, FUNDS], 1));
    kr.pass(Duration::from_secs(4));
    assert_eq!(question(&kr.asks[0]).1, [STOP, WAIT]);
}

#[test]
fn a_menu_that_closes_late_has_taken_the_answer() {
    let (mut kr, _) = menu_opens(&[STOP, WAIT, FUNDS], true);
    kr.pass(Duration::from_secs(4));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, STOP));
    kr.pass(Duration::from_secs(5));
    assert!(kr.answered.is_empty(), "{:?}", kr.answered);
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(1));
    assert!(matches!(kr.answered.last(), Some((_, Taken::Taken))), "{:?}", kr.answered);
    let replies = kr.items.iter().filter_map(|(_, what)| match what {
        What::Asked { reply, .. } => reply.as_deref(),
        _ => None,
    });
    assert_eq!(replies.collect::<Vec<_>>(), [STOP]);
}

/// Claude Code may read a second Enter in whatever comes after the menu.
#[test]
fn an_enter_that_does_not_show_is_the_only_one() {
    let (mut kr, taken) = menu_opens(&[STOP, WAIT, FUNDS], true);
    kr.pass(Duration::from_secs(4));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, STOP));
    kr.pass(Duration::from_secs(10));
    assert_eq!(*taken.borrow(), Some(STOP));
    for _ in 0..2 {
        assert!(kr.asks.is_empty(), "{:?}", kr.asks);
        assert!(kr.card.as_ref().is_some_and(|card| card.only_back), "{:?}", kr.card);
        kr.restart();
        kr.pass(Duration::from_secs(4));
    }
    assert_eq!(kr.typed.len(), 1, "{:?}", kr.typed);
}

/// `kr` may be killed right after the key, and the menu may change its words.
#[test]
fn the_next_instance_knows_of_a_key_that_does_not_show() {
    let (mut kr, taken) = menu_opens(&[STOP, WAIT, FUNDS], true);
    // By then it looks only every half a minute.
    kr.pass(Duration::from_secs(20));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, WAIT));
    while kr.typed.is_empty() {
        kr.pass(Duration::from_millis(5));
    }
    kr.restart();
    // Until then `kr` keeps a question that nobody asks again.
    kr.pass(Duration::from_secs(12));
    assert!(kr.asks.is_empty(), "{:?}", kr.asks);
    kr.draw(&shows(&[STOP, WAIT, "Add funds"], 0));
    kr.pass(Duration::from_secs(4));
    assert!(kr.asks.is_empty() && taken.borrow().is_none(), "{:?}", kr.asks);
}

#[test]
fn a_turn_that_ends_at_the_limit_as_kr_restarts_has_failed() {
    let (mut kr, _) = works(&[], false);
    fails(&mut kr);
    kr.pass(Duration::from_millis(300));
    kr.restart();
    kr.pass(Duration::from_secs(4));
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
}

#[test]
fn a_hook_that_comes_after_the_answer_ends_no_wait() {
    let (mut kr, _) = works(&[STOP, WAIT], false);
    kr.draw(&shows(&[STOP, WAIT], 0));
    kr.pass(Duration::from_secs(1));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, WAIT));
    kr.pass(Duration::from_millis(500));
    kr.draw(&format!("❯ hello\n{RULES}{WAITS}"));
    kr.pass(Duration::from_secs(2));
    fails(&mut kr);
    kr.pass(Duration::from_secs(4));
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
}

#[test]
fn nothing_is_confirmed_while_somebody_types_at_the_desk() {
    let (mut kr, taken) = at_menu(&[STOP, WAIT, FUNDS]);
    let ask = kr.asks[0].clone();
    kr.typed_at_the_desk();
    kr.answer(&ask.id, picks(&ask, STOP));
    for _ in 0..8 {
        kr.pass(Duration::from_secs(1));
        assert!(kr.typed.is_empty() && taken.borrow().is_none());
        kr.typed_at_the_desk();
    }
    assert!(matches!(kr.answered.last(), Some((_, Taken::Refused { .. }))), "{:?}", kr.answered);
}

/// Claude Code hangs, and takes that key only with the ones from the phone: the row below would be
/// confirmed, and that can be the one that costs money.
#[test]
fn nothing_is_confirmed_once_somebody_has_typed_in_the_menu() {
    for (wanted, restarts) in [(STOP, false), (WAIT, false), (WAIT, true)] {
        let (mut kr, taken) = at_menu(&[STOP, WAIT, FUNDS]);
        let ask = kr.asks[0].clone();
        kr.typed_at_the_desk();
        kr.pass(Duration::from_secs(60));
        if restarts {
            kr.restart();
        } else {
            kr.answer(&ask.id, picks(&ask, wanted));
            kr.pass(Duration::from_secs(8));
            let last = kr.answered.last();
            assert!(matches!(last, Some((_, Taken::Refused { .. }))), "{last:?}");
        }
        // The desk's own key draws nothing yet, and a phone isn't asked again. After a restart `kr`
        // keeps a question for a while that nobody asks again.
        kr.change(|_| {});
        kr.pass(Duration::from_secs(12));
        assert!(kr.asks.is_empty(), "{:?}", kr.asks);
        assert!(kr.typed.is_empty() && taken.borrow().is_none(), "{:?}", kr.typed);
        // What is left is to close it.
        assert!(kr.card.as_ref().is_some_and(|card| card.only_back), "{:?}", kr.card);
    }
}

/// In the moment in which the menu comes, before anybody has looked at it.
#[test]
fn a_key_that_comes_with_the_menu_counts_too() {
    let (mut kr, taken) = works(&[STOP, WAIT, FUNDS], false);
    kr.pass(Duration::from_secs(1));
    kr.draw(&shows(&[STOP, WAIT, FUNDS], 0));
    kr.typed_at_the_desk();
    fails(&mut kr);
    kr.pass(Duration::from_secs(4));
    assert!(kr.asks.is_empty() && taken.borrow().is_none(), "{:?}", kr.asks);
    assert!(kr.card.as_ref().is_some_and(|card| card.only_back), "{:?}", kr.card);
}

/// The next menu begins anew.
#[test]
fn what_was_typed_before_the_menu_came_does_not_count() {
    let (mut kr, taken) = works(&[STOP, WAIT, FUNDS], false);
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(5));
    kr.draw(&shows(&[STOP, WAIT, FUNDS], 0));
    fails(&mut kr);
    kr.pass(Duration::from_secs(4));
    let ask = kr.asks[0].clone();
    kr.answer(&ask.id, picks(&ask, WAIT));
    kr.pass(Duration::from_secs(5));
    assert_eq!(*taken.borrow(), Some(WAIT));
}

#[test]
fn a_menu_that_the_desk_closes_at_once_leaves_a_turn_that_failed() {
    let (mut kr, _) = menu_opens(&[STOP, WAIT, FUNDS], false);
    kr.typed_at_the_desk();
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(4));
    assert!(kr.asks.is_empty(), "{:?}", kr.asks);
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
}

#[test]
fn a_terminal_of_thirty_columns_shows_that_it_goes_on_too() {
    let (mut kr, taken) = at_menu(&[STOP, WAIT, FUNDS]);
    // The prompt may be back before what stands below it.
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(1));
    let waits = "  Usage limit reached · limit\n  resets Jan 2, 2027 at 3pm\n  Continuing automatically at\n  \
                 Jan 2, 2027 at 3pm · esc to…";
    kr.draw(&format!("{PROMPT}\n{waits}"));
    kr.pass(Duration::from_secs(20));
    assert_eq!(kr.shows.state, Some(SessionState::Idle));
    assert_eq!(kr.shows.line.as_deref(), Some("Continuing automatically at Jan 2, 2027 at 3pm"));
    // Any Esc would end that.
    let stop = kr.stop();
    kr.pass(Duration::from_secs(10));
    assert!(matches!(kr.did(stop), Some(Did::Done)), "{:?}", kr.did(stop));
    assert!(kr.typed.is_empty() && taken.borrow().is_none(), "{:?}", kr.typed);
    // Somebody ends it at the desk.
    kr.typed_at_the_desk();
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(2));
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
}

#[test]
fn the_question_goes_with_the_menu_and_stays_over_a_restart() {
    let (mut kr, taken) = at_menu(&[STOP, WAIT, FUNDS]);
    let ask = kr.asks[0].clone();
    kr.restart();
    kr.pass(Duration::from_secs(4));
    assert_eq!(kr.asks.len(), 1, "{:?}", kr.asks);
    assert_eq!((&kr.asks[0].id, question(&kr.asks[0])), (&ask.id, question(&ask)));
    // The desk leaves it with Esc.
    kr.typed_at_the_desk();
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(4));
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
    assert!(kr.asks.is_empty() && taken.borrow().is_none(), "{:?}", kr.asks);
    let asked = kr.items.iter().find_map(|(_, what)| match what {
        What::Asked { title, reply, .. } => Some((title.as_str(), reply.as_deref())),
        _ => None,
    });
    assert_eq!(asked, Some((LIMIT, Some("Answered in Terminal"))));

    // Also where that happens while nobody looks.
    let (mut kr, _) = at_menu(&[STOP, WAIT, FUNDS]);
    // It is gone by the first look of the next instance.
    kr.restart();
    kr.draw(PROMPT);
    kr.pass(Duration::from_secs(4));
    let replies = kr.items.iter().filter_map(|(_, what)| match what {
        What::Asked { reply, .. } => Some(reply.as_deref()),
        _ => None,
    });
    assert_eq!(replies.collect::<Vec<_>>(), [Some("Answered in Terminal")]);
    let state = &kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
}

// SPDX-License-Identifier: Apache-2.0

//! A Codex that runs without `kr codex`: a phone has its screen, its menus as cards, and may type
//! into its box while it rests.

use kr_plugin::api::talk::{What, Why};
use kr_plugin::api::{Did, Row, Screen, Shown};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;

const HINT: &str = "Ask Codex to do anything";

/// Draws Codex at rest, with this in its box.
fn at_rest(screen: &mut Screen, held: &str) {
    let words = if held.is_empty() { HINT } else { held };
    let mut lines: Vec<String> = words.split('\n').map(|line| format!("  {line}")).collect();
    lines[0] = format!("› {}", lines[0].trim_start());
    let last = 2 + lines.len() - 1;
    let column = if held.is_empty() { 2 } else { lines[lines.len() - 1].chars().count() };
    let all = ["• Done.", ""].map(str::to_owned).into_iter().chain(lines);
    let all = all.chain([String::new(), "  gpt-6 · ~/work".to_owned()]);
    screen.rows = (0..).zip(all).map(|(at, text)| (at, Row { text, ..Row::default() })).collect();
    screen.cursor = (last as u16, column as u16);
    screen.cursor_shown = true;
    screen.paste = true;
}

/// Codex as far as its box goes: words stay in it, Enter sends them, Ctrl+U deletes a line.
fn types(screen: &mut Screen, bytes: &[u8], held: &mut String) {
    let text = String::from_utf8_lossy(bytes).replace("\x1b[200~", "").replace("\x1b[201~", "");
    for key in text.chars() {
        match key {
            '\r' => held.clear(),
            '\x15' if held.ends_with('\n') => drop(held.pop()),
            '\x15' => held.truncate(held.rfind('\n').map_or(0, |at| at + 1)),
            '\x03' | '\x04' | '\x1b' => {}
            key => held.push(key),
        }
    }
    at_rest(screen, held);
}

/// It has drawn nothing yet.
fn new() -> Kr {
    let mut held = String::new();
    let kr = Kr::new(kr_codex::plugin(), program("codex"));
    kr.on_type(move |screen, bytes| types(screen, bytes, &mut held)).start()
}

fn codex() -> Kr {
    let mut kr = new();
    kr.change(|screen| at_rest(screen, ""));
    kr
}

#[track_caller]
fn done(kr: &Kr, wish: u64) {
    assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
}

#[track_caller]
fn refused(kr: &Kr, wish: u64, part: &str) {
    let Some(Did::No { text, .. }) = kr.did(wish) else { panic!("{:?}", kr.did(wish)) };
    assert!(text.contains(part), "{text}");
}

#[test]
fn types_words_and_then_enter() {
    let mut kr = codex();
    let wish = kr.say("fix it");
    assert_eq!(kr.all_typed(), "fix it", "Enter right behind them would be a line of them");
    kr.pass(Duration::from_secs(1));
    done(&kr, wish);
    assert_eq!(kr.all_typed(), "fix it\r");

    // Over a file's name at the end Codex has a list open, which a space closes.
    let wish = kr.say("read this\nand @README");
    kr.pass(Duration::from_secs(1));
    done(&kr, wish);
    let typed = kr.all_typed();
    assert!(typed.ends_with("\x1b[200~read this\nand @README \x1b[201~\r"), "{typed:?}");
}

#[test]
fn words_wait_for_a_codex_that_starts() {
    let mut kr = new();
    kr.say("fix it");
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.all_typed(), "");
    assert!(matches!(kr.shows.screen, Some(Shown::Rows { .. })), "its screen is there to look at");
    kr.change(|screen| at_rest(screen, ""));
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.all_typed(), "fix it\r");
}

#[test]
fn a_tool_server_that_hangs_keeps_no_words_back() {
    let mut held = String::new();
    // Codex's title spins until the server has started, and it offers to queue what is typed.
    let new = |screen: &mut Screen, held: &str| {
        at_rest(screen, held);
        screen.title = "\u{280b} work".to_owned();
        screen.rows.get_mut(&0).unwrap().text = "  >_ OpenAI Codex (v0.180.0)".to_owned();
        if !held.is_empty() {
            screen.rows.values_mut().last().unwrap().text = "  tab to queue message".to_owned();
        }
    };
    let kr = Kr::new(kr_codex::plugin(), program("codex"));
    let types = move |screen: &mut Screen, bytes: &[u8]| {
        types(screen, bytes, &mut held);
        new(screen, &held);
    };
    let mut kr = kr.on_type(types).start();
    kr.change(|screen| new(screen, ""));
    let wish = kr.say("fix it");
    kr.pass(Duration::from_secs(1));
    done(&kr, wish);
    assert_eq!(kr.all_typed(), "fix it\r");
    // Once something was said, it means a turn.
    kr.change(|screen| {
        screen.rows.insert(1, Row { text: "› fix it".to_owned(), ..Row::default() });
    });
    let wish = kr.say("and this");
    refused(&kr, wish, "working");
}

#[test]
fn several_lines_need_a_terminal_that_takes_them_as_one() {
    let mut kr = codex();
    kr.change(|screen| screen.paste = false);
    let wish = kr.say("fix it\nand test it");
    refused(&kr, wish, "one line");
    assert_eq!(kr.all_typed(), "");
}

#[test]
fn types_nothing_where_words_would_do_something_else() {
    let mut kr = codex();
    let wish = kr.say("!rm x");
    refused(&kr, wish, "as a command");
    let wish = kr.say("/sta");
    refused(&kr, wish, "in full");
    // The desk has begun a message.
    kr.change(|screen| at_rest(screen, "half a tho"));
    let wish = kr.say("fix it");
    refused(&kr, wish, "Something is typed");
    // It works.
    kr.change(|screen| {
        at_rest(screen, "");
        screen.rows.get_mut(&0).unwrap().text = "• Working (3s • esc to interrupt)".to_owned();
    });
    let wish = kr.say("fix it");
    refused(&kr, wish, "working");
    assert_eq!(kr.all_typed(), "");
}

#[test]
fn a_menu_has_a_card_and_takes_no_words() {
    let mut kr = codex();
    let menu = "  Would you like to run the following command?\n\n  $ rm x\n\n› 1. Yes, proceed (y)\n  \
                2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm";
    kr.draw(menu);
    kr.change(|screen| (screen.cursor, screen.cursor_shown) = ((0, 0), false));
    assert!(kr.card.is_some(), "{kr:?}");
    let wish = kr.say("1");
    refused(&kr, wish, "asks something");
    assert_eq!(kr.all_typed(), "");
}

#[test]
fn enter_on_a_phone_starts_no_update() {
    let mut kr = codex();
    // As Codex 0.180.0 draws it.
    let offer = "\n  Update available · 0.180.0 → 9.9.9\n  Release notes: \
        https://github.com/openai/codex/releases/latest\n\n› 1. Update now (runs `npm install -g \
        @openai/codex`)\n  2. Skip\n  3. Skip until next version\n\n  enter continue · esc skip";
    kr.draw(offer);
    kr.change(|screen| (screen.cursor, screen.cursor_shown) = ((28, 1), false));
    let card = kr.card.as_ref().expect("a card");
    assert_eq!(card.keys, ["esc", "1", "2", "3"], "the mark stands on the update");
}

#[test]
fn no_enter_once_a_question_is_there_instead() {
    let mut kr = codex();
    let wish = kr.say("fix it");
    kr.change(|screen| {
        let menu = ["› 1. Yes, proceed (y)", "  2. No (esc)"].map(str::to_owned);
        let menu = (0..).zip(menu).map(|(at, text)| (at, Row { text, ..Row::default() }));
        (screen.rows, screen.cursor_shown) = (menu.collect(), false);
    });
    kr.pass(Duration::from_secs(4));
    refused(&kr, wish, "Not sent");
    assert_eq!(kr.all_typed(), "fix it");

    // The next message takes the words out first, so that they don't go along with it.
    kr.change(|screen| at_rest(screen, "fix it"));
    let wish = kr.say("something else");
    kr.pass(Duration::from_secs(4));
    done(&kr, wish);
    assert_eq!(kr.all_typed(), "fix it\x15\x15something else\r");
}

#[test]
fn no_enter_after_a_stop_or_a_key_at_the_desk() {
    let mut kr = codex();
    let wish = kr.say("fix it");
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(4));
    refused(&kr, wish, "typed at the computer");
    assert_eq!(kr.all_typed(), "fix it");

    let mut kr = codex();
    let wish = kr.say("fix it");
    kr.stop();
    kr.pass(Duration::from_secs(4));
    assert!(matches!(kr.did(wish), Some(Did::No { why: Why::NotNow, .. })), "{:?}", kr.did(wish));
    assert!(!kr.all_typed().contains('\r'));
}

#[test]
fn says_why_it_is_not_followed() {
    let mut alone = program("codex");
    alone.process.args =
        ["codex", "--no-alt-screen", "--remote", "ws://x"].map(str::to_owned).into();
    let kr = Kr::new(kr_codex::plugin(), alone).start();
    let (id, note) = &kr.items[0];
    assert!(id.starts_with("codex-alone-") && matches!(note, What::Note { bad: false, .. }));
}

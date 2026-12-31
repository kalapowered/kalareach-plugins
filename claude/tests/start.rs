// SPDX-License-Identifier: Apache-2.0

//! The first start of a real Claude Code, where no hook says anything, and a narrow terminal.

mod support;

use kr_plugin::api::talk::{Answer, AskWhat, SessionState, What};
use kr_plugin::api::{Did, Row};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::json;
use support::Scene;

fn card(scene: &Scene) -> String {
    let card = scene.kr.card.as_ref();
    card.map_or("no card".to_owned(), |card| format!("{} {}", card.text, card.keys.join(" ")))
}

#[test]
fn setting_up_and_signing_in_from_a_phone() {
    let mut scene = Scene::open("first_start");
    scene.to("the theme");
    let keys = "up down left right enter esc";
    assert_eq!(card(&scene), format!("Choose a text style for Claude Code. {keys}"));
    scene.kr.press("enter");
    scene.to("how to sign in");
    assert_eq!(card(&scene), format!("Claude Code asks you to sign in. {keys} 1 2 3"));
    scene.kr.press("enter");
    scene.to("asks for the code");
    // The page's link stands in the conversation, and the code goes in like a message.
    assert_eq!(card(&scene), "no card");
    assert!(matches!(scene.kr.shows.state, Some(SessionState::NeedsYou { .. })));
    let What::Wrote { text, .. } = &scene.kr.items[0].1 else { panic!("{:?}", scene.kr.items) };
    assert!(text.contains("](https://claude.ai/oauth/authorize?"), "{text}");
    let code = "x".repeat(43);
    let wish = scene.kr.say(&code);
    scene.to("a wrong code");
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    // Nothing keeps it.
    assert!(!format!("{:?}{:?}", scene.kr.items, scene.kr.saved).contains(&code));
    let back = scene.kr.stop();
    scene.to("went back");
    assert!(matches!(scene.kr.did(back), Some(Did::Done)), "{:?}", scene.kr.did(back));
    assert!(card(&scene).starts_with("Read Claude Code's security notes"), "{}", card(&scene));
}

#[test]
fn a_narrow_terminal_shows_the_same() {
    let mut scene = Scene::open("narrow");
    scene.to("says: Say hello in five words.");
    scene.kr.say("Say hello in five words.");
    scene.to("asks");
    let command = "touch a-file-with-a-long-name-for-a-narrow-terminal.txt";
    scene.kr.say(&format!(
        "Run exactly this shell command, once and in the foreground, and nothing else: {command} . \
         If it is refused, stop and say so. Then answer with one word."
    ));
    let ask = scene.until_answer();
    let AskWhat::Permission { detail, .. } = &ask.what else { panic!("{ask:?}") };
    assert_eq!(detail, command);
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.to("done");
    assert_eq!(scene.in_short(), ["me", "claude", "me", "ran", "asked -> Allowed", "claude"]);
}

/// The question about the folder has been on the screen for so long. The desk answers it, and Claude
/// Code draws its prompt.
fn trusted(version: &'static str, after: Duration) -> Kr {
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(move |run, _| (version.into(), i32::from(run.args != ["--version"])))
        .start();
    kr.draw(
        "Trust this folder?\n\n/work\n\n❯ No, exit\n  Yes, I trust this folder\n\nenter to confirm",
    );
    kr.pass(after);
    let rule = "─".repeat(100);
    kr.draw(&format!(" Claude Code\n\n{rule}\n❯\n{rule}\n  ? for shortcuts"));
    kr
}

/// No hook says anything.
fn without_hooks(version: &'static str) -> Kr {
    trusted(version, Duration::from_secs(8))
}

/// In a terminal of few rows the question about a folder loses its top, and its warnings with it.
#[test]
fn nobody_says_yes_to_a_folder_without_its_warnings() {
    // As 2.1.352 asks it, and 2.1.358.
    let older = "────────────────────\n Accessing workspace:\n\n /work\n\n Quick safety check: Is this a \
                 project you created or one you trust?\n If not, take a moment to review it first.\n\n \
                 Claude Code'll be able to read files here.\n\n ⚠ This folder configures hooks\n ⚠ This \
                 folder adds plugins\n\n Security guide: https://x.y\n\n ❯ 1. Yes, I trust this \
                 folder\n   2. No, exit\n\n Enter to confirm · Esc to cancel\n";
    let newer = "────────────────────\n Trust this folder?\n\n /work\n\n ⚠ This folder configures hooks\n \
                 Files here can run code without asking.\n\n ❯ No, exit\n   Yes, I trust this folder\n\n \
                 enter to confirm · esc to cancel";
    let shows = |all: &str, rows: usize| {
        let mut claude = program("claude");
        claude.process.folder = Some("/work".to_owned());
        let mut kr = Kr::new(kr_claude::plugin(), claude).on_run(|_, _| (Vec::new(), 1)).start();
        kr.change(|screen| screen.paste = true);
        let all: Vec<&str> = all.lines().collect();
        kr.draw(&all[all.len() - rows..].join("\n"));
        kr.pass(Duration::from_secs(2));
        kr
    };
    for (all, whole, cut) in [(older, 18, &[17, 15, 10][..]), (newer, 11, &[10, 8])] {
        let kr = shows(all, whole);
        assert_eq!(kr.asks.len(), 1, "{whole}: {:?}", kr.card);
        let AskWhat::Question { questions } = &kr.asks[0].what else { panic!("{:?}", kr.asks) };
        assert!(questions[0].text.contains("configures hooks"), "{questions:?}");
        for rows in cut {
            let kr = shows(all, *rows);
            assert!(kr.asks.is_empty(), "{rows}: {:?}", kr.asks);
            let card = kr.card.as_ref().expect("a card of the screen");
            assert!(card.only_back && !card.rows.is_empty(), "{rows}: {card:?}");
        }
    }
}

/// In a terminal of few rows Claude Code leaves out the empty ones, and maybe the second answer.
#[test]
fn the_warnings_are_in_the_question_in_a_small_terminal_too() {
    let small = "────────────────────\n Trust this folder?\n /home/me/a_long…  [+129 chars]  …e name\n ⚠ This \
                 folder configures hooks\n Files here can run code without asking.  Learn more\n ❯ No, \
                 exit\n enter to confirm · esc to cancel\n Trusting: /home/me/a_long…";
    let mut claude = program("claude");
    claude.process.folder = Some("/home/me/a_long_folder".to_owned());
    let mut kr = Kr::new(kr_claude::plugin(), claude).on_run(|_, _| (Vec::new(), 1)).start();
    kr.change(|screen| screen.paste = true);
    kr.draw(small);
    kr.pass(Duration::from_secs(2));
    let AskWhat::Question { questions } = &kr.asks[0].what else { panic!("{:?}", kr.asks) };
    assert_eq!(
        questions[0].text,
        "Do you trust the files in /home/me/a_long_folder? This folder configures hooks Files here can \
         run code without asking."
    );
}

fn notes(kr: &Kr) -> Vec<&str> {
    let texts = kr.items.iter().filter_map(|(_, what)| match what {
        What::Note { text, .. } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

#[test]
fn one_that_is_too_old_is_said_to_be_soon() {
    let mut kr = without_hooks("2.1.200 (Claude Code)\n");
    kr.pass(Duration::from_secs(8));
    let told = notes(&kr);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("KalaReach needs Claude Code 2.1.280 or newer. This is 2.1.200, so")
    );
    assert!(told[0].ends_with("\nclaude update"), "{told:?}");
    let said = told[0].to_owned();
    kr.pass(Duration::from_secs(120));
    assert_eq!(notes(&kr), [said]);
}

#[test]
fn one_without_hooks_is_said_to_be_so_within_half_a_minute() {
    let mut kr = without_hooks("2.1.358 (Claude Code)\n");
    kr.pass(Duration::from_secs(15));
    assert!(notes(&kr).is_empty(), "{:?}", notes(&kr));
    // Also where nothing stirs at all.
    kr.pass(Duration::from_secs(10));
    let told = notes(&kr);
    assert!(
        matches!(told[..], [one] if one.starts_with("This Claude Code shows only")),
        "{told:?}"
    );
}

/// Claude Code takes a moment to its first hook once the person has answered, however long that took.
#[test]
fn a_late_answer_is_no_sign_that_hooks_are_missing() {
    for seconds in (10..90).step_by(5) {
        let mut kr = trusted("2.1.358 (Claude Code)\n", Duration::from_secs(seconds));
        kr.pass(Duration::from_millis(1500));
        assert!(notes(&kr).is_empty(), "{seconds}: {:?}", notes(&kr));
    }
}

/// Its screen stays as it was until it has ended, and that may take a while.
#[test]
fn leaving_slowly_counts_as_sent() {
    let rule = "─".repeat(100);
    let shows = |words: &str| format!("{rule}\n❯ {words}\n{rule}\n");
    for words in ["/exit", "/quit", "exit", "quit", ":q", ":q!", ":wq", ":wq!"] {
        let typed = shows(words);
        let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
            .on_run(|_, _| (Vec::new(), 1))
            .on_type(move |screen, bytes| {
                if bytes != b"\r" {
                    let rows = (0..).zip(typed.lines());
                    let row = |text: &str| Row { text: text.to_owned(), ..Row::default() };
                    screen.rows = rows.map(|(at, text)| (at, row(text))).collect();
                }
            })
            .start();
        kr.draw(&format!("{}  ⏸ manual mode on", shows("")));
        kr.hook_tells("SessionStart", &json!({ "cwd": "/work", "source": "startup" }));
        kr.pass(Duration::from_secs(2));
        let wish = kr.say(words);
        kr.pass(Duration::from_secs(12));
        assert!(kr.did(wish).is_none(), "{words}: {:?}", kr.did(wish));
        assert_eq!(kr.all_typed().matches('\r').count(), 1, "{words}: {:?}", kr.all_typed());
        kr.end();
        assert!(matches!(kr.did(wish), Some(Did::Done)), "{words}: {:?}", kr.did(wish));
    }
}

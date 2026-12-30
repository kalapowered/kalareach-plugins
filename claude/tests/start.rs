// SPDX-License-Identifier: Apache-2.0

//! The first start of a real Claude Code, where no hook says anything, and a narrow terminal.

mod support;

use kr_plugin::api::Did;
use kr_plugin::api::talk::{Answer, AskWhat, SessionState, What};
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

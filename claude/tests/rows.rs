// SPDX-License-Identifier: Apache-2.0

//! The buttons in each state, held against rows.txt, so that a change of any of them shows there. The
//! demo of KalaReach's apps is made of that file. Run with `KR_BLESS=1` to write it again.

mod support;

use kr_plugin::buttons::START;
use kr_plugin::time::Duration;
use serde_json::json;
use std::fmt::Write as _;
use support::Scene;

fn row(text: &mut String, state: &str, scene: &Scene) {
    let mut buttons = scene.kr.shows.commands.clone().unwrap();
    buttons.sort_by_key(|button| button.order);
    writeln!(text, "== {state}").unwrap();
    for button in buttons {
        writeln!(text, "{}", serde_json::to_string(&button).unwrap()).unwrap();
    }
}

/// The model that has every button.
fn takes_opus(scene: &mut Scene) {
    let event = json!({ "from_model": "claude-haiku-5-5", "to_model": "claude-opus-5-6",
                        "source": "command" });
    scene.kr.hook_tells("PostModelSwitch", &event);
    scene.kr.pass(Duration::from_secs(1));
}

#[test]
fn offers_in_each_state_what_the_file_says() {
    let mut text = String::new();

    // A new conversation, with an earlier one to go back to, and then the same with words in it.
    let mut scene = Scene::open("conversations");
    scene.to("says: Say apple.");
    scene.kr.say("Say apple.");
    scene.to("/clear");
    scene.kr.run("new", Some(START));
    scene.to("says: Say pear.");
    takes_opus(&mut scene);
    row(&mut text, "new", &scene);
    scene.kr.say("Say pear.");
    scene.to("/resume");
    takes_opus(&mut scene);
    row(&mut text, "rests", &scene);

    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.kr.say("Write 400 words about tides. No tools.");
    scene.to("Stop");
    row(&mut text, "works", &scene);

    let mut scene = Scene::open("permission_by_phone");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: \
         touch one.txt && echo made . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("the dialog stands");
    scene.asked();
    row(&mut text, "asks", &scene);

    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rows.txt");
    if std::env::var_os("KR_BLESS").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(file).unwrap_or_default());
}

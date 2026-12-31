// SPDX-License-Identifier: Apache-2.0

//! The buttons: what they press in a real Claude Code, and what they say about it.

mod support;

use kr_plugin::api::talk::{Does, PaletteCommand, SessionState, What};
use kr_plugin::api::{Did, Row, Run, Screen, Wish};
use kr_plugin::buttons::START;
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use support::Scene;

fn run(scene: &mut Scene, button: &str, value: Option<&str>) -> u64 {
    let value = value.map(str::to_owned);
    scene.kr.wish(Wish::Run { button: button.to_owned(), value })
}

fn button(scene: &Scene, id: &str) -> Option<PaletteCommand> {
    scene.kr.shows.commands.iter().flatten().find(|button| button.id == id).cloned()
}

/// What a button that offers a choice shows as chosen.
fn chosen(scene: &Scene, id: &str) -> Option<String> {
    match button(scene, id)?.does {
        Does::Pick { now, .. } => now,
        _ => None,
    }
}

#[track_caller]
fn worked(scene: &Scene, wish: u64) {
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
}

fn notes(scene: &Scene) -> Vec<String> {
    let notes = scene.kr.items.iter().filter_map(|(_, what)| match what {
        What::Note { text, .. } => Some(text.clone()),
        _ => None,
    });
    notes.collect()
}

#[test]
fn the_model_for_this_session_at_the_start_and_after_a_message() {
    let mut scene = Scene::open("model");
    scene.to("the picker at the start");
    assert_eq!(chosen(&scene, "model").as_deref(), Some("opus"));
    let wish = run(&mut scene, "model", Some("haiku"));
    scene.to("picked");
    worked(&scene, wish);
    assert_eq!(chosen(&scene, "model").as_deref(), Some("haiku"));
    assert_eq!(button(&scene, "model").unwrap().name, "Model: Haiku");
    scene.kr.say("Say hello.");
    scene.to("the picker after a message");
    // Claude Code asks whether it really should, because it has to read the conversation again.
    let wish = run(&mut scene, "model", Some("sonnet"));
    scene.to("switched");
    worked(&scene, wish);
    assert_eq!(chosen(&scene, "model").as_deref(), Some("sonnet"));
    assert_eq!(notes(&scene), ["Model: Haiku", "Model: Sonnet"]);
    assert_eq!(scene.said(), ["Say hello."]);

    // Somebody types /model at the desk. A message names it only later.
    let mut desk = |model: &str| {
        let event = json!({ "from_model": "claude-sonnet-5-6", "to_model": model,
                            "source": "command", "cwd": "/home/me/rec/model" });
        scene.kr.hook_tells("PostModelSwitch", &event);
        scene.kr.pass(Duration::from_secs(1));
        button(&scene, "model").unwrap().name.clone()
    };
    assert_eq!(desk("claude-opus-5-6"), "Model: Opus");
    // One that isn't in the list.
    assert_eq!(desk("claude-opus-5"), "Model");
    scene.finish();
}

/// What a turn tells has the model that it began with, or one that came after that.
#[test]
fn a_model_that_changes_twice_in_a_turn_stays_the_last_one() {
    for named in ["claude-sonnet-5-6", "claude-opus-5-6"] {
        let mut scene = Scene::open("model");
        scene.to("the picker at the start");
        let mut hook = |name: &str, mut event: Value| {
            event["hook_event_name"] = name.into();
            scene.kr.hook_tells(name, &event);
            scene.kr.pass(Duration::from_secs(1));
            button(&scene, "model").map(|button| button.name.clone())
        };
        let change = |from: &str, to: &str| json!({ "from_model": from, "to_model": to, "source": "command" });
        let ends = |model: &str| json!({ "model": model, "last_assistant_message": "hello" });
        hook("UserPromptSubmit", json!({ "model": "claude-sonnet-5-6", "prompt": "hello" }));
        hook("PostModelSwitch", change("claude-sonnet-5-6", "claude-opus-5-6"));
        hook("PostModelSwitch", change("claude-opus-5-6", "claude-haiku-5-5"));
        assert_eq!(hook("Stop", ends(named)).as_deref(), Some("Model: Haiku"), "{named}");
        // The next turn may name any of them.
        hook("UserPromptSubmit", json!({ "model": "claude-sonnet-5-6", "prompt": "hello" }));
        let next = hook("Stop", ends("claude-sonnet-5-6"));
        assert_eq!(next.as_deref(), Some("Model: Sonnet"), "{named}");
    }
}

/// Before the first message nothing may have said which model it is.
#[test]
fn a_button_says_only_what_is_known() {
    let lists =
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scenes/lists.json")).unwrap();
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(move |_, _| (lists.clone(), 0))
        .start();
    let name = |kr: &Kr, id: &str| {
        let button = kr.shows.commands.iter().flatten().find(|button| button.id == id);
        button.map(|button| button.name.clone())
    };
    kr.hook_tells("SessionStart", &json!({ "cwd": "/work", "source": "startup" }));
    kr.pass(Duration::from_secs(1));
    assert_eq!(name(&kr, "model").as_deref(), Some("Model"));
    assert_eq!(name(&kr, "mode").as_deref(), Some("Mode"));
}

/// The lists are asked for in the folder that Claude Code was started in. One that it has fetched
/// itself can name a program in its settings, and that would run.
#[test]
fn the_lists_are_never_asked_for_in_a_folder_that_claude_just_works_in() {
    let start = |hooks: &[(&str, &str, &str)]| -> Vec<String> {
        let folders = Rc::new(RefCell::new(Vec::new()));
        let asked = Rc::clone(&folders);
        let on_run = move |run: &Run, _: &[u8]| {
            asked.borrow_mut().push(run.folder.clone());
            (b"{}".to_vec(), 0)
        };
        let mut kr = Kr::new(kr_claude::plugin(), program("claude")).on_run(on_run).start();
        for (name, source, folder) in hooks {
            let event = json!({ "cwd": folder, "source": source, "tool_name": "Bash",
                                "tool_input": { "command": "ls" }, "tool_use_id": "t" });
            kr.hook_tells(name, &event);
        }
        kr.pass(Duration::from_secs(1));
        folders.take()
    };
    let cloned = "/work/cloned";
    // The folder of the process is "/work" here.
    assert_eq!(start(&[("PostToolUse", "", cloned)]), ["/work"]);
    assert_eq!(start(&[("SessionStart", "clear", cloned)]), ["/work"]);
    let begins = ("SessionStart", "startup", "/work/tree");
    assert_eq!(start(&[begins, ("PostToolUse", "", cloned)]), ["/work/tree"]);
}

#[test]
fn the_effort_for_this_session() {
    let mut scene = Scene::open("effort");
    scene.to("the effort picker");
    assert_eq!(chosen(&scene, "effort").as_deref(), Some("low"));
    let wish = run(&mut scene, "effort", Some("medium"));
    scene.to("picked");
    worked(&scene, wish);
    assert_eq!(chosen(&scene, "effort").as_deref(), Some("medium"));
    assert_eq!(button(&scene, "effort").unwrap().name, "Effort: Medium");
    assert_eq!(notes(&scene), ["Effort: Medium"]);
    assert_eq!(scene.said(), [""; 0]);
}

/// The name of the button says whether it is on.
fn ultracode(scene: &Scene) -> String {
    button(scene, "ultracode").map_or("not there".to_owned(), |button| button.name)
}

#[test]
fn ultracode_is_a_button_of_its_own_beside_the_effort() {
    let mut scene = Scene::open("ultracode");
    scene.to("on");
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    assert_eq!(chosen(&scene, "effort").as_deref(), Some("low"));
    let wish = run(&mut scene, "ultracode", None);
    scene.to("off");
    worked(&scene, wish);
    assert_eq!(ultracode(&scene), "Turn off Ultracode");
    assert_eq!(chosen(&scene, "effort").as_deref(), Some("low"));
    let wish = run(&mut scene, "ultracode", None);
    scene.to("off again");
    worked(&scene, wish);
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    // Two phones: the second one says what it wants, and it is so already.
    let wish = run(&mut scene, "ultracode", Some("off"));
    scene.to("on while a turn runs");
    worked(&scene, wish);

    scene.kr.say("Write 150 words about bees. No tools.");
    scene.until_keys("/effort ultracode");
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    let wish = run(&mut scene, "ultracode", None);
    scene.to("the turn is over");
    worked(&scene, wish);
    assert_eq!(ultracode(&scene), "Turn off Ultracode");

    let wish = run(&mut scene, "effort", Some("medium"));
    scene.to("changed");
    worked(&scene, wish);
    // Neither changes what the other one shows.
    assert_eq!(chosen(&scene, "effort").as_deref(), Some("medium"));
    assert_eq!(ultracode(&scene), "Turn off Ultracode");
    let on = "Ultracode on (this session only): dynamic workflows on every task. Effort stays low.";
    let off = "Ultracode off. Effort stays low.";
    assert_eq!(notes(&scene), [on, off, off, on, "Effort: Medium"]);
    scene.finish();
}

#[test]
fn a_conversation_that_is_called_ultracode_is_not_mistaken_for_it() {
    let mut scene = Scene::open("ultracode_named");
    scene.to("named, off");
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    let wish = run(&mut scene, "ultracode", None);
    scene.to("named, on, later");
    worked(&scene, wish);
    assert_eq!(ultracode(&scene), "Turn off Ultracode");
    run(&mut scene, "ultracode", None);
    scene.to("named, off again");
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    scene.finish();
}

#[test]
fn where_ultracode_cannot_be_the_phone_hears_why() {
    let mut scene = Scene::open("ultracode_none");
    scene.to("asked for");
    let wish = run(&mut scene, "ultracode", None);
    scene.to("refused");
    let did = scene.kr.did(wish);
    let why = "Ultracode needs dynamic workflows turned on (see /config).";
    assert!(matches!(did, Some(Did::No { text, .. }) if text == why), "{did:?}");
    assert_eq!(ultracode(&scene), "Turn on Ultracode");
    scene.finish();
}

#[test]
fn the_modes_go_round_until_the_wanted_one_is_on() {
    let mut scene = Scene::open("modes");
    scene.to("ready");
    assert_eq!(chosen(&scene, "mode").as_deref(), Some("default"));
    // One key brings the next one, and the screen says each time which it is.
    for want in ["acceptEdits", "plan", "auto", "default"] {
        scene.until_keys("\u{1b}[Z");
        let wish = run(&mut scene, "mode", Some(want));
        // The key, and the picture after it.
        scene.step();
        scene.step();
        scene.kr.until("an answer", |kr| kr.did(wish).is_some());
        worked(&scene, wish);
        assert_eq!(chosen(&scene, "mode").as_deref(), Some(want));
    }
    // The one after the next is two keys away.
    scene.until_keys("\u{1b}[Z");
    let wish = run(&mut scene, "mode", Some("plan"));
    scene.to("in a turn");
    worked(&scene, wish);
    scene.kr.say("Write 150 words about tides. No tools.");
    scene.until_keys("\u{1b}[Z");
    let wish = run(&mut scene, "mode", Some("auto"));
    scene.to("done");
    worked(&scene, wish);
    // The mode had brought another model. Haiku came back while the turn ran, but the hook at its end
    // still says Sonnet.
    assert_eq!(button(&scene, "model").unwrap().name, "Model: Haiku");
    scene.finish();
}

/// As 2.1.358 asks about an edit, in place of the prompt. Shift+Tab says yes there.
fn draw_question(screen: &mut Screen) {
    let rule = "─".repeat(100);
    let rows = [
        rule.as_str(),
        " Edit file",
        " tides.py",
        "",
        " Do you want to make this edit to tides.py?",
        " ❯ 1. Yes",
        "   2. Yes, and switch to accept edits (auto-approve file edits) for this session (shift+tab)",
        "   3. No",
        "",
        " tab to amend · esc to cancel",
    ];
    let row = |text: &str| Row { text: text.to_owned(), ..Row::default() };
    screen.rows = (0..).zip(rows.map(row)).collect();
    screen.cursor = (5, 1);
}

/// The question of a subagent, above what somebody has half typed. Esc says no there.
fn draw_question_above_a_draft(screen: &mut Screen) {
    let rule = "─".repeat(100);
    let rows = [
        rule.as_str(),
        " Bash command · from the general-purpose agent",
        " touch tides.txt",
        "",
        " Do you want to proceed?",
        "   1. Yes",
        "   2. No",
        "",
        " Send or clear your message to answer · ctrl+s to stash · esc to decline",
        "",
        rule.as_str(),
        "❯ x",
        rule.as_str(),
        "  ⏸ manual mode on",
    ];
    let row = |text: &str| Row { text: text.to_owned(), ..Row::default() };
    screen.rows = (0..).zip(rows.map(row)).collect();
    screen.cursor = (11, 3);
}

/// It comes up in the moment in which the key of a button would go in.
#[test]
fn no_key_of_a_button_answers_a_question() {
    // What has been typed for the button by then.
    let (down, right) = ("\u{1b}[B", "\u{1b}[C");
    for (name, value, typed) in [
        ("mode", "acceptEdits", &[][..]),
        ("model", "haiku", &["/model", "\r"]),
        ("model", "haiku", &["/model", "\r", down, down, down]),
        ("effort", "medium", &["/effort", "\r"]),
        ("effort", "medium", &["/effort", "\r", right]),
    ] {
        for draws in [draw_question, draw_question_above_a_draft] {
            let mut scene = Scene::open(if name == "mode" { "modes" } else { name });
            scene.until_keys(typed.first().unwrap_or(&"\u{1b}[Z"));
            let wish =
                if typed.is_empty() { None } else { Some(run(&mut scene, name, Some(value))) };
            typed.iter().for_each(|keys| scene.after_keys(keys));
            let before = scene.kr.typed.len();
            scene.kr.before_typed(draws);
            let wish = wish.unwrap_or_else(|| run(&mut scene, name, Some(value)));
            scene.up_to_keys();
            scene.kr.pass(Duration::from_secs(10));
            let more = &scene.kr.typed[before..];
            assert!(more.is_empty(), "{name} after {typed:?}: {more:?}");
            assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
        }
    }
}

/// Somebody at the desk goes to another model just before it is taken.
#[test]
fn a_picker_that_came_to_nothing_is_closed() {
    let mut scene = Scene::open("model");
    scene.until_keys("/model");
    let wish = run(&mut scene, "model", Some("haiku"));
    for keys in ["/model", "\r", "\u{1b}[B", "\u{1b}[B", "\u{1b}[B"] {
        scene.after_keys(keys);
    }
    let before = scene.kr.typed.len();
    scene.kr.before_typed(|screen| {
        let on =
            *screen.rows.iter().find(|(_, row)| row.text.contains("❯ 5.")).expect("a cursor").0;
        let row = |text: String| Row { text, ..Row::default() };
        let (this, above) = (screen.rows[&on].text.clone(), screen.rows[&(on - 1)].text.clone());
        screen.rows.insert(on, row(this.replace('❯', " ")));
        screen.rows.insert(on - 1, row(above.replacen(' ', "❯", 1)));
    });
    scene.up_to_keys();
    scene.kr.pass(Duration::from_secs(10));
    let more: Vec<&[u8]> = scene.kr.typed[before..].iter().map(|one| &one.bytes[..]).collect();
    assert_eq!(more, [b"\x1b"]);
    assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
}

/// What the button for a new conversation says before it begins one. None: it begins one at once.
fn says_first(scene: &Scene) -> Option<String> {
    match button(scene, "new").expect("the button").does {
        Does::Pick { choices, now: None } => {
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].name, "Start a new conversation");
            Some(choices[0].detail.clone())
        }
        Does::Run => None,
        other => panic!("{other:?}"),
    }
}

#[test]
fn conversations_begin_come_back_and_are_summarised() {
    let back = Some("Resume brings this one back.".to_owned());
    let mut scene = Scene::open("conversations");
    scene.to("says: Say apple.");
    // Nothing is lost with an empty one.
    assert_eq!(says_first(&scene), None);
    scene.kr.say("Say apple.");
    scene.to("/clear");
    assert_eq!(says_first(&scene), back);
    // A phone that still shows the button of the empty one.
    let wish = run(&mut scene, "new", None);
    scene.kr.until("an answer", |kr| kr.did(wish).is_some());
    let Some(Did::No { text, .. }) = scene.kr.did(wish) else { panic!("it began") };
    assert_eq!(text, "Tap New conversation again.");
    let wish = run(&mut scene, "new", Some(START));
    scene.to("says: Say pear.");
    worked(&scene, wish);
    assert_eq!(says_first(&scene), None);
    scene.kr.say("Say pear.");
    scene.to("/resume");
    assert_eq!(scene.in_short(), ["me", "claude", "note: New conversation.", "me", "claude"]);
    let Some(Does::Pick { choices, .. }) = button(&scene, "resume").map(|button| button.does)
    else {
        panic!("{:?}", scene.kr.shows.commands)
    };
    assert_eq!(choices[0].name, "Say apple.");
    // A new phone has room for four, and shows them in this order.
    let mut commands = scene.kr.shows.commands.clone().unwrap();
    commands.sort_by_key(|command| command.order);
    let ids: Vec<&str> = commands.iter().map(|command| command.id.as_str()).collect();
    let first = ["model", "mode", "effort", "ultracode", "new", "compact", "review", "context"];
    assert_eq!(ids[..11], [&first[..], &["usage", "resume", "init"]].concat());
    let wish = run(&mut scene, "resume", Some(&choices[0].id));
    scene.to("says: Which fruit did you say first? One word.");
    worked(&scene, wish);
    assert_eq!(says_first(&scene), back);
    scene.kr.say("Which fruit did you say first? One word.");
    scene.to("/context");
    let mut short = vec!["me", "claude", "note: New conversation.", "me", "claude"];
    // What was said in it before stands above already.
    short.extend(["note: Another conversation, from here on.", "me", "claude"]);
    assert_eq!(scene.in_short(), short);
    let wish = run(&mut scene, "context", None);
    scene.to("/usage");
    worked(&scene, wish);
    let Some((_, What::Ran(ran))) = scene.kr.items.last() else { panic!("{:?}", scene.kr.items) };
    assert_eq!(ran.title, "/context");
    assert_eq!(ran.detail, "19.8k/400k tokens (5%)");
    assert!(!ran.output.contains(['⛁', '⛶']), "{}", ran.output);
    let wish = run(&mut scene, "usage", None);
    scene.until_keys("\u{1b}");
    worked(&scene, wish);
    let page = scene.kr.card.clone().expect("a page");
    assert_eq!(page.page.as_deref(), Some("Usage"));
    // It is as wide as a terminal there, and a phone gets its lines whole and from the top.
    assert_eq!(page.says[..2], ["Session", "Estimated cost: $0.0014"]);
    let last = "1 request · 100% of input tokens from cache · no misses · warm (5m TTL, last activity 5s ago)";
    assert_eq!(page.says.last().unwrap(), &format!("Prompt cache (main): {last}"));
    assert!(page.keys.ends_with(&["esc".to_owned()]), "{:?}", page.keys);
    // Nobody is asked anything, but what is typed now would go into the page.
    let wish = scene.kr.say("hello");
    assert!(matches!(scene.kr.did(wish), Some(Did::No { text, .. }) if text.contains("Close it")));
    scene.kr.press("esc");
    scene.to("/compact");
    let Some(Does::Pick { choices, .. }) = button(&scene, "compact").map(|button| button.does)
    else {
        panic!("it asks nothing")
    };
    let says = "Claude goes on with a summary only. You can still read everything here.";
    assert_eq!((choices.len(), choices[0].detail.as_str()), (1, says));
    let wish = run(&mut scene, "compact", None);
    scene.kr.until("an answer", |kr| kr.did(wish).is_some());
    let Some(Did::No { text, .. }) = scene.kr.did(wish) else { panic!("it began") };
    assert_eq!(text, "Tap Summarise again.");
    let wish = run(&mut scene, "compact", Some(START));
    scene.to("done");
    worked(&scene, wish);
    short.extend(["ran", "note: Older messages were summarised to make room."]);
    assert_eq!(scene.in_short(), short);
    assert!(matches!(scene.kr.shows.state, Some(SessionState::Idle)));
    scene.finish();
}

#[test]
fn a_picker_that_does_not_come_is_closed_and_the_phone_hears_of_it_in_time() {
    let mut scene = Scene::open("effort");
    scene.to("the effort picker");
    let wish = run(&mut scene, "effort", Some("medium"));
    // Claude Code draws nothing any more.
    scene.kr.pass(kr_plugin::time::Duration::from_millis(4900));
    let did = scene.kr.did(wish).expect("the phone waits for five seconds");
    assert!(
        matches!(did, Did::No { text, .. } if text.starts_with("The effort didn't")),
        "{did:?}"
    );
}

#[test]
fn a_phone_that_is_there_from_the_start_has_the_model_first() {
    let mut scene = Scene::open("answers");
    scene.to("ready");
    assert_eq!(scene.kr.placed[..3], ["model", "mode", "effort"]);
}

#[test]
fn a_program_that_draws_the_same_again_and_again_wakes_nobody() {
    let mut scene = Scene::open("answers");
    scene.to("ready");
    scene.kr.pass(Duration::from_secs(60));
    let before = scene.kr.woken;
    for _ in 0..300 {
        scene.kr.draws_again();
        scene.kr.pass(Duration::from_millis(200));
    }
    let woken = scene.kr.woken - before;
    assert!(woken <= 3, "woke {woken} times in a minute");
    assert_eq!(scene.kr.watched_files(), 0);
    // It is there again with the first picture that differs.
    scene.in_the_prompt("x");
    assert_eq!(scene.kr.watched_files(), 1);
}

/// Claude Code lets the work in the background go on in the new conversation.
#[test]
fn a_new_conversation_says_what_becomes_of_the_subagents_and_does_so_after_an_update() {
    let mut scene = Scene::open("agents_at_work");
    scene.to("two agents begin");
    let words = scene.next_prompt();
    scene.kr.say(&words);
    let ends = [
        ("they work and the turn is over", "2 subagents go on, and report to the new one. "),
        ("the first is done", "1 subagent goes on, and reports to the new one. "),
        ("both are done", ""),
    ];
    for (mark, runs) in ends {
        scene.to(mark);
        let says = Some(format!("{runs}Resume brings this one back."));
        assert_eq!(says_first(&scene), says);
        scene.kr.restart();
        scene.kr.pass(Duration::from_secs(3));
        assert_eq!(says_first(&scene), says);
    }
}

#[test]
fn settings_that_somebody_opened_keep_their_keys_on_a_narrow_terminal() {
    let mut scene = Scene::open("answers");
    scene.to("ready");
    // As Claude Code 2.1.358 draws /config on 40 columns: empty for a moment, and with no word about
    // the keys, one of which changes a setting.
    let empty =
        format!("{}\n  Settings  Status   Config   Usage\n            Stats", "▔".repeat(40));
    scene.kr.change(|screen| (screen.cols, screen.cursor_shown) = (40, false));
    scene.kr.draw(&empty);
    scene.kr.pass(Duration::from_millis(100));
    let settings = "  ⌕ Search settings…\n\n  ❯ Auto-compact\n      on\n    ↓ 33 more";
    scene.kr.draw(&format!("{empty}\n\n{settings}"));
    scene.kr.pass(Duration::from_secs(2));
    let card = scene.kr.card.as_ref().expect("the settings");
    assert!(card.page.is_none() && card.keys.contains(&"down".to_owned()), "{card:?}");
}

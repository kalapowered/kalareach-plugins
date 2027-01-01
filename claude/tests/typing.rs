// SPDX-License-Identifier: Apache-2.0

//! What is typed into a real Claude Code: messages, also while it works and beside a line of
//! somebody's, and the keys of a Stop.

mod support;

use kr_plugin::api::talk::{Answer, SessionState, What};
use kr_plugin::api::{Did, Not, Phones, Row, Screen, Stands, Typed, Wish};
use kr_plugin::file_ref;
use kr_plugin::time::Duration;
use serde_json::{Value, json};
use support::Scene;

fn waits(scene: &Scene) -> Vec<(String, Stands)> {
    scene.kr.waits.iter().map(|one| (one.message.said.text.clone(), one.stands)).collect()
}

fn kept(scene: &Scene) -> Value {
    serde_json::from_slice(&scene.kr.saved.as_ref().unwrap().1).unwrap()
}

fn slow(seconds: u32) -> String {
    format!("Run exactly this shell command in the foreground: sleep {seconds} . Then say done.")
}

#[test]
fn messages_wait_while_a_turn_runs_and_are_taken_after_it() {
    let mut scene = Scene::open("queue");
    scene.to("a turn that takes time");
    scene.kr.say(&slow(6));
    scene.to("two messages wait");
    let first = scene.kr.say("And then say apple.");
    let second = scene.kr.say("And then say pear.");
    scene.to("they stand below");
    for wish in [first, second] {
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
    let both =
        ["And then say apple.", "And then say pear."].map(|one| (one.to_owned(), Stands::Sent));
    assert_eq!(waits(&scene), both);
    scene.to("done");
    assert_eq!(waits(&scene), []);
    let said: Vec<_> = scene.said();
    assert_eq!(said[1..], ["And then say apple.", "And then say pear."]);
    scene.finish();
}

#[test]
fn stop_while_it_writes_is_one_key() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.kr.say("Write 400 words about tides. No tools.");
    scene.to("Stop");
    let stop = scene.kr.stop();
    scene.to("at rest");
    assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
    assert_eq!(scene.kr.has, [stop]);
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    scene.kr.say("Say hello.");
    scene.to("answered");
    assert_eq!(scene.in_short(), ["me", "claude", "note: Stopped.", "me", "claude"]);
    scene.finish();
}

/// Two messages wait while Claude writes, and somebody presses Stop.
fn stop_with(scene: &str, two: [&str; 2]) -> Scene {
    let mut scene = Scene::open(scene);
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.to("a turn that takes time");
    scene.kr.say("Write 1500 words about tides. No tools.");
    scene.until_keys(first_line(two[0]));
    let _ = two.map(|words| scene.kr.say(words));
    scene.to("Stop: the waiting ones come back");
    assert_eq!(waits(&scene).len(), 2);
    let stop = scene.kr.stop();
    scene.to("at rest");
    assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
    assert_eq!(waits(&scene), two.map(|one| (one.to_owned(), Stands::Held)));
    scene
}

/// Up brings the waiting ones back into the box, and somebody pastes a text there in that moment.
#[test]
fn a_stop_leaves_what_somebody_pastes_behind_the_waiting_ones() {
    let mut scene = Scene::open("stop_with_queue");
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.to("a turn that takes time");
    scene.kr.say("Write 1500 words about tides. No tools.");
    scene.until_keys("And then say apple.");
    let two = ["And then say apple.", "And then say pear."];
    let _ = two.map(|words| scene.kr.say(words));
    scene.to("Stop: the waiting ones come back");
    scene.typed_now(Duration::ZERO);
    scene.kr.stop();
    assert_eq!(scene.typed_now(Duration::from_millis(50)), "\u{1b}[A");
    scene.kr.typed_at_the_desk();
    scene.in_the_prompt("And then say apple. And then say pear.[Pasted text #1 +20 lines]");
    let popped = two.map(|words| {
        json!({ "type": "queue-operation", "operation": "popAll", "content": words,
                "timestamp": "2026-01-01T00:00:08.221Z" })
    });
    let transcript = scene.transcript.clone();
    popped.iter().for_each(|one| scene.kr.append(&transcript, format!("{one}\n")));
    let typed = scene.typed_now(Duration::from_secs(20));
    assert!(typed.starts_with('\u{1b}') && !typed.contains('\u{15}'), "{typed:?}");
}

fn first_line(words: &str) -> &str {
    words.lines().next().unwrap_or_default()
}

#[test]
fn stop_holds_what_waits() {
    let lines = |name: &str, all: usize| {
        let lines: Vec<_> = (1..=all).map(|n| format!("{name}, line {n} of {all}.")).collect();
        lines.join("\n")
    };
    let short = ["And then say apple.", "And then say pear."].map(str::to_owned);
    for (scene, two) in [
        ("stop_with_queue", short),
        // The prompt has more rows than the screen, and than Claude Code gives it there.
        ("stop_with_tall_queue", ["Apple", "Pear"].map(|name| lines(name, 20))),
        ("stop_with_tall_queue_full", ["Apple", "Pear"].map(|name| lines(name, 9))),
    ] {
        let mut scene = stop_with(scene, [&two[0], &two[1]]);
        let both = waits(&scene);
        scene.kr.say("Say hello.");
        scene.to("answered");
        assert_eq!(waits(&scene), both);
        scene.finish();
    }
}

/// Claude has just begun with what waited, and Stop puts it back into the box.
fn given_back() -> Scene {
    let mut scene = Scene::open("stop_just_begun");
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.to("a turn that takes time");
    scene.kr.say("Write 300 words about tides. No tools.");
    scene.to("two messages wait");
    let two = ["Write 900 words about apples.\nNo tools.", "And 900 words about pears."];
    let _ = two.map(|words| scene.kr.say(words));
    scene.to("Stop");
    let stop = scene.kr.stop();
    scene.to("at rest");
    assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
    assert_eq!(scene.said()[1..], two);
    scene
}

/// The words stay in the conversation, and the next message takes their place in the box.
#[test]
fn a_message_goes_in_after_a_stop_that_gave_the_last_ones_back() {
    let mut scene = given_back();
    scene.kr.say("Say hello.");
    scene.to("answered");
    assert_eq!(scene.said().len(), 4);
    scene.finish();
}

/// Claude Code shows only a sign for a paste or a picture, and nobody can tell from that whose it is.
#[test]
fn a_paste_or_a_picture_in_the_box_is_never_taken_for_what_a_stop_gave_back() {
    let paste = "[Pasted text #1 +30 lines]";
    for held in [paste, "[Image #1]", &format!("And 900 words about pears. {paste}")] {
        let mut scene = given_back();
        scene.in_the_prompt(held);
        scene.kr.say("Say hello.");
        // Ctrl+S puts it aside, and it comes back.
        assert_eq!(scene.typed_now(Duration::from_millis(100)), "\u{13}", "{held}");
    }
}

#[test]
fn a_subagent_s_report_after_such_a_stop_is_no_answer_to_what_stands_in_the_box() {
    let mut scene = given_back();
    let record = |kind: &str, id: &str, message: Value| {
        json!({ "type": kind, "uuid": id, "timestamp": "2026-01-01T00:01:00.500Z",
                "message": message })
    };
    let report = "<task-notification>\n<task-id>t1</task-id>\n<status>completed</status>\n\
                  <summary>Agent \"Look at the till\" finished</summary>\n\
                  <result>The till is right.</result>\n</task-notification>";
    let news = record("user", "n1", json!({ "role": "user", "content": report }));
    let says = json!({ "id": "m1", "role": "assistant", "stop_reason": "end_turn",
                       "content": [{ "type": "text", "text": "The till is right." }] });
    let says = record("assistant", "n2", says);
    let transcript = scene.kr.files.get_mut(&scene.transcript).unwrap();
    transcript.extend(format!("{news}\n{says}\n").as_bytes());
    scene.kr.pass(Duration::from_secs(3));
    let wrote =
        |what: &What| matches!(what, What::Wrote { text, .. } if text == "The till is right.");
    assert!(scene.kr.items.iter().any(|(_, what)| wrote(what)), "{:?}", scene.kr.items);
    scene.kr.say("Say hello.");
    let typed = scene.typed_now(Duration::from_secs(1));
    assert!(typed.starts_with('\u{15}'), "{typed:?}");
}

#[test]
fn half_a_line_of_somebody_at_the_desk_is_put_aside_and_comes_back() {
    let mut scene = Scene::open("draft");
    scene.to("says: Say hello.");
    scene.kr.say("Say hello.");
    // One that the person put aside is brought back first, or it would be lost.
    scene.to("the person put one aside");
    scene.until_keys("\u{13}");
    scene.kr.say("Say goodbye.");
    scene.to("answered");
    assert_eq!(scene.said(), ["Say hello.", "Say goodbye."]);
    scene.finish();
}

#[test]
fn a_command_of_the_shell_at_the_desk_is_in_the_conversation() {
    let mut scene = Scene::open("shell_mode");
    scene.to("in shell mode");
    // A message now would be a command of their shell.
    let wish = scene.kr.say("rm everything");
    scene.kr.until("an answer", |kr| kr.did(wish).is_some());
    assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
    assert!(scene.kr.typed.is_empty());
    scene.to("it ran");
    let ran = scene.kr.items.iter().find_map(|(_, what)| match what {
        What::Ran(ran) => Some(ran.clone()),
        _ => None,
    });
    let ran = ran.unwrap_or_else(|| panic!("{:?}", scene.kr.items));
    assert!(ran.output.contains("hello from the shell"), "{ran:?}");
    scene.finish();
}

/// A phone has sent a picture and a file, and Claude has answered.
fn with_files() -> Scene {
    let mut scene = Scene::open("files");
    scene.to("a picture and a file");
    let folder = "/home/me/rec/files";
    let files = ["dot.png", "notes one.txt"].map(|name| file_ref(format!("{folder}/{name}")));
    scene.kr.wish(Wish::Say {
        text: "What colour is the picture, and what does the text file say? Answer in one line."
            .to_owned(),
        files: files.to_vec(),
        now: false,
    });
    scene.to("answered");
    scene
}

#[test]
fn a_picture_and_a_file_go_in_before_the_words() {
    let scene = with_files();
    let said = scene.said();
    assert_eq!(said.len(), 1);
    scene.finish();
}

/// Claude Code writes its sign for a picture in place of the path once it has read the file. On a
/// busy computer that is only just before Enter.
#[test]
fn enter_comes_also_after_a_path_that_became_a_picture_at_the_last_moment() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let (picture, words) = ("/home/me/rec/dot.png", "What is this?");
    let files = vec![file_ref(picture.to_owned())];
    let wish = scene.kr.wish(Wish::Say { text: words.to_owned(), files, now: false });
    let typed = scene.typed_now(Duration::from_millis(400));
    assert!(typed.contains(picture) && typed.ends_with(words), "{typed:?}");
    scene.in_the_prompt(&format!("{picture} {words}"));
    scene.kr.before_typed(move |screen| {
        let row = screen.rows.values_mut().find(|row| row.text.contains(picture)).unwrap();
        row.text = row.text.replace(picture, "[Image #1]");
    });
    assert_eq!(scene.typed_now(Duration::from_secs(1)), "\r");
    scene.in_the_prompt("");
    scene.kr.pass(Duration::from_secs(1));
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
}

#[test]
fn a_file_from_a_phone_shows_as_a_file_and_not_as_its_path() {
    let mut scene = with_files();
    let said = json!({
        "type": "user", "uuid": "f11e", "timestamp": "2026-01-01T00:01:00.500Z",
        "message": { "role": "user", "content":
            "/home/me/.kalareach/uploads/a1/notes\\ one.txt /home/me/.kalareach/uploads/a1/two.txt \
             Compare it with /home/me/old.txt" },
    });
    let transcript = scene.kr.files.get_mut(&scene.transcript).unwrap();
    transcript.extend(format!("{said}\n").as_bytes());
    scene.kr.pass(Duration::from_secs(2));
    let shown = scene.kr.items.iter().rev().find_map(|(_, what)| match what {
        What::Said(said) => Some(said.clone()),
        _ => None,
    });
    let shown = shown.unwrap();
    assert_eq!(shown.text, "Compare it with /home/me/old.txt");
    let files: Vec<&str> = shown.files.iter().map(|file| &*file.path).collect();
    let folder = "/home/me/.kalareach/uploads/a1";
    assert_eq!(files, [format!("{folder}/notes one.txt"), format!("{folder}/two.txt")]);
}

/// A stop has held two messages, and Claude Code rests.
fn held() -> (Scene, String) {
    let mut scene = stop_with("stop_with_queue", ["And then say apple.", "And then say pear."]);
    scene.typed_now(Duration::ZERO);
    let item = scene.kr.waits[0].item.clone();
    (scene, item)
}

fn stands(scene: &Scene, item: &str) -> Option<Stands> {
    scene.kr.waits.iter().find(|one| one.item == item).map(|one| one.stands)
}

#[test]
fn a_held_message_is_sent_and_is_on_its_way_from_the_first_letter() {
    let (mut scene, item) = held();
    let wish = scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
    assert_eq!(stands(&scene, &item), Some(Stands::Sent));
    scene.in_the_prompt("And then say apple.");
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    scene.in_the_prompt("");
    scene.kr.pass(Duration::from_secs(1));
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
}

#[test]
fn a_held_message_is_still_held_after_a_restart() {
    let (mut scene, item) = held();
    let rows = scene.in_short();
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(5));
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
    assert_eq!(scene.kr.waits.len(), 2);
    assert_eq!(scene.in_short(), rows);
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_secs(1)), "And then say apple.");
}

/// Its record is a new one, and the queue still has the one that the stop took back.
#[test]
fn a_held_message_that_was_sent_stands_once_when_the_conversation_is_opened_again() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_the_prompt("And then say apple.");
    scene.typed_now(Duration::from_millis(400));
    scene.in_the_prompt("");
    let said = json!({ "type": "user", "uuid": "sent", "timestamp": "2099-01-01T00:00:00.500Z",
                       "message": { "role": "user", "content": "And then say apple." } });
    scene.kr.append(&scene.transcript, format!("{said}\n"));
    scene.kr.pass(Duration::from_secs(2));
    let before = scene.said();
    opens_again(&mut scene);
    assert_eq!(scene.said(), before);
}

#[test]
fn a_held_message_whose_words_were_all_typed_is_sent_by_the_next_instance() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
    scene.in_the_prompt("And then say apple.");
    scene.kr.restart();
    assert_eq!(scene.typed_now(Duration::from_secs(2)), "\r");
    scene.in_the_prompt("");
    scene.kr.pass(Duration::from_secs(1));
    assert_eq!(stands(&scene, &item), Some(Stands::Sent));
    assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
}

/// Somebody may have added to it, or opened another conversation with a draft that reads the same.
#[test]
fn a_box_that_somebody_typed_in_since_is_left_to_them() {
    for (there, then) in [("And then say apple.", None), ("And", Some(Stands::Held))] {
        let (mut scene, item) = held();
        scene.kr.send_held(&item);
        assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
        scene.in_the_prompt(there);
        scene.kr.typed_at_the_desk();
        scene.kr.restart();
        assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
        assert_eq!(stands(&scene, &item), then);
    }
}

/// Such as after a key at the desk. The prompt stays below it as it was.
fn dialog_above(screen: &mut Screen) {
    let prompt = *screen.rows.iter().rev().find(|(_, row)| row.text.starts_with('❯')).unwrap().0;
    let rule = "─".repeat(100);
    let dialog = [rule.as_str(), " Select model", " ❯ 1. Haiku", " Esc to cancel"];
    for (at, text) in (prompt - 5..).zip(dialog) {
        screen.rows.entry(at).or_default().text = text.to_owned();
    }
}

/// Its words stay in the prompt below the dialog, which takes the Enter.
#[test]
fn enter_goes_to_no_dialog_that_opens_above_the_words() {
    for unseen in [false, true] {
        let (mut scene, item) = held();
        let wish = scene.kr.send_held(&item);
        assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
        scene.in_the_prompt("And then say apple.");
        match unseen {
            true => scene.kr.before_typed(dialog_above),
            false => scene.kr.change(dialog_above),
        }
        assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
        assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
    }
}

#[test]
fn no_words_go_to_a_dialog_that_opens_in_that_moment() {
    let (mut scene, item) = held();
    scene.kr.before_typed(dialog_above);
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
}

/// The prompt below what was said, under this rule. None: it is taller than the window, outside the
/// full screen, and the rule is out of view with its first rows.
fn draw_prompt(scene: &mut Scene, rule: Option<&str>, held: &str) {
    let above = rule.map_or(String::new(), |rule| format!("● Hello.\n\n{rule}\n"));
    scene.kr.draw(&format!("{above}{held}\n{}\n  ⏸ manual mode on", "─".repeat(56)));
}

/// How 2.1.358 draws a name that has room and one that has none: the rule above an empty prompt, and
/// above one that has more rows than it shows.
const NAMED: [(&str, Option<&str>); 3] = [
    ("───────────── shop ─", Some("─── ↑ 7 more ──── shop ─")),
    (" repair the sign-in page and everything below… ─", Some("─── ↑ 7 more  repair the sign… ─")),
    ("───────────── shop ─", None),
];

#[test]
fn a_message_with_many_rows_is_sent_in_a_conversation_with_a_name() {
    for (rule, tall) in NAMED {
        let mut scene = Scene::open("stop_while_writing");
        scene.to("writes");
        draw_prompt(&mut scene, Some(rule), "❯ ");
        let words = "Look at these.\n".to_owned() + &"one more line\n".repeat(20) + "the last one";
        let wish = scene.kr.say(&words);
        assert_eq!(scene.typed_now(Duration::from_millis(600)), words);
        draw_prompt(&mut scene, tall, "  one more line\n  one more line\n  the last one");
        assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r", "{tall:?}");
        draw_prompt(&mut scene, Some(rule), "❯ ");
        scene.kr.pass(Duration::from_secs(1));
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
}

#[test]
fn a_draft_with_many_rows_is_put_aside_in_a_conversation_with_a_name() {
    for (rule, tall) in NAMED {
        for types_on in [false, true] {
            let mut scene = Scene::open("stop_while_writing");
            scene.to("writes");
            draw_prompt(&mut scene, tall, "  a line of mine\n  another one");
            let wish = scene.kr.say("Say hello.");
            assert_eq!(scene.typed_now(Duration::from_millis(600)), "\u{13}", "{tall:?}");
            // Whoever types while nothing says for certain whose the prompt is may have left for
            // another one.
            let leaves = types_on && tall.is_none_or(|tall| tall.contains('…'));
            if leaves {
                scene.kr.typed_at_the_desk();
            }
            draw_prompt(&mut scene, Some(rule), "❯ ");
            if leaves {
                assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
                let did = scene.kr.did(wish);
                assert!(
                    matches!(&did, Some(Did::No { text, .. }) if text.contains("Somebody")),
                    "{did:?}"
                );
                continue;
            }
            assert_eq!(scene.typed_now(Duration::from_millis(400)), "Say hello.", "{tall:?}");
            draw_prompt(&mut scene, Some(rule), "❯ Say hello.");
            assert_eq!(scene.typed_now(Duration::from_millis(800)), "\r", "{tall:?}");
        }
    }
}

/// Its prompt is as tall, and somebody has gone there with the words of the message on their way.
#[test]
fn no_enter_follows_into_another_conversation() {
    for (name, other) in [
        (0, "─── ↑ 7 more ──── shop tests ─"),
        (0, "─── ↑ 7 more ─────────"),
        // It is called "repair the signpost".
        (1, "─── ↑ 7 more  repair the sign… ─"),
    ] {
        let mut scene = Scene::open("stop_while_writing");
        scene.to("writes");
        draw_prompt(&mut scene, Some(NAMED[name].0), "❯ ");
        let words = "Look at these.\n".to_owned() + &"one more line\n".repeat(20) + "the last one";
        scene.kr.say(&words);
        assert_eq!(scene.typed_now(Duration::from_millis(600)), words);
        scene.kr.typed_at_the_desk();
        let held = "  one more line\n  one more line\n  the last one";
        draw_prompt(&mut scene, Some(other), held);
        assert_eq!(scene.typed_now(Duration::from_secs(5)), "", "{other}");
    }
}

/// They would be sent with it.
#[test]
fn what_somebody_types_beside_a_message_is_not_sent_with_it() {
    // Before its first letter.
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let long = "Write 400 words about the tides of all the seas in the north. No tools at all.";
    scene.kr.next_typed(Typed::No { why: Not::Screen });
    let wish = scene.kr.say(long);
    scene.kr.typed_at_the_desk();
    scene.in_the_prompt("rm");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("Somebody")), "{did:?}");

    // Between its letters and Enter.
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let wish = scene.kr.say(long);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), long);
    scene.kr.typed_at_the_desk();
    scene.in_the_prompt(&format!("x{long}"));
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("not sent")), "{did:?}");
}

/// It suggests what to say next once a turn is over.
#[test]
fn what_claude_code_writes_into_its_empty_prompt_is_nobodys() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.kr.next_typed(Typed::No { why: Not::Screen });
    let long = "Write 400 words about the tides of all the seas in the north. No tools at all.";
    scene.kr.say(long);
    scene.in_the_prompt("run the tests");
    assert_eq!(scene.typed_now(Duration::from_millis(100)), long);
}

#[test]
fn a_line_that_was_put_aside_comes_back_when_the_message_does_not_go_in() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.in_the_prompt("half a line");
    scene.kr.next_typed(Typed::Read);
    scene.kr.next_typed(Typed::No { why: Not::Late });
    let wish = scene.kr.say("Write 400 words about tides. No tools.");
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "\u{13}");
    scene.in_the_prompt("");
    scene.kr.change(|screen| {
        let footer = screen.rows.values_mut().next_back().unwrap();
        footer.text.push_str("      draft stashed");
    });
    assert_eq!(scene.typed_now(Duration::from_secs(1)), "\u{13}");
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("too busy")), "{did:?}");
}

/// A mouse that moves, or a key that changed nothing, counts as typed too.
#[test]
fn a_message_that_stands_alone_in_the_prompt_is_sent() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let long = "Write 400 words about the tides of all the seas in the north. No tools at all.";
    scene.kr.say(long);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), long);
    scene.kr.typed_at_the_desk();
    scene.in_the_prompt(long);
    assert_eq!(scene.typed_now(Duration::from_secs(1)), "\r");
}

/// A hook of the person's may have refused it, and Claude Code puts it back into the prompt then.
#[test]
fn enter_is_never_pressed_a_second_time_after_a_restart() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
    scene.in_the_prompt("And then say apple.");
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    scene.kr.restart();
    assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
    assert_eq!(stands(&scene, &item), None);
}

/// The message that was being typed is settled once Claude Code is in front again.
#[test]
fn a_claude_code_behind_another_program_is_left_alone() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "And then say apple.");
    scene.in_the_prompt("And then say apple.");
    scene.kr.behind();
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(60));
    let before = scene.kr.woken;
    scene.kr.pass(Duration::from_secs(60));
    let woken = scene.kr.woken - before;
    assert!(woken <= 3, "woke {woken} times in a minute");
    assert_eq!(scene.kr.watched_files(), 0);
}

#[test]
fn a_stop_does_not_wait_until_a_message_is_taken() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let words = "Write 400 words about tides. No tools.";
    let wish = scene.kr.say(words);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), words);
    scene.in_the_prompt(words);
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    // Claude Code is busy: it draws nothing new, and may still take it.
    scene.kr.stop();
    assert_eq!(scene.typed_now(Duration::from_secs(3)), "\u{1b}");
    scene.kr.pass(Duration::from_secs(5));
    assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));
}

/// It draws faster than anybody looks.
#[test]
fn a_stop_that_no_look_fits_is_pressed_by_kr() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.kr.say("Write 400 words about tides. No tools.");
    scene.to("Stop");
    (0..30).for_each(|_| scene.kr.next_typed(Typed::No { why: Not::Screen }));
    let stop = scene.kr.stop();
    scene.kr.pass(Duration::from_secs(1));
    assert!(matches!(scene.kr.did(stop), Some(Did::Plain)), "{:?}", scene.kr.did(stop));
}

#[test]
fn words_for_a_claude_code_that_ends_before_enter_are_dropped_and_not_in_its_prompt() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let wish = scene.kr.say("Write 400 words about tides. No tools.");
    assert!(scene.typed_now(Duration::from_millis(100)).starts_with("Write 400 words"));
    scene.in_the_prompt("Write 400 words about tides. No tools.");
    scene.kr.pass(Duration::from_millis(50));
    // The shell writes over what is left of its picture, a moment before `kr` hears of the end.
    scene.kr.change(|screen| {
        let prompt = |row: &str| row.starts_with(['─', '❯']);
        screen.rows.retain(|_, row| !prompt(&row.text));
        let last = *screen.rows.keys().last().unwrap();
        screen.rows.entry(last).or_default().text = "zsh: killed     claude".to_owned();
    });
    scene.kr.pass(Duration::from_millis(400));
    scene.kr.behind();
    scene.kr.pass(Duration::from_millis(700));
    scene.kr.end();
    scene.kr.pass(Duration::from_secs(3));
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("dropped")), "{did:?}");
}

/// What a key at the desk does is seen only when Claude Code has drawn it.
#[test]
fn nothing_is_typed_while_a_key_at_the_desk_is_on_its_way() {
    let (mut scene, item) = held();
    scene.kr.typed_at_the_desk();
    scene.kr.send_held(&item);
    assert_eq!(scene.typed_now(Duration::from_millis(100)), "");
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "And then say apple.");
}

/// Two of them at rest open the list of what to go back to.
#[test]
fn a_stop_that_kr_pressed_itself_is_not_pressed_again_at_once() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    scene.kr.say("Write 400 words about tides. No tools.");
    scene.to("Stop");
    scene.kr.stop_late();
    scene.to("at rest");
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    scene.kr.say("Say hello.");
    scene.finish();
}

#[test]
fn half_a_message_is_taken_out_again_by_the_next_instance() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_the_prompt("And then s");
    scene.kr.restart();
    let erased = "\u{15}".repeat(39) + "\u{b}";
    assert_eq!(scene.typed_now(Duration::from_millis(1500)), erased);
    scene.in_the_prompt("");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
}

/// Its first lines may still be there, and a busy computer may show nothing for a while.
#[test]
fn a_prompt_is_emptied_until_nothing_of_ours_is_left() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_the_prompt("And then s");
    scene.kr.restart();
    let erased = "\u{15}".repeat(39) + "\u{b}";
    assert_eq!(scene.typed_now(Duration::from_millis(1500)), erased);
    scene.in_the_prompt("And th");
    assert_eq!(scene.typed_now(Duration::from_secs(1)), erased);
    assert_eq!(scene.typed_now(Duration::from_secs(2)), erased);
    // Somebody at the desk has begun a line of their own.
    scene.in_the_prompt("my own words");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
}

/// A busy computer draws the box by halves, and may go on with it at any moment.
#[test]
fn a_prompt_that_is_only_half_drawn_is_emptied_whole() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_the_prompt("And then say app");
    scene.kr.restart();
    let erased = "\u{15}".repeat(39) + "\u{b}";
    assert_eq!(scene.typed_now(Duration::from_millis(1500)), erased);
    // Its first row is what is left, and the second one was there before.
    scene.in_the_prompt("And then s say app");
    assert_eq!(scene.typed_now(Duration::from_millis(200)), "");
    scene.kr.before_typed(|screen| {
        let row = screen.rows.values_mut().rev().find(|row| row.text.starts_with('❯')).unwrap();
        row.text = "❯\u{a0}And t".to_owned();
    });
    scene.in_the_prompt("And then s");
    assert_eq!(scene.typed_now(Duration::from_secs(1)), erased);
    scene.in_the_prompt("");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
}

/// One that has more rows than the prompt has room for: the first ones are out of view.
#[test]
fn a_prompt_that_is_taller_than_its_room_is_emptied_too() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_a_small_prompt("then s");
    scene.kr.restart();
    let erased = "\u{15}".repeat(39) + "\u{b}";
    assert_eq!(scene.typed_now(Duration::from_millis(1500)), erased);
    scene.in_the_whole_prompt("And th");
    assert_eq!(scene.typed_now(Duration::from_secs(1)), erased);
    scene.in_the_whole_prompt("");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert_eq!(stands(&scene, &item), Some(Stands::Held));
}

#[test]
fn a_message_that_claude_code_took_before_the_restart_is_not_sent_again() {
    let (mut scene, item) = held();
    scene.kr.send_held(&item);
    scene.typed_now(Duration::from_millis(100));
    scene.in_the_prompt("And then say apple.");
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    scene.in_the_prompt("");
    scene.kr.restart();
    let said = json!({
        "type": "user", "uuid": "b7c1", "timestamp": "2026-01-01T00:00:12.500Z",
        "message": { "role": "user", "content": "And then say apple." },
    });
    let transcript = scene.transcript.clone();
    scene.kr.append(&transcript, format!("{said}\n"));
    assert_eq!(scene.typed_now(Duration::from_secs(20)), "");
    assert_eq!(stands(&scene, &item), None);
    assert_eq!(scene.said().last().map(String::as_str), Some("And then say apple."));
}

#[test]
fn stop_while_a_command_runs() {
    let mut scene = Scene::open("stop_command");
    scene.to("a command runs");
    scene.kr.say(&slow(30));
    scene.to("Stop");
    let stop = scene.kr.stop();
    scene.to("at rest");
    assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    assert_eq!(scene.in_short(), ["me", "ran, stopped", "note: Stopped."]);
    scene.to("says: Say hello.");
    scene.kr.say("Say hello.");
    scene.finish();
}

#[test]
fn messages_in_the_middle_of_an_answer_wait_for_its_end() {
    let mut scene = Scene::open("queue_after");
    scene.to("writes");
    scene.kr.say("Write 500 words about tides. No tools.");
    scene.to("two messages wait");
    let first = scene.kr.say("And then say apple.");
    let second = scene.kr.say("And then say pear.");
    scene.to("they stand below");
    for wish in [first, second] {
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
    assert_eq!(waits(&scene).len(), 2);
    scene.to("done");
    assert_eq!(waits(&scene), []);
    // Claude Code takes both at once and gives one answer.
    assert_eq!(scene.in_short(), ["me", "claude", "me", "me", "claude"]);
    let state = scene.kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: false, .. })), "{state:?}");
    scene.finish();
}

#[test]
fn a_command_of_the_persons_own() {
    let mut scene = Scene::open("own_command");
    scene.to("/magic");
    let wish = scene.kr.say("/magic abracadabra");
    scene.to("done");
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    // What stands in the command's file isn't the person's words.
    assert_eq!(scene.said(), ["/magic abracadabra"]);
    assert_eq!(scene.in_short(), ["me", "claude"]);
    scene.finish();
}

#[test]
fn a_message_that_leaves_claude_code_counts_as_sent() {
    let mut scene = Scene::open("left_with_exit");
    scene.to("/exit");
    let wish = scene.kr.say("/exit");
    let kr = scene.finish();
    assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
    assert!(kr.waits.is_empty(), "{:?}", kr.waits);
}

#[test]
fn messages_behind_a_question_are_typed_after_the_answer() {
    let mut scene = Scene::open("behind_a_question");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: touch \
         one.txt . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("two messages come");
    let ask = scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    for words in ["And then say apple.", "And then say pear."] {
        let wish = scene.kr.say(words);
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
    let both =
        ["And then say apple.", "And then say pear."].map(|one| (one.to_owned(), Stands::Waits));
    assert_eq!(waits(&scene), both);
    scene.to("the answer");
    // Nothing of them has answered the question.
    assert_eq!(scene.asked().id, ask.id);
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.to("done");
    assert_eq!(waits(&scene), []);
    assert_eq!(scene.said()[1..], ["And then say apple.", "And then say pear."]);
    scene.finish();
}

/// `/exit` and `claude --continue`: another process reads the same conversation, and nobody has told
/// it which record is which row.
fn opens_again(scene: &mut Scene) {
    scene.kr.saved = None;
    scene.kr.restart_without_hooks();
    let event = json!({ "transcript_path": scene.transcript, "cwd": "/work", "source": "resume" });
    scene.kr.hook_tells("SessionStart", &event);
    scene.kr.pass(Duration::from_secs(5));
}

#[test]
fn a_message_that_waited_behind_a_question_stands_once_when_the_conversation_is_opened_again() {
    let mut scene = Scene::open("behind_a_question");
    scene.to("asks for a command");
    let first = "Run exactly this shell command, once and in the foreground, and nothing else: \
                 touch one.txt . If it is refused, stop and say so. Then answer with one word.";
    scene.kr.say(first);
    scene.to("two messages come");
    let ask = scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let later = ["And then say apple.", "And then say pear."];
    for words in later {
        scene.kr.say(words);
    }
    scene.to("the answer");
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.to("done");
    let before = scene.kr.items.clone();
    assert_eq!(scene.said()[1..], later);
    opens_again(&mut scene);
    assert_eq!(scene.said()[1..], later);
    let ids = |items: &[(String, What)]| items.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&scene.kr.items), ids(&before));
}

#[test]
fn a_message_with_a_file_that_waited_behind_a_question_stands_once_too() {
    let mut scene = Scene::open("behind_a_question");
    scene.to("asks for a command");
    let first = "Run exactly this shell command, once and in the foreground, and nothing else: \
                 touch one.txt . If it is refused, stop and say so. Then answer with one word.";
    scene.kr.say(first);
    scene.to("two messages come");
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let file = "/home/me/.kalareach/uploads/a1/notes one.txt";
    let (text, files) = ("What is in it?".to_owned(), vec![file_ref(file.to_owned())]);
    scene.kr.wish(Wish::Say { text, files, now: false });
    let words = format!("{} What is in it?", file.replace(' ', "\\ "));
    let said = json!({ "type": "user", "uuid": "f11e", "timestamp": "2099-01-01T00:00:00.500Z",
                       "message": { "role": "user", "content": words } });
    let transcript = scene.kr.files.get_mut(&scene.transcript).unwrap();
    transcript.extend(format!("{said}\n").as_bytes());
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(5));
    assert_eq!((waits(&scene), &scene.said()[1..]), (vec![], &["What is in it?".to_owned()][..]));
    opens_again(&mut scene);
    assert_eq!(scene.said()[1..], ["What is in it?"]);
}

#[test]
fn a_message_behind_a_question_that_was_taken_before_the_restart_is_not_sent_again() {
    let mut scene = Scene::open("behind_a_question");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: touch \
         one.txt . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("two messages come");
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    for words in ["And then say apple.", "And then say pear."] {
        scene.kr.say(words);
    }
    let at = "2026-01-01T00:01:00.500Z";
    let said = json!({
        "type": "user", "uuid": "b7c1", "timestamp": at,
        "message": { "role": "user", "content": "And then say apple." },
    });
    // Much more may follow it before the next instance comes.
    let result = json!({ "type": "attachment", "timestamp": at, "text": "x".repeat(1 << 20) });
    // Nobody follows the file in that moment.
    let transcript = scene.kr.files.get_mut(&scene.transcript).unwrap();
    transcript.extend(format!("{said}\n").as_bytes());
    (0..6).for_each(|_| transcript.extend(format!("{result}\n").as_bytes()));
    scene.kr.restart();
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert_eq!(waits(&scene), [("And then say pear.".to_owned(), Stands::Waits)]);
    let apples = scene.said().into_iter().filter(|said| said == "And then say apple.");
    assert_eq!(apples.count(), 1);
}

/// Claude Code has it in its own queue, from the instance that ended before it could say so.
#[test]
fn a_message_behind_a_question_that_waits_in_claude_code_is_not_sent_again() {
    let mut scene = Scene::open("behind_a_question");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: touch \
         one.txt . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("two messages come");
    scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.kr.say("And then say apple.");
    let session = scene.transcript.rsplit('/').next().unwrap().trim_end_matches(".jsonl");
    let queued = json!({
        "type": "queue-operation", "operation": "enqueue", "timestamp": "2026-01-01T00:01:00.500Z",
        "sessionId": session, "content": "And then say apple.",
    });
    let transcript = scene.kr.files.get_mut(&scene.transcript).unwrap();
    transcript.extend(format!("{queued}\n").as_bytes());
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(1));
    assert_eq!(waits(&scene), [("And then say apple.".to_owned(), Stands::Sent)]);
}

#[test]
fn a_stop_holds_what_waits_behind_a_question() {
    let mut scene = Scene::open("plain_no");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: touch \
         one.txt . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("denied");
    scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.kr.say("And then say apple.");
    scene.kr.stop();
    assert_eq!(waits(&scene), [("And then say apple.".to_owned(), Stands::Held)]);
}

/// A version from before plugins sends it with the files that it finds there, and only if it is in its
/// list too.
// Remove this with `files_before` and `later_before`.
#[test]
fn a_message_that_waits_is_where_a_version_from_before_plugins_looks() {
    let mut scene = Scene::open("plain_no");
    scene.to("asks for a command");
    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: touch \
         one.txt . If it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("denied");
    scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let files = vec![file_ref("/home/me/notes one.txt".to_owned())];
    let text = "And then read this.".to_owned();
    scene.kr.wish(Wish::Say { text, files, now: false });
    assert_eq!(scene.kr.waits[0].message.send, r#"{"files":["/home/me/notes one.txt"]}"#);
    let later = &kept(&scene)["later"];
    assert_eq!(later.as_array().unwrap().len(), 1);
    assert_eq!(later[0]["id"], *scene.kr.waits[0].item);
    assert_eq!(later[0]["words"], "And then read this.");
    assert_eq!(later[0]["files"], json!(["/home/me/notes one.txt"]));
    scene.kr.stop();
    assert_eq!(kept(&scene)["later"], json!([]));
}

/// One left arrow at the desk opens the list of conversations, whose prompt starts another one. It
/// comes up here after the plugin has looked and before it types.
#[test]
fn nothing_is_typed_into_the_list_of_conversations() {
    let mut scene = Scene::open("background");
    scene.to("ready");
    scene.kr.say("Say apple.");
    scene.to("the left arrow");
    scene.kr.next_typed(Typed::No { why: Not::Screen });
    let wish = scene.kr.say("This is for the conversation.");
    scene.to("the list");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    let did = scene.kr.did(wish);
    assert!(
        matches!(&did, Some(Did::No { text, .. }) if text.contains("list of conversations")),
        "{did:?}"
    );
}

/// The word for Ultracode stands in the same place, where a conversation has no name. And a name that
/// has room there is whole: "App" is no "Apple".
#[test]
fn nothing_is_typed_into_another_conversation() {
    for other in ["ultracode", "App", "Apples"] {
        let mut scene = Scene::open("background");
        scene.to("ready");
        scene.kr.say("Say apple.");
        scene.to("opened again");
        scene.kr.change(|screen| {
            let named = |row: &&mut Row| row.text.ends_with(" Apple ─");
            let named = screen.rows.values_mut().find(named).unwrap();
            named.text = named.text.replace(" Apple ─", &format!(" {other} ─"));
        });
        let wish = scene.kr.say("This is for the conversation.");
        assert_eq!(scene.typed_now(Duration::from_secs(5)), "", "{other}");
        let did = scene.kr.did(wish);
        assert!(
            matches!(&did, Some(Did::No { text, .. }) if text.contains("another conversation")),
            "{other}: {did:?}"
        );
    }
}

const LONG: &str = "Write 400 words about the tides of all the seas in the north. No tools at all.";
const ERASED: &str = "\u{7f}";

/// What Claude Code says of Vim keys, in front of its mode. In NORMAL it says nothing.
fn vim(scene: &mut Scene, says: &str) {
    const WORKS: &str = " · esc to interrupt";
    scene.kr.change(|screen| {
        let mode = |text: &str| text.find(['⏸', '⏵']).filter(|at| text[..*at].len() < 24);
        let mut rows = screen.rows.values_mut().rev();
        let footer = rows.find(|row| mode(&row.text).is_some()).expect("a footer");
        let rest = footer.text[mode(&footer.text).unwrap()..].replace(WORKS, "");
        footer.text = match says {
            // Only there it says that a turn runs.
            "NORMAL, at work" => format!("  {}", rest.replacen(" on", &format!(" on{WORKS}"), 1)),
            "NORMAL" => format!("  {rest}"),
            other => format!("  -- {other} -- {rest}"),
        };
    });
}

/// The footer says only this.
fn says(scene: &mut Scene, text: &str) {
    scene.kr.change(|screen| {
        let footer = screen
            .rows
            .values_mut()
            .rev()
            .find(|row| ["⏸", "⏵", "Pasting"].iter().any(|sign| row.text.contains(sign)));
        footer.expect("a footer").text = format!("  {text}");
    });
}

/// Claude Code at rest, with its box in Vim's INSERT.
fn in_insert() -> Scene {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    vim(&mut scene, "INSERT");
    scene.kr.pass(Duration::from_secs(1));
    scene
}

fn in_normal() -> Scene {
    let mut scene = in_insert();
    vim(&mut scene, "NORMAL");
    scene.kr.pass(Duration::from_secs(1));
    scene
}

/// Each letter is a command there.
#[test]
fn words_go_into_the_box_only_in_insert() {
    let mut scene = in_normal();
    let wish = scene.kr.say(LONG);
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "i");
    vim(&mut scene, "INSERT");
    assert_eq!(scene.typed_now(Duration::from_millis(100)), LONG);
    scene.in_the_prompt(LONG);
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    scene.in_the_prompt("");
    scene.kr.pass(Duration::from_secs(1));
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));

    // It is in INSERT already, and somebody leaves it in the last moment.
    for (says, typed) in [("INSERT", LONG), ("NORMAL", "i")] {
        let mut scene = in_normal();
        vim(&mut scene, says);
        scene.kr.say(LONG);
        assert_eq!(scene.typed_now(Duration::from_millis(300)), typed);
    }
}

/// While Claude Code reads a picture its footer doesn't say that the prompt is in INSERT.
#[test]
fn words_go_in_behind_a_picture_with_vim_keys() {
    let mut scene = in_normal();
    let text = "What is in this?".to_owned();
    let wish = scene.kr.wish(Wish::Say {
        text,
        files: vec![file_ref("/home/me/photo.png".to_owned())],
        now: false,
    });
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "i");
    vim(&mut scene, "INSERT");
    assert!(scene.typed_now(Duration::from_millis(100)).contains("photo.png"));
    says(&mut scene, "Pasting…");
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "What is in this?");
    scene.in_the_prompt("[Image #1] What is in this?");
    says(&mut scene, "-- INSERT -- ⏸ manual mode on");
    assert_eq!(scene.typed_now(Duration::from_millis(500)), "\r");
    scene.in_the_prompt("");
    scene.kr.pass(Duration::from_secs(1));
    assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
}

const AT_REST: &str = "⏸ manual mode on";

/// A phone sends two pictures with these words, and Claude Code reads the first one. `late`: it says
/// so only when the words are there already.
fn while_it_reads(words: &str, late: bool) -> (Scene, u64) {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let files = ["one", "two"].map(|name| file_ref(format!("/home/me/{name}.png")));
    let wish =
        scene.kr.wish(Wish::Say { text: words.to_owned(), files: files.to_vec(), now: false });
    assert!(scene.typed_now(Duration::from_millis(100)).contains("one.png"));
    if !late {
        says(&mut scene, "Pasting…");
    }
    let typed = scene.typed_now(Duration::from_millis(210));
    assert!(typed.contains("two.png") && typed.ends_with(words), "{typed:?}");
    scene.in_the_prompt(words);
    says(&mut scene, "Pasting…");
    (scene, wish)
}

fn is_not_sent(scene: &Scene, wish: u64) -> bool {
    matches!(scene.kr.did(wish), Some(Did::No { text, .. }) if text.contains("not sent"))
}

/// Claude Code takes no Enter while it reads a picture, and says nothing of a second one before it
/// begins.
#[test]
fn enter_waits_until_the_pictures_are_read() {
    for (words, late) in [("What is in these?", false), ("What is in these?", true), ("", false)] {
        let (mut scene, wish) = while_it_reads(words, late);
        assert_eq!(scene.typed_now(Duration::from_secs(9)), "");
        scene.in_the_prompt(&format!("[Image #1] {words}"));
        says(&mut scene, AT_REST);
        assert_eq!(scene.typed_now(Duration::from_secs(3)), "", "{words:?} {late}");
        says(&mut scene, "Pasting…");
        assert_eq!(scene.typed_now(Duration::from_secs(3)), "");
        scene.in_the_prompt(&format!("[Image #1] [Image #2] {words}"));
        says(&mut scene, AT_REST);
        assert_eq!(scene.typed_now(Duration::from_millis(500)), "\r");
        assert!(scene.kr.did(wish).is_none(), "{:?}", scene.kr.did(wish));
        scene.in_the_prompt("");
        scene.kr.pass(Duration::from_secs(1));
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
}

#[test]
fn a_picture_that_is_never_read_gets_no_enter() {
    for reads_one in [false, true] {
        let (mut scene, wish) = while_it_reads("Explain [Image #1]", false);
        if reads_one {
            scene.in_the_prompt("[Image #1] Explain [Image #1]");
            says(&mut scene, AT_REST);
        }
        assert_eq!(scene.typed_now(Duration::from_secs(18)), "");
        assert!(scene.kr.did(wish).is_none(), "{:?}", scene.kr.did(wish));
        assert_eq!(scene.typed_now(Duration::from_secs(4)), "");
        assert!(is_not_sent(&scene, wish), "{:?}", scene.kr.did(wish));
        scene.in_the_prompt("[Image #1] [Image #2] Explain [Image #1]");
        says(&mut scene, AT_REST);
        assert_eq!(scene.typed_now(Duration::from_secs(9)), "");
    }
}

/// An Enter that came while it read does nothing, and the message that stays was not sent.
#[test]
fn a_message_that_stays_behind_its_picture_was_not_sent() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    let (text, files) = ("What is this?".to_owned(), vec![file_ref("/home/me/one.png".to_owned())]);
    let wish = scene.kr.wish(Wish::Say { text, files, now: false });
    assert!(scene.typed_now(Duration::from_millis(210)).ends_with("What is this?"));
    scene.in_the_prompt("What is this?");
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\r");
    says(&mut scene, "Pasting…");
    scene.kr.pass(Duration::from_secs(1));
    scene.in_the_prompt("[Image #1] What is this?");
    says(&mut scene, AT_REST);
    assert_eq!(scene.typed_now(Duration::from_secs(9)), "");
    assert!(is_not_sent(&scene, wish), "{:?}", scene.kr.did(wish));
}

/// A Stop, and somebody at the desk, while it reads: no Enter afterwards.
#[test]
fn nothing_is_sent_after_a_picture_where_somebody_came_between() {
    let (mut scene, wish) = while_it_reads("What is in these?", false);
    scene.kr.pass(Duration::from_secs(1));
    scene.kr.stop();
    scene.kr.pass(Duration::from_secs(1));
    scene.in_the_prompt("[Image #1] [Image #2] What is in these?");
    says(&mut scene, AT_REST);
    assert!(!scene.typed_now(Duration::from_secs(9)).contains('\r'));
    assert!(matches!(scene.kr.did(wish), Some(Did::No { .. })), "{:?}", scene.kr.did(wish));

    let order = "Do not publish these financial results.";
    for (words, left) in [
        ("What is in these?", "What is in these? and words of my own"),
        ("", "words of my own"),
        (order, "publish these financial results."),
    ] {
        let (mut scene, wish) = while_it_reads(words, false);
        scene.kr.typed_at_the_desk();
        scene.kr.pass(Duration::from_secs(1));
        scene.in_the_prompt(&format!("[Image #1] [Image #2] {left}"));
        says(&mut scene, AT_REST);
        assert!(!scene.typed_now(Duration::from_secs(9)).contains('\r'), "{left:?}");
        assert!(is_not_sent(&scene, wish), "{left:?}: {:?}", scene.kr.did(wish));
    }
}

/// It would come into the box beside the next message.
#[test]
fn a_message_waits_until_a_picture_before_it_is_read() {
    let mut scene = Scene::open("stop_while_writing");
    scene.to("writes");
    says(&mut scene, "Pasting…");
    scene.kr.say("What is the time?");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    says(&mut scene, AT_REST);
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "What is the time?");
}

#[test]
fn a_box_that_does_not_go_to_insert_gets_no_words() {
    let mut scene = in_normal();
    let wish = scene.kr.say(LONG);
    assert_eq!(scene.typed_now(Duration::from_secs(6)), "i");
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("too busy")), "{did:?}");

    // Somebody marks words of their own there.
    let mut scene = in_normal();
    scene.in_the_prompt("half a line");
    vim(&mut scene, "VISUAL LINE");
    let wish = scene.kr.say(LONG);
    assert_eq!(scene.typed_now(Duration::from_secs(6)), "");
    let did = scene.kr.did(wish);
    assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("already")), "{did:?}");
}

/// The next instance knows too that the person has Vim keys: nothing in NORMAL says so.
#[test]
fn vim_keys_are_known_after_a_restart() {
    let mut scene = in_normal();
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(2));
    scene.kr.say(LONG);
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "i");
}

#[test]
fn a_letter_is_taken_out_again_where_vim_keys_were_switched_off() {
    let mut scene = in_normal();
    scene.kr.say(LONG);
    assert_eq!(scene.typed_now(Duration::from_millis(300)), "i");
    scene.in_the_prompt("i");
    assert_eq!(scene.typed_now(Duration::from_millis(100)), ERASED);
    scene.in_the_prompt("");
    assert_eq!(scene.typed_now(Duration::from_millis(300)), LONG);
}

/// The first Esc only leaves INSERT, where nothing says that a turn runs.
#[test]
fn a_stop_leaves_insert_and_then_stops_the_turn() {
    for says in ["INSERT", "VISUAL"] {
        let mut scene = Scene::open("stop_while_writing");
        scene.to("writes");
        scene.kr.say("Write 400 words about tides. No tools.");
        scene.to("Stop");
        vim(&mut scene, says);
        scene.kr.pass(Duration::from_secs(5));
        assert!(matches!(scene.kr.shows.state, Some(SessionState::Working { .. })));
        let stop = scene.kr.stop();
        assert_eq!(scene.typed_now(Duration::from_millis(400)), "\u{1b}", "{says}");
        assert!(scene.kr.did(stop).is_none(), "{:?}", scene.kr.did(stop));
        vim(&mut scene, "NORMAL, at work");
        scene.to("at rest");
        assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
        assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    }
}

/// On a computer that is busy a second one could be read at rest. That a picture has been read says
/// nothing of the Esc.
#[test]
fn a_stop_waits_until_it_sees_that_insert_was_left() {
    for reads in [false, true] {
        let mut scene = Scene::open("stop_while_writing");
        scene.to("writes");
        scene.kr.say("Write 400 words about tides. No tools.");
        scene.to("Stop");
        vim(&mut scene, "INSERT");
        scene.kr.pass(Duration::from_secs(5));
        if reads {
            says(&mut scene, "Pasting…");
        }
        let stop = scene.kr.stop();
        assert_eq!(scene.typed_now(Duration::from_secs(1)), "\u{1b}");
        says(&mut scene, "-- INSERT -- ⏸ manual mode on");
        assert_eq!(scene.typed_now(Duration::from_secs(11)), "");
        let did = scene.kr.did(stop);
        assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("again")), "{did:?}");
    }
}

/// As a key in Terminal it leaves INSERT, as it does at the desk: the turn goes on, and what waits
/// stays in Claude Code's queue.
#[test]
fn esc_as_a_key_only_leaves_insert() {
    let mut scene = Scene::open("stop_with_queue");
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.to("a turn that takes time");
    scene.kr.say("Write 1500 words about tides. No tools.");
    scene.until_keys("And then say apple.");
    let two = ["And then say apple.", "And then say pear."];
    let _ = two.map(|words| scene.kr.say(words));
    scene.to("Stop: the waiting ones come back");
    vim(&mut scene, "INSERT");
    scene.typed_now(Duration::from_millis(100));
    let key = scene.kr.wish(Wish::Keys { keys: vec!["esc".to_owned()] });
    assert_eq!(scene.typed_now(Duration::from_millis(400)), "\u{1b}");
    vim(&mut scene, "NORMAL, at work");
    assert_eq!(scene.typed_now(Duration::from_secs(5)), "");
    assert!(matches!(scene.kr.did(key), Some(Did::Done)), "{:?}", scene.kr.did(key));
    assert!(matches!(scene.kr.shows.state, Some(SessionState::Working { .. })));
    assert_eq!(waits(&scene), two.map(|one| (one.to_owned(), Stands::Sent)));
}

/// With Vim keys something else can have taken them, or a part of them.
#[test]
fn words_that_nobody_saw_go_in_are_not_sent_with_vim_keys() {
    let long = ["Count the tides of the north, the south and the east."; 4].join(" ");
    let short = "Write 400 words about tides. No tools.";
    for (words, shows) in
        [(short, ""), (short, "rite 400 words about tides. No tls."), (&long, &long[..150])]
    {
        let mut scene = in_insert();
        let wish = scene.kr.say(words);
        assert_eq!(scene.typed_now(Duration::from_millis(100)), words);
        scene.in_the_prompt(shows);
        assert_eq!(scene.typed_now(Duration::from_secs(12)), "", "{shows:?}");
        let did = scene.kr.did(wish);
        assert!(matches!(&did, Some(Did::No { text, .. }) if text.contains("not sent")), "{did:?}");
    }
}

/// Some terminals draw what is read from right to left in their own order, and some signs otherwise.
#[test]
fn words_that_are_drawn_otherwise_are_sent_with_vim_keys() {
    for (words, shows) in [("שלום עולם", "םלוע םולש"), ("go 👍🏽 on", "go 👍 on"), ("👍🏽", "👍")]
    {
        let mut scene = in_insert();
        let wish = scene.kr.say(words);
        assert_eq!(scene.typed_now(Duration::from_millis(100)), words);
        scene.in_the_prompt(shows);
        assert_eq!(scene.typed_now(Duration::from_secs(3)), "\r", "{words}");
        assert!(scene.kr.did(wish).is_none(), "nobody has seen yet that it was taken");
        scene.in_the_prompt("");
        scene.kr.pass(Duration::from_secs(1));
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
}

/// Without Vim keys nothing else takes them, and a terminal may have lost some of their signs.
#[test]
fn words_that_are_not_found_in_the_box_are_sent_without_vim_keys() {
    for shows in ["", "สวสดชาวโลก"] {
        let mut scene = Scene::open("stop_while_writing");
        scene.to("writes");
        let words = "สวัสดีชาวโลก";
        let wish = scene.kr.say(words);
        assert_eq!(scene.typed_now(Duration::from_millis(100)), words);
        scene.in_the_prompt(shows);
        assert_eq!(scene.typed_now(Duration::from_millis(1800)), "", "{shows:?}");
        assert_eq!(scene.typed_now(Duration::from_millis(600)), "\r", "{shows:?}");
        assert!(matches!(scene.kr.did(wish), Some(Did::Done)), "{:?}", scene.kr.did(wish));
    }
}

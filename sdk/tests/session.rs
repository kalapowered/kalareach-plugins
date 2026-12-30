// SPDX-License-Identifier: Apache-2.0

//! A whole plugin against a `kr` of the test: `examples/small`.

use kr_plugin::api::talk::{Answer, SessionState, What};
use kr_plugin::api::{Did, Event as Told, Hook, Not, Over, Row, Stands, Taken, Typed, call};
use kr_plugin::native;
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use serde_json::json;

#[path = "../examples/small/lib.rs"]
mod small;

const BOOK: &str = "/home/me/.small/book.jsonl";

/// With its prompt on the screen. It shows what is typed there, and takes all of it away when it reads
/// the line.
fn small() -> Kr {
    let kr = Kr::new(small::plugin(), program("small")).on_type(|screen, bytes| match bytes {
        b"\r" => screen.rows.clear(),
        b"\x1b" => {}
        words => {
            let text = format!("> {}", String::from_utf8_lossy(words));
            screen.rows.insert(0, Row { text, ..Row::default() });
        }
    });
    let mut kr = kr.start();
    kr.draw(">");
    kr
}

fn line(id: &str, by: &str, text: &str) -> String {
    format!("{}\n", json!({ "id": id, "by": by, "text": text }))
}

#[test]
fn a_file_that_grows_becomes_the_conversation() {
    let mut kr = small();
    // It isn't there yet.
    kr.pass(Duration::from_secs(5));
    kr.append(BOOK, line("1", "me", "hi"));
    let answer = line("2", "small", "hello");
    // Half a line isn't one.
    kr.append(BOOK, &answer[..9]);
    assert_eq!(kr.items.len(), 1);
    kr.append(BOOK, &answer[9..]);
    assert!(matches!(kr.item("1"), Some(What::Said(said)) if said.text == "hi"));
    assert!(matches!(kr.item("2"), Some(What::Wrote { text, .. }) if text == "hello"));
    assert!(matches!(kr.shows.state, Some(SessionState::Finished { .. })));
}

#[test]
fn words_are_typed_once_where_they_belong() {
    let mut kr = small();
    let first = kr.say("one");
    assert_eq!(kr.all_typed(), "one\r");
    assert!(matches!(kr.did(first), Some(Did::Done)));
    assert!(kr.waits.is_empty());
    // It is busy now, so the next one waits its turn, and its row says so.
    let second = kr.say("two");
    kr.pass(Duration::from_secs(3));
    assert!(kr.did(second).is_none());
    assert_eq!(kr.waits[0].stands, Stands::Waits);
    kr.draw(">");
    kr.until("the second one is typed", |kr| kr.did(second).is_some());
    assert_eq!(kr.all_typed(), "one\rtwo\r");
}

#[test]
fn what_was_said_before_a_stop_is_not_typed_after_it() {
    let mut kr = small();
    kr.draw("busy");
    let said = kr.say("one");
    let stop = kr.stop();
    kr.draw(">");
    kr.pass(Duration::from_secs(20));
    assert_eq!(kr.all_typed(), "\x1b");
    assert!(matches!(kr.did(stop), Some(Did::Done)));
    assert!(matches!(kr.did(said), Some(Did::No { .. })));
    assert_eq!(kr.waits[0].stands, Stands::Held);
}

#[test]
fn a_message_whose_words_were_typed_never_comes_a_second_time() {
    let mut kr = small();
    kr.next_typed(Typed::Unknown);
    let said = kr.say("one");
    let item = kr.waits[0].item.clone();
    assert_eq!(kr.waits[0].stands, Stands::Sent);
    // It ends between the words and the Enter, and the next one looks for them.
    kr.restart();
    kr.pass(Duration::from_secs(20));
    assert_eq!((kr.waits[0].stands, kr.all_typed().as_str()), (Stands::Sent, ""));
    assert!(matches!(kr.did(said), Some(Did::No { .. })));
    kr.append(BOOK, line(&item, "me", "one"));
    assert!(kr.waits.is_empty());
}

#[test]
fn a_question_ends_once_on_the_phone_or_at_the_computer() {
    let mut kr = small();
    let hook = kr.hook("May", &json!({ "command": "make" }));
    kr.answer(&hook, Answer::Allow { always: None });
    assert_eq!(kr.print_of(&hook), Some(br#"{"allow":true}"#.as_slice()));
    assert!(matches!(&kr.answered[..], [(ask, Taken::Taken)] if *ask == hook));

    let hook = kr.hook("May", &json!({ "command": "make" }));
    kr.hook_gone(&hook);
    assert!(kr.asks.is_empty());
    assert!(matches!(&kr.unasked[..], [(ask, Over::Here { .. })] if *ask == hook));

    // One that waits as the plugin ends stays with the host, and nothing is printed for it.
    let hook = kr.hook("May", &json!({ "command": "make" }));
    kr.restart();
    assert_eq!((kr.asks.len(), kr.print_of(&hook)), (1, None));
}

#[test]
fn another_instance_goes_on_where_the_last_one_ended() {
    let mut kr = small();
    kr.append(BOOK, line("1", "me", "hi"));
    kr.draw("busy");
    kr.say("two");
    kr.restart();
    assert_eq!(kr.items.len(), 1);
    assert_eq!(kr.waits.len(), 1);
    // The program has it after all.
    let waits = kr.waits[0].item.clone();
    kr.append(BOOK, line(&waits, "me", "two"));
    assert!(kr.waits.is_empty());
    assert!(matches!(kr.item(&waits), Some(What::Said(said)) if said.text == "two"));
}

#[test]
fn the_last_lines_come_after_the_end() {
    let mut kr = small();
    kr.append(BOOK, line("1", "me", "hi"));
    kr.end();
    assert_eq!(kr.items.len(), 1);
}

#[test]
fn what_the_host_does_better_goes_back_to_it() {
    let mut kr = small();
    let run = kr.run("anything", None);
    assert!(matches!(kr.did(run), Some(Did::Plain)));
}

#[test]
fn a_question_without_an_instance() {
    let ask = |call: call::Call| {
        let answer = native::call(&small::plugin(), &kr_plugin::api::pack(&call, &[]).unwrap());
        kr_plugin::api::unpack::<call::Answer>(&answer).unwrap().0
    };
    let opens = |words: &[&str]| {
        let words = words.iter().map(|word| (*word).to_owned()).collect();
        ask(call::Call::Opens { words })
    };
    assert_eq!(opens(&[]), call::Answer::Yes { yes: true });
    assert_eq!(opens(&["--version"]), call::Answer::Yes { yes: false });
    let quote = call::Call::Quote { shell: "zsh".into(), word: "a b".into() };
    assert_eq!(ask(quote), call::Answer::Unknown);
}

#[test]
fn a_guard_of_the_typing_holds() {
    let mut kr = small();
    kr.next_typed(Typed::No { why: Not::Screen });
    let said = kr.say("one");
    assert!(matches!(kr.did(said), Some(Did::No { .. })));
    assert_eq!(kr.all_typed(), "");
}

/// `kr` tells a new instance of every hook that waits. One that was on its way comes twice then.
#[test]
fn a_hook_that_comes_twice_is_one_question() {
    let mut kr = small();
    let event = json!({ "command": "make" });
    // Which of two tasks is first is a matter of luck.
    for _ in 0..20 {
        let hook = kr.hook("May", &event);
        let (id, env) = (hook.clone(), Default::default());
        let again = Hook { id, name: "May".to_owned(), pid: 1, env, since: 0, waits: true };
        kr.event(Told::Hook(again), event.to_string().as_bytes());
        assert_eq!(kr.print_of(&hook), None, "it still waits");
        let ask = kr.asks[0].id.clone();
        kr.answer(&ask, Answer::Allow { always: None });
        assert_eq!(kr.print_of(&hook), Some(&br#"{"allow":true}"#[..]));
    }
}

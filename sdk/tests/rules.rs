// SPDX-License-Identifier: Apache-2.0

//! What `kr` doesn't allow fails a plugin's own tests, and a late word of a person never counts for
//! something else.

use kr_plugin::api::talk::{
    Answer, Ask, AskWhat, Choice, DetailIs, Question, QuestionReply, Said, What,
};
use kr_plugin::api::{
    AtPrompt, Card, Desk, Did, Event as Told, Message, Not, On, Only, Over, Phones, Row, Show,
    Taken, Type, Typed, Wish,
};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::{Duration, Instant, now, sleep};
use kr_plugin::{Event, Plugin, Started, begin, no_calls};
use serde_json::json;
use std::cell::Cell;

const MANIFEST: &str = include_str!("../examples/small/small.toml");

macro_rules! kr {
    ($task:expr) => {
        kr!($task, MANIFEST)
    };
    ($task:expr, $manifest:expr) => {{
        let start = |started| begin($task(started));
        let plugin = Plugin { manifest: $manifest, start, call: no_calls };
        let mut kr = Kr::new(plugin, program("small")).start();
        kr.draw("> ");
        kr
    }};
}

fn permission(detail: &str) -> AskWhat {
    AskWhat::Permission {
        title: "Run a command".to_owned(),
        detail: detail.to_owned(),
        detail_is: DetailIs::Command,
        why: None,
        diff: None,
        always: Vec::new(),
        partly: false,
    }
}

fn ask(id: &str, hook: Option<String>) -> Ask {
    let what = permission("make");
    Ask { id: id.to_owned(), name: None, folder: None, what, files: None, hook }
}

/// Asks, and asks something else when somebody comes to the computer.
async fn changes_its_question(mut started: Started) {
    let mut ticket = started.cx.ask(ask("one", None));
    loop {
        kr_plugin::select! {
            answer = ticket.reply() => return answer.unwrap().taken(),
            event = started.events.next() => match event {
                Some(Event::Desk) if started.cx.desk().keys > 0 => {
                    ticket.show(permission("make install"), None);
                }
                Some(_) => {}
                None => return,
            },
        }
    }
}

const YES: Answer = Answer::Allow { always: None };

#[test]
fn a_yes_to_what_was_asked_before_is_none_to_what_is_asked_now() {
    let mut kr = kr!(changes_its_question);
    let seen = kr.asks[0].clone();
    // The answer was on its way as the question changed.
    let desk = Told::Desk(Desk { keys: 1, ..Desk::default() });
    kr.at_once(vec![desk, Told::Answer { ask: "one".to_owned(), of: 0, answer: YES }]);
    assert!(matches!(&kr.answered[..], [(_, Taken::Refused { over: false, .. })]));
    // This phone has the old one on its screen.
    assert_ne!(kr.asks[0], seen);
    assert!(!kr.answer_to_what_it_saw(&seen, YES));
    kr.answer("one", YES);
    assert!(matches!(&kr.answered[..], [_, (_, Taken::Taken)]));
}

#[test]
fn a_yes_that_nobody_looked_at_yet_is_none_to_the_next_question() {
    async fn task(started: Started) {
        let mut ticket = started.cx.ask(ask("one", None));
        sleep(Duration::from_secs(1)).await;
        ticket.show(permission("make install"), None);
        let answer = ticket.reply().await.unwrap();
        started.cx.line(format!("{:?}", answer.answer));
        answer.taken();
    }
    let mut kr = kr!(task);
    kr.answer("one", YES);
    kr.pass(Duration::from_secs(2));
    assert!(matches!(&kr.answered[..], [(_, Taken::Refused { over: false, .. })]));
    assert_eq!((kr.asks[0].what.clone(), &kr.shows.line), (permission("make install"), &None));
    let no = Answer::Deny { say: None };
    kr.answer("one", no.clone());
    assert_eq!(kr.shows.line, Some(format!("{no:?}")));
    assert!(matches!(&kr.answered[..], [_, (_, Taken::Taken)]));
}

#[test]
fn an_answer_lets_nothing_be_typed_after_a_stop_or_much_later() {
    async fn task(started: Started) {
        for id in ["one", "two"] {
            let mut ticket = started.cx.ask(ask(id, None));
            let answer = ticket.reply().await.unwrap();
            let mut typed = Vec::new();
            for wait in [0, 5, 10] {
                sleep(Duration::from_secs(wait)).await;
                let only = started.cx.screen().only([0]);
                let how = Type { on: answer.on(), only, ..Type::default() };
                typed.push(started.cx.type_if(b"y", how).await);
            }
            started.cx.line(format!("{typed:?}"));
        }
    }
    let all = |last: [Typed; 3]| Some(format!("{last:?}"));
    let mut kr = kr!(task);
    kr.answer("one", YES);
    kr.pass(Duration::from_secs(20));
    assert_eq!(kr.shows.line, all([Typed::Read, Typed::Read, Typed::No { why: Not::Late }]));
    kr.answer("two", YES);
    kr.stop();
    kr.pass(Duration::from_secs(20));
    let stopped = Typed::No { why: Not::Stopped };
    assert_eq!(kr.shows.line, all([Typed::Read, stopped, stopped]));
}

#[test]
fn a_phone_answers_only_with_what_was_offered() {
    let choice = |id: &str| Choice { id: id.into(), name: id.into(), detail: String::new() };
    let question = |id: &str, choices: &[&str], many, free| Question {
        id: id.into(),
        text: "Which one?".into(),
        choices: choices.iter().map(|id| choice(id)).collect(),
        many,
        free,
        secret: false,
    };
    let reply = |question: &str, choices: &[&str], text: Option<&str>| QuestionReply {
        question: question.into(),
        choices: choices.iter().map(|&id| id.into()).collect(),
        text: text.map(str::to_owned),
    };
    let questions = AskWhat::Question {
        questions: vec![
            question("one", &["a", "b"], false, false),
            question("many", &["a", "b"], true, true),
            question("words", &[], false, false),
        ],
    };
    let takes =
        |replies: &[QuestionReply]| questions.takes(&Answer::Replies { replies: replies.to_vec() });
    let (one, words) = (reply("one", &["a"], None), reply("words", &[], Some("x")));
    assert!(takes(&[one.clone(), reply("many", &["a", "b"], Some("c")), words]));
    // One of them may stay without an answer.
    assert!(takes(std::slice::from_ref(&one)) && questions.takes(&Answer::Deny { say: None }));
    for wrong in [
        reply("one", &["c"], None),
        reply("one", &["a", "b"], None),
        reply("one", &[], Some("something else")),
        reply("other", &["a"], None),
    ] {
        assert!(!takes(std::slice::from_ref(&wrong)), "{wrong:?}");
    }
    assert!(!takes(&[one.clone(), one]) && !questions.takes(&YES));
    let mut permission = permission("make");
    let always = |id: &str| Answer::Allow { always: Some(id.into()) };
    assert!(permission.takes(&YES) && !permission.takes(&always("ever")));
    if let AskWhat::Permission { always, .. } = &mut permission {
        always.push(choice("ever"));
    }
    assert!(permission.takes(&always("ever")) && !permission.takes(&always("never")));
    // Nobody says yes to what they can't see whole.
    if let AskWhat::Permission { partly, .. } = &mut permission {
        *partly = true;
    }
    assert!(!permission.takes(&YES) && permission.takes(&Answer::Deny { say: None }));
    assert!(!self::permission("make \u{8}install").takes(&YES));
    let in_terminal = AskWhat::InTerminal { text: "Look".into() };
    assert!(!in_terminal.takes(&YES) && !in_terminal.takes(&Answer::Deny { say: None }));
}

#[test]
fn only_the_first_may_send_a_message() {
    async fn task(started: Started) {
        let said = Said { text: "hello".to_owned(), files: Vec::new() };
        let message = Message { conversation: String::new(), said, send: String::new() };
        started.cx.queue("one", message);
        let (first, second) = (started.cx.sending("one"), started.cx.sending("one"));
        started.cx.line(format!("{:?}", kr_plugin::join!(first, second)));
    }
    assert_eq!(kr!(task).shows.line.as_deref(), Some("(true, false)"));
}

#[test]
fn typing_ends_with_what_it_is_for() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Person { id, wish, done, .. } = event else { continue };
            let cx = started.cx.clone();
            kr_plugin::spawn(async move {
                let press = async |on: On| {
                    let how = Type { on, only: cx.screen().only([0]), ..Type::default() };
                    format!("{:?}", cx.type_if(b"x", how).await)
                };
                let Wish::Run { button, .. } = wish else { return };
                if button == "late" {
                    sleep(Duration::from_secs(41)).await;
                } else if button == "slow" {
                    sleep(Duration::from_secs(5)).await;
                }
                let first = press(On::Person { person: id }).await;
                // It is over with this word, and not a moment later.
                done.send(Did::Done);
                let second = press(On::Person { person: id }).await;
                cx.line(format!("{first} {second}"));
            });
        }
    }
    let no = |why| format!("{:?}", Typed::No { why });
    let mut kr = kr!(task);
    kr.run("now", None);
    kr.pass(Duration::from_secs(2));
    assert_eq!(kr.shows.line, Some(format!("Read {}", no(Not::Late))));
    kr.run("late", None);
    kr.pass(Duration::from_secs(45));
    assert_eq!(kr.shows.line, Some(format!("{0} {0}", no(Not::Late))));
    kr.run("slow", None);
    kr.stop();
    kr.pass(Duration::from_secs(10));
    assert_eq!(kr.shows.line, Some(format!("{0} {0}", no(Not::Stopped))));
    // It never said that it is on that Stop, so the host has pressed the key.
    assert_eq!(kr.all_typed(), "x\x1b");
}

#[test]
fn a_stop_has_one_key() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Person { id, done, .. } = event else { continue };
            // The first one in time, the second one too late.
            sleep(Duration::from_millis(200 * id)).await;
            started.cx.line(format!("{id}: {}", started.cx.on_it(id).await));
            done.send(Did::Done);
        }
    }
    let mut kr = kr!(task);
    let mut stop = || {
        kr.stop();
        kr.pass(Duration::from_secs(2));
        (kr.shows.line.clone().unwrap(), kr.all_typed())
    };
    assert_eq!(stop(), ("1: true".to_owned(), String::new()));
    assert_eq!(stop(), ("2: false".to_owned(), "\x1b".to_owned()));
}

#[test]
fn a_stop_can_come_too_late_for_a_plugin_that_waits_for_nothing() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            if let Event::Person { id, .. } = event {
                started.cx.line(format!("{}", started.cx.on_it(id).await));
            }
        }
    }
    let mut kr = kr!(task);
    let stop = kr.stop_late();
    kr.pass(Duration::from_secs(2));
    assert_eq!(kr.shows.line.as_deref(), Some("false"));
    assert_eq!(kr.all_typed(), "\x1b");
    assert!(matches!(kr.did(stop), Some(Did::Done)));
}

#[test]
fn a_phone_waits_five_seconds_for_a_button() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Person { by, done, .. } = event else { continue };
            started.cx.line(format!("{:?}", by.duration_since(Instant::now())));
            sleep(Duration::from_secs(6)).await;
            done.send(Did::Done);
        }
    }
    let mut kr = kr!(task);
    let button = kr.run("something", None);
    kr.pass(Duration::from_secs(10));
    assert_eq!(kr.shows.line.as_deref(), Some("5s"));
    assert!(matches!(kr.did(button), Some(Did::Unsure { .. })));
}

#[test]
fn the_program_that_is_started_again_answers_for_the_last_one() {
    async fn task(mut started: Started) {
        if let Some(parcel) = started.parcel {
            started.cx.line(parcel.text.clone());
            if parcel.text == "answer" {
                parcel.done.send(Did::Done);
            }
        }
        while let Some(event) = started.events.next().await {
            let Event::Person { id, wish: Wish::Run { button, .. }, .. } = event else { continue };
            let with = AtPrompt { file: Some("b.txt".to_owned()), parcel: button, person: id };
            assert!(started.cx.at_prompt(with).await);
        }
    }
    for (parcel, answers) in [("answer", true), ("drop", false)] {
        let mut kr = kr!(task);
        let wish = kr.run(parcel, None);
        assert!(kr.did(wish).is_none(), "the last one said something");
        assert_eq!(kr.starts_again().as_deref(), Some("b.txt"));
        assert_eq!(kr.shows.line.as_deref(), Some(parcel));
        assert_eq!(matches!(kr.did(wish), Some(Did::Done)), answers);
        assert_eq!(matches!(kr.did(wish), Some(Did::Unsure { .. })), !answers);
    }
}

#[test]
fn what_goes_on_by_itself_is_stopped_again_until_somebody_wants_something() {
    async fn task(started: Started) {
        let (cx, mut screens) = (started.cx.clone(), started.cx.screens());
        while screens.changed().await.is_ok() {
            if cx.screen().row(0) == "works" {
                let how = Type { on: On::Stop, only: cx.screen().only([0]), ..Type::default() };
                cx.type_if(b"\x1b", how).await;
            }
        }
    }
    let mut kr = kr!(task);
    kr.draw("works");
    assert_eq!(kr.all_typed(), "");
    kr.draw("rests");
    kr.stop();
    kr.draw("works");
    assert_eq!(kr.all_typed(), "\x1b");
    kr.draw("rests");
    kr.typed_at_the_desk();
    kr.draw("works");
    assert_eq!(kr.all_typed(), "\x1b");
    kr.stop();
    kr.say("go on");
    kr.draw("rests");
    kr.draw("works");
    assert_eq!(kr.all_typed(), "\x1b");
}

#[test]
#[should_panic(expected = "nobody wanted \"x\" typed")]
fn nothing_is_typed_on_a_plugins_own_account() {
    async fn task(started: Started) {
        sleep(Duration::from_secs(1)).await;
        let only = started.cx.screen().only([0]);
        started.cx.type_if(b"x", Type { only, ..Type::default() }).await;
    }
    kr!(task).pass(Duration::from_secs(2));
}

#[test]
#[should_panic(expected = "without a look at the screen")]
fn nothing_is_typed_without_a_look() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            if let Event::Person { id, .. } = event {
                let on = On::Person { person: id };
                started.cx.type_if(b"\r", Type { on, ..Type::default() }).await;
            }
        }
    }
    kr!(task).run("go", None);
}

#[test]
#[should_panic(expected = "before `sending` was done")]
fn an_enter_waits_until_it_is_kept_that_the_message_goes() {
    async fn task(started: Started) {
        sleep(Duration::from_secs(1)).await;
        let cx = started.cx;
        let said = Said { text: "hi".to_owned(), files: Vec::new() };
        cx.queue("one", Message { conversation: String::new(), said, send: String::new() });
        let (on, only) = (On::Message { item: "one".to_owned() }, cx.screen().only([0]));
        cx.type_if(b"hi\r", Type { on, only, ..Type::default() }).await;
    }
    kr!(task).pass(Duration::from_secs(2));
}

#[test]
#[should_panic(expected = "no person has answered")]
fn a_hook_gets_no_yes_that_nobody_said() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            if let Event::Hook(hook) = event {
                let _ticket = started.cx.ask(ask("one", Some(hook.about.id.clone())));
                let another = started.cx.ask(ask("two", None)).reply().await.unwrap();
                hook.reply.send(&another, json!({ "allow": true })).await;
            }
        }
    }
    let mut kr = kr!(task);
    kr.hook("May", &json!({}));
    kr.answer("two", YES);
}

#[test]
fn words_for_a_hook_are_for_the_question_that_was_answered_and_come_in_time() {
    /// Keeps the first yes, asks something else for the same hook, and then says the first one.
    async fn keeps_it(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Hook(hook) = event else { continue };
            let first = ask("one", Some(hook.about.id.clone()));
            let second = Ask { what: permission("make install"), ..first.clone() };
            let yes = started.cx.ask(first).reply().await.unwrap();
            let no = started.cx.ask(second).reply().await.unwrap();
            let printed = hook.reply.send(&yes, json!({ "allow": true })).await;
            no.printed(printed, "It asks at the computer.");
        }
    }
    let mut kr = kr!(keeps_it);
    let hook = kr.hook("May", &json!({}));
    kr.answer("one", YES);
    kr.answer("one", Answer::Deny { say: None });
    // Without a word, so the program asks by itself.
    assert_eq!(kr.print_of(&hook), Some(&b""[..]));
    assert!(matches!(kr.answered.last(), Some((_, Taken::Refused { .. }))), "{:?}", kr.answered);

    /// By then the phone has said that nobody knows.
    async fn is_slow(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Hook(hook) = event else { continue };
            let mut ticket = started.cx.ask(ask("one", Some(hook.about.id.clone())));
            let yes = ticket.reply().await.unwrap();
            sleep(Duration::from_secs(15)).await;
            assert_eq!(hook.reply.send(&yes, json!({ "allow": true })).await, Some(false));
        }
    }
    let mut kr = kr!(is_slow);
    let hook = kr.hook("May", &json!({}));
    kr.answer("one", YES);
    kr.pass(Duration::from_secs(16));
    assert_eq!(kr.print_of(&hook), Some(&b""[..]));
}

#[test]
fn a_question_goes_on_after_a_restart_with_the_same_hook() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Hook(hook) = event else { continue };
            let mut ticket = started.cx.ask(ask("one", Some(hook.about.id.clone())));
            let answer = ticket.reply().await.unwrap();
            let printed = hook.reply.send(&answer, "yes").await;
            answer.printed(printed, "It has gone on.");
        }
    }
    let mut kr = kr!(task);
    let hook = kr.hook("May", &json!({}));
    let wish = kr.run("something", None);
    kr.restart();
    assert!(matches!(kr.did(wish), Some(Did::No { .. })));
    kr.answer("one", YES);
    assert_eq!(kr.print_of(&hook), Some(br#""yes""#.as_slice()));
    assert!(matches!(&kr.answered[..], [(_, Taken::Taken)]));
}

#[test]
fn a_message_that_nobody_wants_any_more_says_so_if_a_phone_has_seen_it() {
    async fn task(started: Started) {
        for (id, waits) in [("one", 0), ("two", 1)] {
            let said = Said { text: id.to_owned(), files: Vec::new() };
            let message = Message { conversation: String::new(), said, send: String::new() };
            started.cx.queue(id, message);
            sleep(Duration::from_secs(waits)).await;
            started.cx.forget(id, "Taken back at the computer.", false);
        }
    }
    let mut kr = kr!(task);
    kr.pass(Duration::from_secs(2));
    assert!(kr.waits.is_empty());
    assert!(matches!(&kr.items[..], [(id, What::Note { .. })] if id == "two"), "{:?}", kr.items);
}

/// A card that takes the first key which isn't an arrow, on a screen that doesn't change.
async fn shows_a_card(started: Started) {
    sleep(Duration::from_secs(1)).await;
    let card = Card {
        picture: started.cx.screen().picture(),
        rows: vec![0],
        says: vec!["Send it now?".to_owned()],
        text: "Send it now?".to_owned(),
        keys: ["1", "2", "up"].map(str::to_owned).to_vec(),
        types: [("2".to_owned(), vec!["down".to_owned(), "enter".to_owned()])].into(),
        only_back: false,
        page: None,
    };
    started.cx.card(Some(card));
}

#[test]
fn a_key_of_a_card_can_stand_for_others() {
    let mut kr = kr!(shows_a_card);
    kr.pass(Duration::from_secs(2));
    kr.press("up");
    kr.press("2");
    assert_eq!(kr.all_typed(), "\x1b[A\x1b[B\r");
}

#[test]
#[should_panic(expected = "1 would answer it once more")]
fn a_card_takes_one_answer() {
    let mut kr = kr!(shows_a_card);
    kr.pass(Duration::from_secs(2));
    kr.press("2");
    kr.press("1");
}

#[test]
fn words_end_where_a_dialog_opens() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Person { id, .. } = event else { continue };
            let only = Only { rows: [(0, ">".to_owned())].into(), ..Only::default() };
            let (on, unless) = (On::Person { person: id }, vec!["Really?".to_owned()]);
            let how = Type { on, words: true, only, unless, ..Type::default() };
            // No letter is cut in two.
            let typed = started.cx.type_if("a\u{20ac}".repeat(100).as_bytes(), how).await;
            assert_eq!(typed, Typed::Part { read: 256 });
            started.cx.line("told");
        }
    }
    let plugin =
        Plugin { manifest: MANIFEST, start: |started| begin(task(started)), call: no_calls };
    let kr = Kr::new(plugin, program("small")).on_type(|screen, _| {
        let row = Row { text: "Really?".to_owned(), ..Row::default() };
        screen.rows.insert(1, row);
    });
    let mut kr = kr.start();
    kr.draw("> ");
    kr.say("anything");
    assert_eq!(kr.shows.line.as_deref(), Some("told"));
    assert_eq!(kr.all_typed(), "a\u{20ac}".repeat(64));
}

#[test]
fn a_question_that_the_next_instance_does_not_ask_goes_away() {
    thread_local!(static LIVES: Cell<u64> = const { Cell::new(0) });
    async fn task(mut started: Started) {
        LIVES.set(LIVES.get() + 1);
        // The second instance takes its time, and the third one never asks.
        sleep(Duration::from_secs([0, 5, 60][LIVES.get() as usize - 1])).await;
        let mut ticket = started.cx.ask(ask("one", None));
        started.cx.line("asks");
        if ticket.reply().await.is_some() {
            started.cx.line("answered");
        }
        let _ticket = started.cx.ask(ask("two", None));
        while started.events.next().await.is_some() {}
    }
    let mut kr = kr!(task);
    kr.restart();
    kr.pass(Duration::from_secs(1));
    // It can only be told once somebody asks again.
    kr.answer("one", YES);
    assert_eq!(kr.shows.line.as_deref(), Some("asks"));
    kr.pass(Duration::from_secs(5));
    assert_eq!(kr.shows.line.as_deref(), Some("answered"));

    kr.restart();
    kr.pass(Duration::from_secs(9));
    assert_eq!(kr.asks.len(), 1);
    kr.pass(Duration::from_secs(2));
    assert!(kr.asks.is_empty());
    assert!(matches!(kr.unasked.last(), Some((id, Over::Gone)) if id == "two"));
}

#[test]
fn a_message_of_another_process_is_not_ours() {
    async fn task(mut started: Started) {
        let said = Said { text: "hi".to_owned(), files: Vec::new() };
        let message = Message { conversation: String::new(), said, send: String::new() };
        started.cx.queue("one", message);
        while let Some(event) = started.events.next().await {
            if let Event::Waits = event {
                let sent = started.cx.sending("one").await;
                started.cx.line(format!("{} {sent}", started.cx.waiting("one").is_some()));
            }
        }
    }
    let mut kr = kr!(task);
    kr.taken_elsewhere("one");
    assert_eq!(kr.shows.line.as_deref(), Some("false false"));
}

#[test]
fn a_loop_that_misses_the_end_does_not_spin() {
    async fn task(mut started: Started) {
        for turn in 0.. {
            assert!(turn < 100, "it goes round without a rest");
            let _ = started.events.next().await;
        }
    }
    let mut kr = kr!(task);
    kr.end();
}

/// The manifest of these tests with this in the place of that.
fn manifest(old: &str, new: &str) -> &'static str {
    assert!(MANIFEST.contains(old), "{old} isn't in it");
    MANIFEST.replacen(old, new, 1).leak()
}

async fn nothing(_: Started) {}

#[test]
#[should_panic(expected = "without `interface = 1`")]
fn code_never_runs_when_the_manifest_says_nothing_of_it() {
    kr!(nothing, manifest("interface = 1", ""));
}

#[test]
#[should_panic(expected = "`types = true`")]
fn typing_needs_a_word_in_the_manifest() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            let Event::Person { id, .. } = event else { continue };
            let (on, only) = (On::Person { person: id }, started.cx.screen().only([0]));
            started.cx.type_if(b"y", Type { on, only, ..Type::default() }).await;
        }
    }
    let mut kr = kr!(task, manifest("types = true", ""));
    kr.say("yes");
}

#[test]
fn the_screen_comes_only_to_a_plugin_that_asks_for_it() {
    async fn task(started: Started) {
        let mut screens = started.cx.screens();
        while screens.changed().await.is_ok() {
            started.cx.line(started.cx.screen().row(0));
        }
    }
    assert_eq!(kr!(task).shows.line.as_deref(), Some(">"));
    assert_eq!(kr!(task, manifest("events = true", "")).shows.line, None);
}

#[test]
fn only_what_the_manifest_names_can_be_read() {
    async fn task(started: Started) {
        let mut said = Vec::new();
        for path in ["/home/me/.small/book", "/work/a", "/work/../etc/passwd", "/home/me/.ssh/id"] {
            said.push(match kr_plugin::fs::read(path, 100).await {
                Ok(bytes) => String::from_utf8(bytes).unwrap(),
                Err(failed) => format!("{:?}", failed.error),
            });
        }
        started.cx.line(said.join(" "));
    }
    let start = |started| begin(task(started));
    let mut kr = Kr::new(Plugin { manifest: MANIFEST, start, call: no_calls }, program("small"));
    for path in ["/home/me/.small/book", "/work/a", "/etc/passwd", "/home/me/.ssh/id"] {
        kr = kr.file(path, "yes");
    }
    let kr = kr.start();
    assert_eq!(kr.shows.line.as_deref(), Some("yes yes NotAllowed NotAllowed"));
    assert_eq!(kr.refused, ["/work/../etc/passwd", "/home/me/.ssh/id"]);
}

#[test]
fn words_wait_for_a_program_that_is_slow_to_start() {
    async fn task(mut started: Started) {
        while let Some(event) = started.events.next().await {
            match event {
                Event::Person { done, .. } => done.send(Did::Done),
                Event::Desk if started.cx.desk().keys > 0 => {
                    started.cx.show(Show { ready: Some(true), ..Show::default() });
                }
                _ => {}
            }
        }
    }
    let slow = manifest("agent = true", "agent = true\nslow = true");
    let mut kr = kr!(task, slow);
    let (words, button) = (kr.say("hello"), kr.run("model", None));
    kr.pass(Duration::from_secs(1));
    assert!(kr.did(words).is_none());
    assert!(matches!(kr.did(button), Some(Did::Done)));
    kr.typed_at_the_desk();
    assert!(matches!(kr.did(words), Some(Did::Done)));
    // It never says so.
    let mut kr = kr!(task, slow);
    let words = kr.say("hello");
    kr.pass(Duration::from_secs(21));
    assert!(matches!(kr.did(words), Some(Did::No { .. })));
}

async fn has_words_for_the_person(started: Started) {
    let before = now() - 700_000;
    started.cx.notify("old", "The tests are running", Some(before));
    started.cx.notify("new", "The tests are done", Some(now()));
    // The program's log says it once more.
    started.cx.notify("new", "The tests are done", None);
    let _ = started.cx.phones().changed().await;
    started.cx.notify("later", "All is well", None);
    started.cx.notify_only("Two of three are done", now());
}

#[test]
fn words_for_the_person_ring_once_and_only_while_they_are_new() {
    let mut kr = kr!(has_words_for_the_person);
    assert_eq!(kr.notified, ["The tests are done"]);
    assert_eq!(kr.items.len(), 2);
    kr.restart();
    kr.phones(Phones { look: true, ..Phones::default() });
    assert_eq!(kr.notified, ["The tests are done", "All is well", "Two of three are done"]);
    assert_eq!(kr.items.len(), 3);
}

#[test]
fn an_older_kr_only_shows_the_words() {
    let start = |started| begin(has_words_for_the_person(started));
    let mut kr = Kr::new(Plugin { manifest: MANIFEST, start, call: no_calls }, program("small"));
    kr.can.clear();
    let mut kr = kr.start();
    kr.phones(Phones { look: true, ..Phones::default() });
    assert!(kr.notified.is_empty());
    assert_eq!(kr.items.len(), 3);
    let shown = kr.item("new");
    assert!(matches!(shown, Some(What::Wrote { text, .. }) if text == "The tests are done"));
}

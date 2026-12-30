// SPDX-License-Identifier: Apache-2.0

//! The one in the terminal, from its start to its end.

mod server;

use kr_plugin::api::stand_in::{Act, Happened, Side};
use kr_plugin::api::{Event, OWN_FILES};
use kr_plugin::testing::{Kr, stand_in};
use kr_plugin::time::Duration;
use serde_json::{Value, json};
use server::{Shared, URL};

fn typed(server: &Shared, args: &[&str]) -> Kr {
    let answers = server.clone();
    let kr = Kr::in_place(kr_opencode::plugin(), stand_in("opencode", args));
    let kr = kr.on_http(move |http, body| answers.borrow_mut().answer(http, body));
    kr.on_run(|_, _| (b"1.19.6\n".to_vec(), 0)).start()
}

/// The last server says where it is.
fn listens(kr: &mut Kr) {
    kr.message(Side::Server, &json!({ "url": "http://127.0.0.1:4000/" }));
}

/// With its screen on, and what that was started with.
fn drawn(server: &Shared, args: &[&str]) -> (Kr, Vec<String>) {
    let mut kr = typed(server, args);
    listens(&mut kr);
    let words = draws(&kr).pop().expect("a screen");
    (kr, words)
}

fn draws(kr: &Kr) -> Vec<Vec<String>> {
    let words = kr.acts.iter().filter_map(|(act, _)| match act {
        Act::Draw { args, .. } => Some(args.clone()),
        _ => None,
    });
    words.collect()
}

fn serves(kr: &Kr) -> usize {
    kr.acts.iter().filter(|(act, _)| matches!(act, Act::Serve { .. })).count()
}

fn told(kr: &Kr) -> Vec<Value> {
    let lines = kr.acts.iter().filter(|(act, _)| matches!(act, Act::Tell));
    lines.map(|(_, line)| serde_json::from_slice(line).expect("a line of JSON")).collect()
}

/// A request comes through. `ours`: from the main process.
fn asks(kr: &mut Kr, head: u64, request: &str, ours: bool) {
    let (method, path) = request.split_once(' ').unwrap();
    let headers = if ours { vec![("x-kalareach".to_owned(), "1".to_owned())] } else { Vec::new() };
    let (method, path) = (method.to_owned(), path.to_owned());
    kr.happened(Happened::Head { head, method, path, headers }, &[]);
}

fn last(kr: &Kr) -> &Act {
    &kr.acts.last().expect("it did something").0
}

#[test]
fn a_screen_starts_on_a_server_of_its_own_and_leaves_nothing() {
    let server = server::new();
    let (mut kr, words) = drawn(&server, &["--auto"]);
    assert_eq!(words, ["--auto", "--server", URL]);
    let changes = kr.acts.iter().find_map(|(act, _)| match act {
        Act::Proxy { target, change, .. } => Some((target.clone(), change.clone())),
        _ => None,
    });
    let (target, change) = changes.expect("a way to the server");
    assert_eq!(target, "http://127.0.0.1:4000");
    kr.main_joins();
    let hello = told(&kr).pop().unwrap();
    // The main process gets the word that only the proxy knows, not the server's own.
    assert_eq!((&hello["url"], &hello["password"]), (&json!(URL), &json!(change[0].0)));

    asks(&mut kr, 1, "GET /api/event", false);
    let said: Vec<_> = kr.acts.iter().map(|(act, _)| act).rev().take(2).collect();
    assert!(matches!(said[..], [Act::Let { head: 1, .. }, Act::Later { text: None, .. }]));

    // Work waits until the conversation has our instruction.
    asks(&mut kr, 2, "POST /api/session/ses_1/prompt", false);
    let entry = "/api/experimental/session/ses_1/instructions/entries/kalareach";
    assert_eq!(server.borrow_mut().take(&format!("PUT {entry}")).len(), 1);
    assert!(matches!(last(&kr), Act::Let { head: 2, pass: true }));
    assert_eq!(told(&kr).pop().unwrap(), json!({ "kind": "screen", "session": "ses_1" }));
    let kept = |kr: &Kr| kr.files.keys().filter(|path| path.contains("/plugin-files/")).count();
    assert_eq!(kept(&kr), 1);
    // The main process's own requests say nothing about the screen.
    asks(&mut kr, 3, "POST /api/session/ses_2/prompt", true);
    assert_eq!(told(&kr).pop().unwrap()["session"], "ses_1");

    kr.side_ends(Side::Screen, 0);
    assert_eq!(told(&kr).pop().unwrap(), json!({ "kind": "left" }));
    assert_eq!(server.borrow_mut().take(&format!("DELETE {entry}")).len(), 1);
    assert_eq!(kept(&kr), 0);
    assert!(matches!(last(&kr), Act::Leave { code: 0, text: None }));
}

#[test]
fn an_instruction_that_cannot_be_noted_is_not_given() {
    let server = server::new();
    let (mut kr, _) = drawn(&server, &[]);
    // Its folder takes no more, as after an uninstall or on a full disk.
    let folder = "/home/me/.kalareach/plugin-files/this";
    let others = (0..OWN_FILES).map(|one| (format!("{folder}/{one}"), Vec::new()));
    kr.files.extend(others);
    asks(&mut kr, 1, "POST /api/session/ses_1/prompt", false);
    let entry = "/api/experimental/session/ses_1/instructions/entries/kalareach";
    assert!(server.borrow_mut().take(&format!("PUT {entry}")).is_empty());
    assert!(matches!(last(&kr), Act::Let { head: 1, pass: true }), "the person's words go on");

    // The next words bring it once there is room.
    kr.files.remove(&format!("{folder}/0"));
    asks(&mut kr, 2, "POST /api/session/ses_1/prompt", false);
    assert_eq!(server.borrow_mut().take(&format!("PUT {entry}")).len(), 1);
}

#[test]
fn no_words_go_to_an_opencode_that_ends() {
    let (mut kr, _) = drawn(&server::new(), &[]);
    kr.main_joins();
    asks(&mut kr, 1, "POST /api/session/ses_1/prompt", false);
    // Somebody quits, and in the same moment a phone says something and looks at something.
    let head = |head: u64, method: &str, path: &str| {
        let (method, path) = (method.to_owned(), path.to_owned());
        let headers = vec![("x-kalareach".to_owned(), "1".to_owned())];
        Event::StandIn(Happened::Head { head, method, path, headers })
    };
    kr.at_once(vec![
        Event::StandIn(Happened::Signal { code: 143, gone: false }),
        head(2, "POST", "/api/session/ses_1/prompt"),
        head(3, "GET", "/api/session/ses_1"),
    ]);
    let lets = |number| {
        kr.acts.iter().find_map(|(act, _)| match act {
            Act::Let { head, pass } if *head == number => Some(*pass),
            _ => None,
        })
    };
    assert_eq!((lets(2), lets(3)), (Some(false), Some(true)));
}

#[test]
fn a_phone_picks_another_conversation_and_the_screen_shows_it() {
    let (mut kr, _) = drawn(&server::new(), &["--model", "a/b", "--prompt", "hi"]);
    kr.main_joins();
    kr.happened(Happened::Told, br#"{"kind":"show","session":"ses_2"}"#);
    assert_eq!(
        draws(&kr).pop().unwrap(),
        ["--model", "a/b", "--session", "ses_2", "--server", URL]
    );
    assert_eq!(told(&kr).pop().unwrap(), json!({ "kind": "screen", "session": "ses_2" }));
    kr.happened(Happened::Told, br#"{"kind":"quit"}"#);
    assert!(matches!(last(&kr), Act::Leave { code: 0, .. }));
}

#[test]
fn a_server_that_ends_is_started_again_a_few_times() {
    let (mut kr, _) = drawn(&server::new(), &[]);
    asks(&mut kr, 1, "GET /api/event", false);
    for time in 2..5 {
        kr.side_ends(Side::Server, 139);
        assert_eq!(serves(&kr), time);
        listens(&mut kr);
        assert!(matches!(last(&kr), Act::Proxy { .. }));
    }
    kr.side_ends(Side::Server, 139);
    assert_eq!((serves(&kr), draws(&kr).len()), (4, 1));
    assert!(matches!(last(&kr), Act::Leave { code: 1, text: Some(_) }));
}

#[test]
fn whatever_it_does_not_know_runs_plainly() {
    let plain = |kr: &Kr| matches!(last(kr), Act::Plain);
    assert!(plain(&typed(&server::new(), &["run", "hello"])));
    // Another version, which a phone hears of.
    let server = server::new();
    server.borrow_mut().has.insert("/api/info".to_owned(), json!({ "version": "3.0.0" }));
    let mut kr = typed(&server, &[]);
    kr.main_joins();
    listens(&mut kr);
    assert!(plain(&kr));
    assert_eq!(told(&kr).pop().unwrap()["kind"], "plain");
    // One without a server at all.
    let mut kr = typed(&server::new(), &[]);
    kr.side_ends(Side::Server, 1);
    kr.pass(Duration::from_secs(3));
    assert!(plain(&kr));
    // A screen that only the plain one can draw.
    let (mut kr, _) = drawn(&server::new(), &[]);
    kr.side_ends(Side::Screen, 1);
    assert!(plain(&kr));
}

#[test]
fn it_runs_plainly_only_while_nothing_can_have_been_said() {
    // The first screen may have said "hi" already when a phone picks another conversation.
    let (mut kr, _) = drawn(&server::new(), &["--prompt", "hi"]);
    kr.main_joins();
    asks(&mut kr, 1, "GET /api/event", false);
    kr.happened(Happened::Told, br#"{"kind":"show","session":"ses_2"}"#);
    kr.side_ends(Side::Screen, 1);
    assert!(matches!(last(&kr), Act::Leave { code: 1, .. }));
    // Nor for somebody who pressed Ctrl+C before that.
    let server = server::new();
    server.borrow_mut().has.insert("/api/info".to_owned(), json!({ "version": "3.0.0" }));
    let mut kr = typed(&server, &[]);
    listens(&mut kr);
    kr.happened(Happened::Signal { code: 130, gone: false }, &[]);
    assert!(matches!(last(&kr), Act::Leave { code: 130, .. }));
}

#[test]
fn a_slow_start_can_be_left() {
    let mut kr = typed(&server::new(), &[]);
    kr.main_joins();
    kr.pass(Duration::from_secs(3));
    assert_eq!(told(&kr).pop().unwrap(), json!({ "kind": "starting" }));
    assert!(kr.acts.iter().any(|(act, _)| matches!(act, Act::Say { .. })));
    kr.happened(Happened::Signal { code: 130, gone: false }, &[]);
    assert!(matches!(last(&kr), Act::Leave { code: 130, .. }));
    assert!(draws(&kr).is_empty());
}

#[test]
fn it_goes_when_kr_does() {
    let leaves = |mut kr: Kr| {
        kr.end();
        assert!(matches!(last(&kr), Act::Leave { code: 0, .. }));
    };
    leaves(drawn(&server::new(), &[]).0);
    leaves(typed(&server::new(), &[]));
}

#[test]
fn plain_opencode_would_go_on_without_the_words_that_were_said() {
    let (mut kr, _) = drawn(&server::new(), &["--model", "a/b", "--prompt", "hi"]);
    let goes_on = |kr: &Kr| {
        kr.acts.iter().rev().find_map(|(act, _)| match act {
            Act::Later { args, .. } => args.clone(),
            _ => None,
        })
    };
    assert_eq!(goes_on(&kr), None, "until then it gets the words as they are");
    // The first words may be under way, and no conversation is known.
    asks(&mut kr, 1, "GET /api/event", false);
    assert_eq!(goes_on(&kr).unwrap(), ["--model", "a/b"]);
    asks(&mut kr, 2, "POST /api/session/ses_1/prompt", false);
    assert_eq!(goes_on(&kr).unwrap(), ["--model", "a/b", "--session", "ses_1"]);
}

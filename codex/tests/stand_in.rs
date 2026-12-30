// SPDX-License-Identifier: Apache-2.0

//! `kr codex` from its start to its end. The test is the host with the screen, the server and the
//! main process.

use kr_codex::plugin;
use kr_plugin::stand_in::{Act, Frames, Happened, Side};
use kr_plugin::testing::{Kr, stand_in};
use kr_plugin::time::Duration;
use serde_json::{Value, json};

const SCREEN: &str = "unix:///home/me/.kalareach/run/codex/1.screen";

fn codex(args: &[&str]) -> Kr {
    Kr::in_place(plugin(), stand_in("codex", args)).start()
}

/// What it has asked for since the last time.
fn acts(kr: &mut Kr) -> Vec<(Act, Vec<u8>)> {
    std::mem::take(&mut kr.acts)
}

/// What it sent to this side, with the connection.
fn sent(acts: &[(Act, Vec<u8>)], side: Side) -> Vec<(Option<u64>, Value)> {
    let of = |(act, tail): &(Act, Vec<u8>)| match act {
        Act::Send { to, conn } if *to == side => {
            Some((*conn, serde_json::from_slice(tail).unwrap()))
        }
        _ => None,
    };
    acts.iter().filter_map(of).collect()
}

/// The arguments of the screens that it started.
fn drawn(acts: &[(Act, Vec<u8>)]) -> Vec<String> {
    let of = |(act, _): &(Act, Vec<u8>)| match act {
        Act::Draw { args, .. } => Some(args.join(" ")),
        _ => None,
    };
    acts.iter().filter_map(of).collect()
}

/// The one message that it passed on, as `(to, conn, id)`.
fn passed(acts: &[(Act, Vec<u8>)], number: u64) -> Vec<(Side, Option<u64>, Option<String>)> {
    let of = |(act, _): &(Act, Vec<u8>)| match act {
        Act::Pass { message, to, conn, id, .. } if *message == number => {
            Some((*to, *conn, id.clone()))
        }
        _ => None,
    };
    acts.iter().filter_map(of).collect()
}

fn connected(kr: &mut Kr, conn: u64) {
    kr.happened(Happened::Connected { conn, pid: 7 }, &[]);
}

fn ended(kr: &mut Kr, side: Side, code: i32) {
    kr.happened(Happened::Ended { side, code }, &[]);
}

/// With its server there and its screen started and connected as 1.
fn running(args: &[&str]) -> Kr {
    let mut kr = codex(args);
    let knock = sent(&acts(&mut kr), Side::Server).remove(0).1;
    kr.message(Side::Server, &json!({ "id": knock["id"], "error": {} }));
    connected(&mut kr, 1);
    kr
}

/// The screen asks and the server answers, until a conversation is open.
fn opens(kr: &mut Kr, conversation: &str) {
    acts(kr);
    kr.message(Side::Screen, &json!({ "id": "s", "method": "thread/start", "params": {} }));
    let read = sent(&acts(kr), Side::Server).remove(0).1;
    assert_eq!(read["method"], "config/read");
    kr.message(Side::Server, &json!({ "id": read["id"], "result": { "config": {} } }));
    let start = sent(&acts(kr), Side::Server).remove(0).1;
    assert_eq!(start["method"], "thread/start");
    assert_eq!(start["params"]["config"]["features.default_mode_request_user_input"], true);
    let thread = json!({ "thread": { "id": conversation, "name": null }, "model": "m" });
    let reply = kr.message(Side::Server, &json!({ "id": start["id"], "result": thread }));
    let acts = acts(kr);
    // The host hears first that there is no way back to the plain program.
    let at = |is: fn(&Act) -> bool| acts.iter().position(|(act, _)| is(act)).unwrap();
    assert!(at(|act| matches!(act, Act::Later { .. })) < at(|act| matches!(act, Act::Pass { .. })));
    assert_eq!(passed(&acts, reply)[0], (Side::Screen, Some(1), Some("\"s\"".to_owned())));
}

fn turn(kr: &mut Kr, conversation: &str) {
    let params = json!({ "threadId": conversation, "turn": { "id": "t1" } });
    kr.message(Side::Server, &json!({ "method": "turn/started", "params": params }));
}

#[test]
fn starts_the_server_and_then_the_screen() {
    let mut kr = codex(&["-c", "a=1", "fix it"]);
    let first = acts(&mut kr);
    assert!(matches!(first[0].0, Act::Go));
    assert!(matches!(first[1].0, Act::Listen { frames: Frames::WebSocket }));
    let Act::Serve { args, frames: Frames::Lines, .. } = &first[2].0 else { panic!("{first:?}") };
    assert_eq!(args.join(" "), "app-server -c a=1");
    assert!(drawn(&first).is_empty());
    let knock = &sent(&first, Side::Server)[0].1;
    kr.message(Side::Server, &json!({ "id": knock["id"], "error": {} }));
    let line = format!("--remote {SCREEN} -C /work -c a=1 fix it");
    assert_eq!(drawn(&acts(&mut kr)), [line]);
}

#[test]
fn leaves_alone_what_has_no_screen() {
    let mut kr = codex(&["exec", "fix it"]);
    assert!(matches!(acts(&mut kr)[..], [(Act::Plain, _)]));
}

#[test]
fn an_old_conversation_keeps_its_folder_and_the_setting_decides() {
    let kr = Kr::in_place(plugin(), stand_in("codex", &["resume", "abc"]));
    let config = "[tui]\nresume_cwd = \"current\"\n";
    let mut kr = kr.file("/home/me/.codex/config.toml", config).start();
    let knock = sent(&acts(&mut kr), Side::Server).remove(0).1;
    kr.message(Side::Server, &json!({ "id": knock["id"], "error": {} }));
    assert_eq!(drawn(&acts(&mut kr)), [format!("--remote {SCREEN} -C /work resume abc")]);

    let mut kr = running(&["resume", "abc"]);
    assert_eq!(drawn(&acts(&mut kr)), [format!("--remote {SCREEN} resume abc")]);
    let params = json!({ "threadId": "abc", "cwd": "/work" });
    kr.message(Side::Screen, &json!({ "id": 1, "method": "thread/resume", "params": params }));
    let read = sent(&acts(&mut kr), Side::Server).remove(0).1;
    assert_eq!(
        (&read["method"], &read["params"]["threadId"]),
        (&json!("thread/read"), &json!("abc"))
    );
    let saved = json!({ "thread": { "cwd": "/elsewhere" } });
    kr.message(Side::Server, &json!({ "id": read["id"], "result": saved }));
    let read = sent(&acts(&mut kr), Side::Server).remove(0).1;
    assert_eq!(read["params"]["cwd"], "/elsewhere");
    kr.message(Side::Server, &json!({ "id": read["id"], "result": { "config": {} } }));
    let resume = sent(&acts(&mut kr), Side::Server).remove(0).1;
    assert_eq!(resume["method"], "thread/resume");
    assert_eq!(resume["params"].get("cwd"), None);
}

#[test]
fn a_late_reply_is_only_for_the_screen_that_asked() {
    let mut kr = running(&[]);
    kr.message(Side::Screen, &json!({ "id": 2, "method": "model/list", "params": {} }));
    let ours = acts(&mut kr).into_iter().find_map(|(act, _)| match act {
        Act::Pass { to: Side::Server, id, .. } => id,
        _ => None,
    });
    connected(&mut kr, 2);
    let id: Value = serde_json::from_str(&ours.unwrap()).unwrap();
    let late = kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    assert_eq!(passed(&acts(&mut kr), late), [(Side::Screen, Some(1), Some("2".to_owned()))]);
}

#[test]
fn a_second_screen_gets_the_first_answer_to_initialize() {
    let mut kr = running(&[]);
    acts(&mut kr);
    let hello = json!({ "id": "initialize", "method": "initialize", "params": {} });
    kr.message(Side::Screen, &hello);
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": { "userAgent": "x" } }));
    acts(&mut kr);
    connected(&mut kr, 2);
    kr.message(Side::Screen, &hello);
    let answer = json!({ "id": "initialize", "result": { "userAgent": "x" } });
    let acts = acts(&mut kr);
    assert_eq!(sent(&acts, Side::Screen), [(Some(2), answer)]);
    assert!(sent(&acts, Side::Server).is_empty());
}

#[test]
fn a_screen_that_ends_before_a_conversation_gives_way_to_plain_codex() {
    let mut kr = running(&[]);
    acts(&mut kr);
    ended(&mut kr, Side::Screen, 2);
    assert!(matches!(acts(&mut kr)[..], [(Act::Plain, _)]));

    let mut kr = running(&[]);
    opens(&mut kr, "abc");
    ended(&mut kr, Side::Screen, 2);
    assert!(matches!(acts(&mut kr)[..], [(Act::Leave { code: 2, text: None }, _)]));
}

#[test]
fn says_how_to_go_on_once_there_is_something_to_go_on_with() {
    let mut kr = running(&[]);
    opens(&mut kr, "abc");
    turn(&mut kr, "abc");
    ended(&mut kr, Side::Screen, 0);
    let Some((Act::Leave { code: 0, text: Some(text) }, _)) = acts(&mut kr).pop() else { panic!() };
    assert_eq!(text, "To go on with this conversation later, run: codex resume abc");
}

#[test]
fn goes_back_when_another_conversation_does_not_open() {
    let mut kr = running(&["-m", "gpt", "hello"]);
    opens(&mut kr, "abc");
    turn(&mut kr, "abc");
    kr.happened(Happened::Joined { conn: 9 }, &[]);
    acts(&mut kr);
    kr.happened(Happened::Told, br#"{"kind":"restart","resume":"other"}"#);
    let line = format!("--remote {SCREEN} -m gpt resume other");
    assert_eq!(drawn(&acts(&mut kr)), [line]);
    ended(&mut kr, Side::Screen, 1);
    assert_eq!(drawn(&acts(&mut kr)), [format!("--remote {SCREEN} -m gpt resume abc")]);
}

#[test]
fn a_slow_server_is_let_go_and_plain_codex_runs() {
    let mut kr = codex(&[]);
    acts(&mut kr);
    kr.pass(Duration::from_secs(3));
    assert!(matches!(&acts(&mut kr)[..], [(Act::Say { text }, _)] if text == "Starting Codex ..."));
    kr.pass(Duration::from_secs(8));
    assert!(matches!(acts(&mut kr)[..], [(Act::EndServer { leave: true }, _), (Act::Plain, _)]));
}

#[test]
fn a_server_that_breaks_takes_the_screen_with_it() {
    let mut kr = running(&[]);
    opens(&mut kr, "abc");
    turn(&mut kr, "abc");
    acts(&mut kr);
    ended(&mut kr, Side::Server, 101);
    let acts = acts(&mut kr);
    let [(Act::EndScreen, _), (Act::Leave { code: 1, text: Some(text) }, _)] = &acts[..] else {
        panic!("{acts:?}")
    };
    assert!(text.ends_with("codex resume abc"));
}

#[test]
fn the_main_process_gets_a_hello_all_that_follows_and_its_own_replies() {
    let mut kr = running(&[]);
    kr.message(Side::Screen, &json!({ "id": 1, "method": "initialize", "params": {} }));
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    kr.happened(Happened::Joined { conn: 9 }, &[]);
    assert!(acts(&mut kr).is_empty(), "nothing before Codex has said what it is");
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    kr.message(Side::Screen, &json!({ "method": "initialized" }));
    let (conn, hello) = sent(&acts(&mut kr), Side::Main).remove(0);
    assert_eq!((conn, &hello["kind"], &hello["quits"]), (Some(9), &json!("hello"), &json!(true)));

    // A question of the server's reaches both, and the first answer counts.
    let method = "item/commandExecution/requestApproval";
    let asks = kr.message(Side::Server, &json!({ "id": 5, "method": method, "params": {} }));
    let to: Vec<Side> = passed(&acts(&mut kr), asks).into_iter().map(|(to, ..)| to).collect();
    assert_eq!(to, [Side::Screen, Side::Main]);
    let answer = json!({ "kind": "answer", "id": 5, "result": { "decision": "accept" } });
    kr.happened(Happened::Told, answer.to_string().as_bytes());
    let answered = sent(&acts(&mut kr), Side::Server);
    assert_eq!(answered, [(None, json!({ "id": 5, "result": { "decision": "accept" } }))]);
    kr.message(Side::Screen, &json!({ "id": 5, "result": { "decision": "decline" } }));
    assert!(acts(&mut kr).is_empty());

    let call = json!({ "id": "a", "method": "model/list", "params": {} });
    let call = json!({ "kind": "call", "message": call });
    kr.happened(Happened::Told, call.to_string().as_bytes());
    let ours = sent(&acts(&mut kr), Side::Server).remove(0).1;
    let reply = kr.message(Side::Server, &json!({ "id": ours["id"], "result": {} }));
    assert_eq!(passed(&acts(&mut kr), reply), [(Side::Main, Some(9), Some("\"a\"".to_owned()))]);
}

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

/// With its server there and its screen started and connected. Gives that connection too.
fn running(args: &[&str]) -> (Kr, u64) {
    let mut kr = codex(args);
    let knock = sent(&acts(&mut kr), Side::Server).remove(0).1;
    kr.message(Side::Server, &json!({ "id": knock["id"], "error": {} }));
    let screen = kr.screen_connects();
    (kr, screen)
}

/// The screen asks and the server answers, until a conversation is open.
fn opens(kr: &mut Kr, screen: u64, conversation: &str) {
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
    assert_eq!(passed(&acts, reply)[0], (Side::Screen, Some(screen), Some("\"s\"".to_owned())));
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
    let kr = kr.config("CODEX_HOME", "/home/me/.codex");
    let config = "[tui]\nresume_cwd = \"current\"\n";
    let mut kr = kr.file("/home/me/.codex/config.toml", config).start();
    let knock = sent(&acts(&mut kr), Side::Server).remove(0).1;
    kr.message(Side::Server, &json!({ "id": knock["id"], "error": {} }));
    assert_eq!(drawn(&acts(&mut kr)), [format!("--remote {SCREEN} -C /work resume abc")]);

    let (mut kr, _) = running(&["resume", "abc"]);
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
    let (mut kr, _) = running(&[]);
    kr.message(Side::Screen, &json!({ "id": 2, "method": "model/list", "params": {} }));
    let ours = acts(&mut kr).into_iter().find_map(|(act, _)| match act {
        Act::Pass { to: Side::Server, id, .. } => id,
        _ => None,
    });
    kr.screen_connects();
    let id: Value = serde_json::from_str(&ours.unwrap()).unwrap();
    let late = kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    assert!(passed(&acts(&mut kr), late).is_empty(), "the new screen has a request 2 of its own");
}

#[test]
fn a_second_screen_gets_the_first_answer_to_initialize() {
    let (mut kr, _) = running(&[]);
    acts(&mut kr);
    let hello = json!({ "id": "initialize", "method": "initialize", "params": {} });
    kr.message(Side::Screen, &hello);
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": { "userAgent": "x" } }));
    acts(&mut kr);
    let second = kr.screen_connects();
    kr.message(Side::Screen, &hello);
    let answer = json!({ "id": "initialize", "result": { "userAgent": "x" } });
    let acts = acts(&mut kr);
    assert_eq!(sent(&acts, Side::Screen), [(Some(second), answer)]);
    assert!(sent(&acts, Side::Server).is_empty());
}

#[test]
fn a_screen_that_ends_before_a_conversation_gives_way_to_plain_codex() {
    let (mut kr, _) = running(&[]);
    acts(&mut kr);
    kr.side_ends(Side::Screen, 2);
    assert!(matches!(acts(&mut kr)[..], [(Act::Plain, _)]));

    let (mut kr, screen) = running(&[]);
    opens(&mut kr, screen, "abc");
    kr.side_ends(Side::Screen, 2);
    assert!(matches!(acts(&mut kr)[..], [(Act::Leave { code: 2, text: None }, _)]));
}

#[test]
fn says_how_to_go_on_once_there_is_something_to_go_on_with() {
    let (mut kr, screen) = running(&[]);
    opens(&mut kr, screen, "abc");
    turn(&mut kr, "abc");
    kr.side_ends(Side::Screen, 0);
    let Some((Act::Leave { code: 0, text: Some(text) }, _)) = acts(&mut kr).pop() else { panic!() };
    assert_eq!(text, "To go on with this conversation later, run: codex resume abc");
}

#[test]
fn goes_back_when_another_conversation_does_not_open() {
    let (mut kr, screen) = running(&["-m", "gpt", "hello"]);
    opens(&mut kr, screen, "abc");
    turn(&mut kr, "abc");
    kr.main_joins();
    acts(&mut kr);
    kr.happened(Happened::Told, br#"{"kind":"restart","resume":"other"}"#);
    let line = format!("--remote {SCREEN} -m gpt resume other");
    assert_eq!(drawn(&acts(&mut kr)), [line]);
    kr.side_ends(Side::Screen, 1);
    assert_eq!(drawn(&acts(&mut kr)), [format!("--remote {SCREEN} -m gpt resume abc")]);
}

#[test]
fn a_main_process_that_comes_during_a_switch_hears_of_no_conversation() {
    let (mut kr, screen) = running(&[]);
    kr.message(Side::Screen, &json!({ "id": 1, "method": "initialize", "params": {} }));
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    opens(&mut kr, screen, "a");
    let mut hears = |restart: Option<&str>| {
        if let Some(restart) = restart {
            kr.happened(Happened::Told, restart.as_bytes());
        }
        acts(&mut kr);
        kr.main_joins();
        sent(&acts(&mut kr), Side::Main).remove(0).1["thread"]["id"].clone()
    };
    assert_eq!(hears(None), "a");
    // The same one again, as after a plan.
    assert_eq!(hears(Some(r#"{"kind":"restart","resume":"a"}"#)), "a");
    assert_eq!(hears(Some(r#"{"kind":"restart","resume":"b"}"#)), Value::Null);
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
    let (mut kr, screen) = running(&[]);
    opens(&mut kr, screen, "abc");
    turn(&mut kr, "abc");
    acts(&mut kr);
    kr.side_ends(Side::Server, 101);
    let acts = acts(&mut kr);
    let [(Act::EndScreen, _), (Act::Leave { code: 1, text: Some(text) }, _)] = &acts[..] else {
        panic!("{acts:?}")
    };
    assert!(text.ends_with("codex resume abc"));
}

#[test]
fn the_main_process_gets_a_hello_all_that_follows_and_its_own_replies() {
    let (mut kr, _) = running(&[]);
    kr.message(Side::Screen, &json!({ "id": 1, "method": "initialize", "params": {} }));
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    let main = kr.main_joins();
    assert!(acts(&mut kr).is_empty(), "nothing before Codex has said what it is");
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    kr.message(Side::Screen, &json!({ "method": "initialized" }));
    let (conn, hello) = sent(&acts(&mut kr), Side::Main).remove(0);
    assert_eq!(
        (conn, &hello["kind"], &hello["quits"]),
        (Some(main), &json!("hello"), &json!(true))
    );

    // A question of the server's reaches both, and the first answer counts.
    let method = "item/commandExecution/requestApproval";
    let asks = kr.message(Side::Server, &json!({ "id": 5, "method": method, "params": {} }));
    let to: Vec<Side> = passed(&acts(&mut kr), asks).into_iter().map(|(to, ..)| to).collect();
    assert_eq!(to, [Side::Screen, Side::Main]);
    let answer = json!({ "kind": "answer", "id": 5, "result": { "decision": "accept" } });
    kr.happened(Happened::Told, answer.to_string().as_bytes());
    let answered = sent(&acts(&mut kr), Side::Server);
    assert_eq!(answered, [(None, json!({ "id": 5, "result": { "decision": "accept" } }))]);
    let late = json!({ "id": 5, "result": { "decision": "decline" } });
    kr.message(Side::Screen, &late);
    assert!(acts(&mut kr).is_empty());
    let params = json!({ "threadId": "th", "requestId": 5 });
    kr.message(Side::Server, &json!({ "method": "serverRequest/resolved", "params": params }));
    acts(&mut kr);
    kr.message(Side::Screen, &late);
    assert!(acts(&mut kr).is_empty(), "nor once the server is done with it");

    let call = json!({ "id": "a", "method": "model/list", "params": {} });
    let call = json!({ "kind": "call", "message": call });
    kr.happened(Happened::Told, call.to_string().as_bytes());
    let ours = sent(&acts(&mut kr), Side::Server).remove(0).1;
    let reply = kr.message(Side::Server, &json!({ "id": ours["id"], "result": {} }));
    assert_eq!(passed(&acts(&mut kr), reply), [(Side::Main, Some(main), Some("\"a\"".to_owned()))]);
}

#[test]
fn a_late_reply_to_a_screen_that_is_gone_opens_nothing() {
    let (mut kr, screen) = running(&[]);
    kr.main_joins();
    opens(&mut kr, screen, "first");
    let resume = json!({ "id": 5, "method": "thread/resume", "params": { "threadId": "late" } });
    kr.message(Side::Screen, &resume);
    let read = sent(&acts(&mut kr), Side::Server).remove(0).1;
    let restart = json!({ "kind": "restart", "resume": "second" });
    kr.happened(Happened::Told, restart.to_string().as_bytes());
    acts(&mut kr);
    kr.message(Side::Server, &json!({ "id": read["id"], "result": { "thread": {} } }));
    assert!(sent(&acts(&mut kr), Side::Server).is_empty(), "nobody asks for that one now");
}

#[test]
fn plain_codex_never_says_the_words_a_second_time() {
    // The server has the words, though no conversation of the screen's was seen to open.
    let (mut kr, _) = running(&["fix it"]);
    acts(&mut kr);
    kr.message(Side::Screen, &json!({ "id": 1, "method": "turn/start", "params": {} }));
    let first = acts(&mut kr);
    let later =
        matches!(&first[0].0, Act::Later { text: None, args: Some(args) } if args.is_empty());
    assert!(later, "{first:?}");
    kr.side_ends(Side::Server, 1);
    let last = acts(&mut kr);
    assert!(last.iter().any(|(act, _)| matches!(act, Act::Leave { code: 1, .. })));
    assert!(!last.iter().any(|(act, _)| matches!(act, Act::Plain)));
}

/// The words with which plain Codex would go on.
fn goes_on(acts: &[(Act, Vec<u8>)]) -> Option<String> {
    let of = |(act, _): &(Act, Vec<u8>)| match act {
        Act::Later { args, .. } => args.as_ref().map(|args| args.join(" ")),
        _ => None,
    };
    acts.iter().rev().find_map(of)
}

#[test]
fn plain_codex_would_go_on_with_what_the_conversation_may_do_now() {
    let (mut kr, screen) = running(&["-m", "m", "-s", "read-only", "fix it"]);
    opens(&mut kr, screen, "th-1");
    kr.message(Side::Screen, &json!({ "id": 2, "method": "turn/start", "params": {} }));
    // Until the conversation has begun there is nothing to resume, and no words are said again.
    let begun = json!({ "threadId": "th-1", "turn": { "id": "t-1" } });
    kr.message(Side::Server, &json!({ "method": "turn/started", "params": begun }));
    assert_eq!(goes_on(&acts(&mut kr)).as_deref(), Some("-m m resume th-1"));
    let settings = |policy: &str, sandbox: &str, by: &str| {
        json!({ "threadId": "th-1", "threadSettings": { "approvalPolicy": policy,
            "sandboxPolicy": { "type": sandbox }, "approvalsReviewer": by } })
    };
    let method = "thread/settings/updated";
    for (policy, sandbox, by, words) in [
        ("on-request", "readOnly", "user", "-a on-request -s read-only"),
        ("on-request", "workspaceWrite", "auto_review", "-a on-request -s workspace-write"),
        ("never", "dangerFullAccess", "user", "-a never -s danger-full-access"),
    ] {
        kr.message(
            Side::Server,
            &json!({ "method": method, "params": settings(policy, sandbox, by) }),
        );
        let whole = format!("-m m {words} -c approvals_reviewer=\"{by}\" resume th-1");
        assert_eq!(goes_on(&acts(&mut kr)), Some(whole));
    }
    // None of the four, which Codex has saved with the conversation.
    kr.message(
        Side::Server,
        &json!({ "method": method, "params": settings("untrusted", "readOnly", "user") }),
    );
    assert_eq!(goes_on(&acts(&mut kr)).as_deref(), Some("-m m resume th-1"));
}

#[test]
fn plain_codex_takes_over_where_the_server_broke_before_any_words() {
    let (mut kr, _) = running(&["fix it"]);
    acts(&mut kr);
    kr.side_ends(Side::Server, 1);
    let last = acts(&mut kr);
    assert!(matches!(last[..], [(Act::EndScreen, _), (Act::Plain, _)]), "{last:?}");
}

/// Codex asks for a yes to a command that is so long that only its beginning gets here.
fn asks_for_a_long_one(kr: &mut Kr) {
    let method = "item/commandExecution/requestApproval";
    let params = json!({ "threadId": "th-1", "command": "cat <<E" });
    let preview = json!({ "id": 9, "method": method, "params": params });
    let happened = Happened::Message {
        from: Side::Server,
        of: 1,
        message: 77,
        id: Some("9".to_owned()),
        method: Some(method.to_owned()),
        size: 300_000,
        short: true,
    };
    kr.happened(happened, preview.to_string().as_bytes());
}

#[test]
fn a_main_process_that_joins_again_gets_a_long_request_whole() {
    let (mut kr, _) = running(&[]);
    asks_for_a_long_one(&mut kr);
    kr.message(Side::Screen, &json!({ "id": 1, "method": "initialize", "params": {} }));
    let Some((Act::Pass { id: Some(id), .. }, _)) = acts(&mut kr).pop() else { panic!() };
    let id: Value = serde_json::from_str(&id).unwrap();
    kr.message(Side::Server, &json!({ "id": id, "result": {} }));
    kr.main_joins();
    let all = acts(&mut kr);
    let hello = sent(&all, Side::Main).remove(0).1;
    assert_eq!(hello["pending"], json!([{ "id": 9 }]), "it waits, and comes by itself");
    assert_eq!(passed(&all, 77)[0].0, Side::Main);

    // Once `kr` has let go of it, nothing goes there that looks as if it could be allowed, also to a
    // main process that is older than this.
    kr.forgets(77);
    kr.main_joins();
    let left = sent(&acts(&mut kr), Side::Main);
    let [(_, hello), (_, left)] = &left[..] else { panic!("{left:?}") };
    assert_eq!(hello["pending"], json!([{ "id": 9 }]));
    let (method, question) =
        (&left["message"]["method"], &left["message"]["params"]["questions"][0]);
    assert_eq!((&left["message"]["id"], method), (&json!(9), &json!("item/tool/requestUserInput")));
    assert_eq!(question["id"], "mcp_tool_call_approval");
    assert!(!left.to_string().contains("cat <<E"), "{left}");
}

#[test]
fn a_long_request_never_opens_a_conversation_in_the_wrong_folder() {
    for (saved, opens) in [("/elsewhere", false), ("/work", true)] {
        let (mut kr, screen) = running(&["resume", "abc"]);
        let params = json!({ "threadId": "abc", "cwd": "/work" });
        let resume = json!({ "id": 1, "method": "thread/resume", "params": params });
        let happened = Happened::Message {
            from: Side::Screen,
            of: screen,
            message: 77,
            id: Some("1".to_owned()),
            method: Some("thread/resume".to_owned()),
            size: 300_000,
            short: true,
        };
        kr.happened(happened, resume.to_string().as_bytes());
        let read = sent(&acts(&mut kr), Side::Server).remove(0).1;
        let thread = json!({ "thread": { "cwd": saved } });
        kr.message(Side::Server, &json!({ "id": read["id"], "result": thread }));
        let read = sent(&acts(&mut kr), Side::Server).remove(0).1;
        kr.message(Side::Server, &json!({ "id": read["id"], "result": { "config": {} } }));
        let last = acts(&mut kr);
        assert_eq!(!passed(&last, 77).is_empty(), opens);
        assert_eq!(sent(&last, Side::Screen).is_empty(), opens, "{last:?}");
    }
}

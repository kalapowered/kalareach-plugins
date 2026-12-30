// SPDX-License-Identifier: Apache-2.0

//! What a plugin gets from `kr` besides the session: streams, HTTP, its program once more, files, the
//! stand-in. Each test is a plugin of its own that writes into its folder what came of it.

use kr_plugin::api::stand_in::{Act, Frames, Happened, Side};
use kr_plugin::api::{Error, Http, OWN_FILES, Role, Run, Want};
use kr_plugin::http::Response;
use kr_plugin::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use kr_plugin::task::AbortOnDropHandle;
use kr_plugin::testing::{self, Kr, program};
use kr_plugin::time::{Duration, sleep, timeout};
use kr_plugin::{
    Event, Plugin, Started, begin, file_ref, fs, http, no_calls, process, spawn, stand_in, text,
};
use std::future::Future;

/// What the plugin has to say to the test.
async fn says(words: impl AsRef<str>) {
    fs::write("said", words.as_ref().as_bytes()).await.unwrap();
}

fn said(kr: &Kr) -> &str {
    kr.own("said").map_or("", |words| std::str::from_utf8(words).unwrap())
}

const MANIFEST: &str = r#"
    version = 2
    interface = 1
    name = "Small"
    [program]
    commands = ["small"]
    [stand_in]
    command = "small"
    [allow]
    run = [["--version"]]
    http = true
"#;

fn plugin(start: fn(Started)) -> Plugin {
    Plugin { manifest: MANIFEST, start, call: no_calls }
}

fn kr(start: fn(Started)) -> Kr {
    Kr::new(plugin(start), program("small"))
}

macro_rules! plugin {
    ($task:expr) => {
        kr(|started| begin(run($task, started)))
    };
}

async fn run<F: Future<Output = ()>>(task: fn(Started) -> F, started: Started) {
    task(started).await;
}

const FAST: Duration = Duration::from_millis(100);

#[test]
fn the_line_to_a_stand_in_goes_both_ways() {
    async fn task(_: Started) {
        let mut line = process::join().await.unwrap();
        line.send(b"hello\n").await.unwrap();
        let (reads, mut writes) = kr_plugin::io::split(line);
        let mut lines = BufReader::new(reads).lines();
        let mut all = Vec::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            writes.write_all(format!("got {line}\n").as_bytes()).await.unwrap();
            writes.flush().await.unwrap();
            all.push(line);
        }
        says(all.join("|")).await;
    }
    let mut kr = plugin!(task).start();
    kr.stand_in_says("one\ntw");
    kr.stand_in_says("o\nthree\n");
    assert_eq!(said(&kr), "");
    kr.stand_in_leaves();
    assert_eq!(said(&kr), "one|two|three");
    assert_eq!(kr.told.concat(), b"hello\ngot one\ngot two\ngot three\n");
}

#[test]
fn giving_up_a_read_loses_nothing() {
    async fn task(_: Started) {
        let mut line = process::join().await.unwrap();
        let mut all = Vec::new();
        while all.len() < 3 {
            if let Ok(Ok(Some(line))) = timeout(FAST, line.line()).await {
                all.push(String::from_utf8(line).unwrap());
            }
        }
        says(all.join("|")).await;
        // All that is there, also what came with the last line, and then nothing, at once.
        let (_, rest) = line.lines_now().await.unwrap().unwrap();
        let (_, none) = line.lines_now().await.unwrap().unwrap();
        says(format!("{:?} {none:?}", String::from_utf8(rest).unwrap())).await;
    }
    let mut kr = plugin!(task).start();
    kr.pass(FAST / 2);
    kr.stand_in_says("one\n");
    kr.pass(5 * FAST);
    kr.stand_in_says("two\r\n\nfour\nfi");
    kr.pass(FAST);
    assert_eq!(said(&kr), r#""four\n" []"#);
}

#[test]
fn a_line_whose_beginning_was_read_another_way_comes_whole() {
    async fn task(_: Started) {
        let mut line = process::join().await.unwrap();
        let mut byte = [0];
        line.read_exact(&mut byte).await.unwrap();
        let one = line.line().await.unwrap().unwrap();
        line.read_exact(&mut byte).await.unwrap();
        let (_, two) = line.lines().await.unwrap().unwrap();
        let three = line.line().await.unwrap().unwrap();
        assert!(line.line().await.unwrap().is_none());
        says(String::from_utf8([one, two, three].join(&b'|')).unwrap()).await;
    }
    let mut kr = plugin!(task).start();
    kr.stand_in_says("abc");
    kr.stand_in_says("d\nefg");
    kr.stand_in_says("h\ni");
    kr.stand_in_says("j");
    kr.stand_in_leaves();
    assert_eq!(said(&kr), "bcd|fgh\n|ij");
}

#[test]
fn a_last_line_whose_beginning_was_read_another_way_comes_too() {
    async fn task(_: Started) {
        let mut line = process::join().await.unwrap();
        line.read_exact(&mut [0]).await.unwrap();
        let last = line.line().await.unwrap().unwrap();
        assert!(line.line().await.unwrap().is_none());
        says(String::from_utf8(last).unwrap()).await;
    }
    let mut kr = plugin!(task).start();
    kr.stand_in_says("last");
    kr.stand_in_leaves();
    assert_eq!(said(&kr), "ast");
}

#[test]
fn a_server_answers_or_goes_on_or_is_not_there() {
    async fn task(_: Started) {
        let to = |url: String| Http { method: "GET".into(), url, ..Http::default() };
        let get = |path: &str| to(format!("http://127.0.0.1:4242{path}"));
        for url in ["/one", "https://127.0.0.1/", "http://localhost.example/"] {
            let refused = http::send(to(url.to_owned()), &[]).await.unwrap_err();
            assert_eq!(refused.error, Error::NotAllowed, "{url}");
        }
        let answer = http::send(get("/one"), b"body").await.unwrap();
        assert_eq!((answer.status, answer.good(), &answer.body[..]), (201, true, &b"body"[..]));
        let failed = http::send(get("/none"), &[]).await.unwrap_err();
        assert_eq!(failed.error, Error::NotSent);
        let (status, mut events) = http::stream(get("/events"), &[]).await.unwrap();
        assert_eq!(status, 200);
        assert_eq!(events.send(b"more").await.unwrap_err().error, Error::NotAllowed);
        let mut all = String::new();
        while let Some(line) = events.line().await.unwrap() {
            all.push_str(&String::from_utf8(line).unwrap());
            says(&all).await;
        }
    }
    let mut kr = plugin!(task)
        .on_http(|http, body| {
            let (status, body) = match http.url.strip_prefix("http://127.0.0.1:4242")? {
                "/one" => (201, body.to_vec()),
                "/events" => (200, b"data: 1\n".to_vec()),
                _ => return None,
            };
            Some(Response { status, headers: Vec::new(), body })
        })
        .start();
    assert_eq!(said(&kr), "data: 1");
    kr.server_says("data: 2\ndata: 3\n");
    assert_eq!(said(&kr), "data: 1data: 2data: 3");
}

#[test]
fn its_program_runs_once_more() {
    async fn task(_: Started) {
        let run = Run { args: vec!["--version".into()], ..Run::default() };
        let refused = process::output(run.clone(), b"").await.unwrap_err();
        assert_eq!(refused.error, Error::NotAllowed, "without a folder");
        let run = Run { folder: "/work".into(), ..run };
        let output = process::output(run, b"in").await.unwrap();
        assert!(!output.good());
        let words = String::from_utf8(output.bytes).unwrap();
        says(format!("{words} {:?}", output.exit)).await;
        let run = Run { args: vec!["--version".into()], folder: fs::own(""), ..Run::default() };
        assert_eq!(process::output(run, b"").await.unwrap_err().error, Error::NotAllowed);
    }
    let kr = plugin!(task)
        .on_run(|run, input| {
            assert_eq!(run.args, ["--version"]);
            ([b"1.2 ", input].concat(), 3)
        })
        .start();
    assert_eq!(said(&kr), "1.2 in Some(3)");
}

#[test]
fn files_are_read_looked_at_and_listed() {
    async fn task(_: Started) {
        assert_eq!(fs::read_to_string("/work/a.txt", 100).await.unwrap(), "one\ntwo\nthree\n");
        let failed = fs::read("/work/a.txt", 3).await.unwrap_err();
        assert_eq!(failed.error, Error::TooLarge);
        assert_eq!(fs::read("/work/none", 100).await.unwrap_err().error, Error::NotFound);
        assert!(fs::exists("/work").await && !fs::exists("/work/none").await);
        let names = fs::list("/work").await.unwrap().into_iter().map(|file| file.name);
        assert_eq!(fs::line_before("/work/a.txt", 14, 2).await.unwrap(), 4);
        let mut follow = fs::Follow::new("/work/a.txt").from(4).open().await.unwrap();
        let lines = follow.next().await.unwrap().unwrap();
        let places: Vec<_> = lines.lines().map(|(at, _)| at).collect();
        assert_eq!(places, [4, 8]);
        assert!(follow.now().await.unwrap().is_empty());
        says(names.collect::<Vec<_>>().join(" ")).await;
        // The file is another one now.
        let lines = follow.next().await.unwrap().unwrap();
        assert!(lines.again);
        fs::remove("said").await.unwrap();
    }
    let mut kr =
        plugin!(task).file("/work/a.txt", "one\ntwo\nthree\n").file("/work/b/c", "").start();
    assert_eq!(said(&kr), "a.txt b");
    kr.files.insert("/work/a.txt".into(), b"new\n".to_vec());
    kr.pass(FAST);
    assert_eq!(kr.own("said"), None);
}

#[test]
fn what_is_long_comes_in_pieces_and_whole() {
    async fn task(_: Started) {
        let all = fs::read("/work/long", 1 << 20).await.unwrap();
        let mut follow = fs::Follow::new("/work/long").open().await.unwrap();
        let batches = follow.now().await.unwrap();
        assert!(batches.len() > 1);
        let mut end = 0;
        for (at, line) in batches.iter().flat_map(|batch| batch.lines()) {
            assert_eq!((at, line), (end, &all[end as usize..][..line.len()]));
            end += line.len() as u64 + 1;
        }
        assert_eq!(end, all.len() as u64);
        says("all").await;
    }
    let line = |length: usize| "x".repeat(length) + "\n";
    let long = [100, 3000, 3000, 9000, 1].map(line).concat();
    let kr = plugin!(task).file("/work/long", long).start();
    assert_eq!(said(&kr), "all");
}

#[test]
fn what_nobody_waits_for_any_more_is_given_up() {
    async fn task(started: Started) {
        let reads = spawn(async {
            let mut line = process::join().await.unwrap();
            let mut bytes = [0; 8];
            let _ = line.read(&mut bytes).await;
        });
        let reads = AbortOnDropHandle::new(reads);
        sleep(FAST).await;
        drop(reads);
        sleep(FAST).await;
        drop(started);
    }
    let mut kr = plugin!(task).start();
    kr.pass(3 * FAST);
    let last = kr.wants.last();
    assert!(matches!(last, Some(Want::Close { .. })), "{last:?}");
}

#[test]
fn a_stand_in_passes_on_what_its_sides_say() {
    async fn task(mut started: Started) {
        let Role::StandIn(stand_in) = &started.start.role else { panic!("it is in the terminal") };
        stand_in::act(Act::Go, &[]).await.unwrap();
        let (args, set, unset) = (stand_in.args.clone(), [].into(), Vec::new());
        stand_in::act(Act::Serve { args, set, unset, frames: Frames::Lines }, &[]).await.unwrap();
        while let Some(event) = started.events.next().await {
            let Event::StandIn(Happened::Message { from, message, id, method, .. }, _) = event
            else {
                continue;
            };
            let to = if from == Side::Server { Side::Screen } else { Side::Server };
            stand_in::tell(Act::Pass { message, to, conn: None, id, around: None }, &[]);
            stand_in::tell(Act::Tell, method.unwrap_or_default().as_bytes());
        }
    }
    let plugin = plugin(|started| begin(task(started)));
    let mut kr = Kr::in_place(plugin, testing::stand_in("small", &["serve"])).start();
    kr.screen_connects();
    let hello = kr.message(Side::Screen, &serde_json::json!({ "id": 1, "method": "hello" }));
    let [(Act::Go, _), (Act::Serve { args, .. }, _), pass, tell] = &kr.acts[..] else {
        panic!("{:?}", kr.acts)
    };
    assert_eq!(args, &["serve"]);
    assert!(matches!(&pass.0, Act::Pass { message, to: Side::Server, id: Some(id), .. }
        if *message == hello && id == "1"));
    assert_eq!(tell.1, b"hello");
}

#[test]
fn what_a_plugin_keeps_is_there_after_a_restart() {
    async fn task(started: Started) {
        let kept = fs::read_to_string(&fs::own("not-now"), 100).await;
        says(format!("{:?}", kept.ok())).await;
        fs::write("not-now", b"yes").await.unwrap();
        for name in ["../not-now", "con.txt"] {
            assert_eq!(fs::write(name, b"yes").await.unwrap_err().error, Error::NotAllowed);
        }
        let cx = &started.cx;
        cx.keep("small", Some("value"));
        assert_eq!(cx.kept("small").await.as_deref(), Some("value"));
        cx.keep("small", None);
        assert_eq!(cx.kept("small").await, None);
        // The two that are there and these are as many as there may be.
        for one in 2..OWN_FILES {
            fs::write(&one.to_string(), b"").await.unwrap();
        }
        assert_eq!(fs::write("more", b"").await.unwrap_err().error, Error::TooLarge);
        fs::write("not-now", b"yes").await.unwrap();
        for one in 2..OWN_FILES {
            fs::remove(&one.to_string()).await.unwrap();
        }
    }
    let mut kr = plugin!(task).start();
    assert_eq!(said(&kr), "None");
    kr.restart();
    assert_eq!(said(&kr), r#"Some("yes")"#);
}

#[test]
fn a_late_reply_never_reaches_the_next_server() {
    async fn task(_: Started) {
        let (set, unset) = (Default::default(), Vec::new());
        let serve = Act::Serve { args: Vec::new(), set, unset, frames: Frames::Lines };
        let first = stand_in::act(serve.clone(), &[]).await.unwrap();
        let second = stand_in::act(serve, &[]).await.unwrap();
        let mut sent = Vec::new();
        for server in [first, second] {
            let act = Act::Send { to: Side::Server, conn: Some(server) };
            sent.push(stand_in::act(act, b"{}").await.is_ok());
        }
        says(format!("{sent:?}")).await;
    }
    let plugin = plugin(|started| begin(task(started)));
    let kr = Kr::in_place(plugin, testing::stand_in("small", &[])).start();
    assert_eq!(said(&kr), "[false, true]");
}

#[test]
fn a_late_reply_never_reaches_the_next_screen() {
    async fn task(mut started: Started) {
        let (mut screens, mut gone) = (Vec::new(), false);
        while let Some(event) = started.events.next().await {
            let Event::StandIn(happened, _) = event else { continue };
            match happened {
                Happened::Connected { conn, .. } => screens.push(conn),
                Happened::Disconnected => gone = true,
                Happened::Told => {
                    for conn in &screens {
                        let to = Side::Screen;
                        let sent = stand_in::act(Act::Send { to, conn: Some(*conn) }, b"{}").await;
                        assert_eq!(sent.is_ok(), !gone && conn == screens.last().unwrap());
                        says(format!("{:?}", sent.map(|_| ()).map_err(|failed| failed.error)))
                            .await;
                    }
                }
                _ => {}
            }
        }
    }
    let plugin = plugin(|started| begin(task(started)));
    let mut kr = Kr::in_place(plugin, testing::stand_in("small", &[])).start();
    let first = kr.screen_connects();
    let second = kr.screen_connects();
    assert_ne!(first, second);
    kr.happened(Happened::Told, b"go");
    assert!(matches!(&kr.acts[..], [(Act::Send { conn: Some(conn), .. }, _)] if *conn == second));
    assert_eq!(said(&kr), "Ok(())");
    kr.happened(Happened::Disconnected, &[]);
    kr.happened(Happened::Told, b"go");
    assert_eq!(said(&kr), "Err(Gone)");
}

#[test]
fn each_file_takes_its_own_name_in_the_text() {
    let _kr = kr(|_| {}).start();
    let put = |words: &str, names: &[&str]| {
        let files: Vec<_> = names.iter().map(|name| file_ref(format!("/f/{name}"))).collect();
        text::with_files(words, &files, |file| file.path.clone())
    };
    let brackets = "cat [photo[1].jpg] [1]";
    assert_eq!(put(brackets, &["photo[1].jpg", "1"]), "cat /f/photo[1].jpg /f/1");
    assert_eq!(put("diff [a.txt] [a.txt]", &["a.txt", "a-2.txt"]), "diff /f/a.txt /f/a-2.txt");
    assert_eq!(put("[a.txt] [a.txt] [x]", &["a.txt"]), "/f/a.txt /f/a.txt [x]");
}

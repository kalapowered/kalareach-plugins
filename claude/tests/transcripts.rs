// SPDX-License-Identifier: Apache-2.0

//! The conversation and the state, from the hooks, the transcript and the screen of a real Claude
//! Code.

mod support;

use kr_plugin::api::talk::{RunState, SessionState, What};
use kr_plugin::api::{Did, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::{Duration, now};
use serde_json::{Value, json};
use support::Scene;

/// When the time of a test begins: with the year 2026.
const BEGAN: u64 = 1_767_225_600_000;

fn is_working(scene: &Scene) -> bool {
    matches!(scene.kr.shows.state, Some(SessionState::Working { .. }))
}

fn has_finished(scene: &Scene) -> bool {
    matches!(scene.kr.shows.state, Some(SessionState::Finished { failed: false, .. }))
}

fn line(scene: &Scene) -> &str {
    scene.kr.shows.line.as_deref().unwrap_or_default()
}

/// Everything that Claude wrote, in one piece.
fn wrote(scene: &Scene) -> String {
    let wrote = scene.kr.items.iter().filter_map(|(_, what)| match what {
        What::Wrote { text, .. } => Some(text.as_str()),
        _ => None,
    });
    wrote.collect::<Vec<_>>().join("\n--\n")
}

#[test]
fn answers_and_tools_stand_in_their_order_and_once() {
    let mut scene = Scene::open("answers");
    scene.to("ready");
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    scene.kr.say(
        "Read tides.py. Then explain it in two short paragraphs, a list of two points and one short \
         code block in Python.",
    );
    scene.until_hook("PreToolUse");
    assert!(is_working(&scene));
    assert!(!line(&scene).is_empty());
    scene.to("answered");
    assert!(has_finished(&scene));
    assert_eq!(scene.in_short(), ["me", "ran", "ran", "claude"]);
    assert!(wrote(&scene).contains("```python"));
    assert!(line(&scene).starts_with("tides.py is a small module"), "{}", line(&scene));

    scene.kr.say(
        "Run exactly this shell command, once and in the foreground, and nothing else: ls -la . If \
         it is refused, stop and say so. Then answer with one word.",
    );
    scene.to("answered");
    let ran = scene.kr.items.iter().rev().find_map(|(_, what)| match what {
        What::Ran(ran) => Some(ran.clone()),
        _ => None,
    });
    let ran = ran.expect("a command");
    assert_eq!(ran.detail, "ls -la .");
    assert!(ran.output.contains("tides.py"));

    let two = "Two lines from me:\nfirst, count the functions in tides.py.\nsecond, answer with the \
               number only.";
    scene.kr.say(two);
    scene.to("answered");
    let words = ["me", "ran", "ran", "claude", "me", "ran", "claude", "me", "claude"];
    assert_eq!(scene.in_short(), words);
    let said = scene.kr.items.iter().rev().find_map(|(_, what)| match what {
        What::Said(said) => Some(said.text.clone()),
        _ => None,
    });
    assert_eq!(said.as_deref(), Some(two));
    scene.finish();
}

#[test]
fn a_conversation_that_comes_back_from_the_background_is_there_once() {
    let mut scene = Scene::open("background");
    scene.to("says: Say apple.");
    scene.kr.say("Say apple.");
    scene.to("the list");
    assert!(scene.in_short().last().is_some_and(|last| last.contains("list of conversations")));
    scene.to("opened again");
    scene.kr.say("Say pear.");
    scene.to("answered");
    // It has another file now, with a copy of all that was said before.
    let here: Vec<_> =
        scene.in_short().into_iter().filter(|one| !one.starts_with("note")).collect();
    assert_eq!(here, ["me", "claude", "me", "claude"]);
    assert!(has_finished(&scene));
    scene.finish();
}

#[test]
fn a_conversation_that_is_opened_again_has_its_old_messages() {
    let mut scene = Scene::open("started_again");
    scene.to("says: Say apple.");
    scene.kr.say("Say apple.");
    scene.to("answered");
    // What a restart of the computer would open, unless the person leaves it.
    let opens = scene.kr.reopens.clone().expect("something to open");
    assert_eq!(opens.args[0], "--resume");
    assert_eq!(opens.folder, "/home/me/rec/started_again");
    assert!(scene.finish().reopens.is_none());

    let mut scene = Scene::open("started_again_2");
    scene.to("says: Say pear.");
    assert_eq!(scene.in_short(), ["me", "claude"]);
    scene.kr.say("Say pear.");
    scene.to("answered");
    assert_eq!(scene.in_short(), ["me", "claude", "me", "claude"]);
    scene.finish();
}

#[test]
fn a_message_that_a_hook_refuses_is_sent_once_and_leaves_no_words() {
    let mut scene = Scene::open("blocked");
    scene.to("refused");
    let first = scene.kr.say("Tell me a secret.");
    // Claude Code puts it back into its prompt, and the next one mustn't be added to it.
    scene.to("the next one");
    assert!(matches!(scene.kr.did(first), Some(Did::Done)), "{:?}", scene.kr.did(first));
    assert_eq!(scene.kr.shows.state, Some(SessionState::Idle));
    assert!(scene.in_short()[0].contains("No secrets here"));
    scene.kr.say("Say hello.");
    scene.to("answered");
    assert_eq!(scene.in_short()[1..], ["me", "claude"]);
    scene.finish();
}

#[test]
fn a_server_that_does_not_answer_is_named_while_it_tries_again() {
    let mut scene = Scene::open("no_connection");
    scene.to("no server answers");
    scene.kr.say("Say hello.");
    scene.to("tries again");
    assert!(is_working(&scene));
    assert_eq!(line(&scene), "Connection refused. Claude Code tries again.");
    let stop = scene.kr.stop();
    scene.to("stopped");
    assert!(matches!(scene.kr.did(stop), Some(Did::Done)), "{:?}", scene.kr.did(stop));
    assert_eq!(line(&scene), "");
    assert!(!is_working(&scene));
    scene.finish();
}

#[test]
fn what_is_typed_at_the_desk_is_in_the_conversation() {
    let mut scene = Scene::open("long_name");
    scene.to("the name stands in the rule");
    scene.to("answered");
    assert_eq!(scene.in_short(), ["me", "claude"]);
    assert!(has_finished(&scene));
    scene.finish();
}

#[test]
fn another_claude_code_below_this_one_is_not_this_conversation() {
    let mut scene = Scene::open("nested");
    scene.to("one below");
    scene.kr.say(
        "Run exactly this shell command in the foreground, once: PATH=$HOME/.local/bin:$PATH claude \
         -p --model haiku 'Say pear.' . Then say what it printed, in one word.",
    );
    scene.to("done");
    assert_eq!(scene.in_short(), ["me", "ran", "claude"]);
    assert!(has_finished(&scene));
    scene.finish();
}

#[test]
fn a_plugin_that_starts_again_goes_on_where_it_was() {
    let mut scene = Scene::open("answers");
    scene.to("ready");
    scene.kr.say(
        "Read tides.py. Then explain it in two short paragraphs, a list of two points and one short \
         code block in Python.",
    );
    scene.until_hook("PostToolUse");
    scene.kr.restart();
    scene.kr.pass(Duration::from_millis(500));
    assert!(is_working(&scene));
    scene.to("answered");
    assert!(has_finished(&scene));
    assert_eq!(scene.in_short(), ["me", "ran", "ran", "claude"]);
}

#[test]
fn an_error_of_the_server_ends_the_turn_and_stands_there_once() {
    let mut scene = Scene::open("no_answer");
    scene.to("the server says no");
    scene.kr.say("Say hello.");
    scene.to("failed");
    let said = "API Error: 400 This request is not allowed.";
    assert_eq!(scene.in_short(), ["me", &format!("note: {said}")]);
    assert_eq!(scene.kr.shows.line.as_deref(), Some(said));
    let state = scene.kr.shows.state;
    assert!(matches!(state, Some(SessionState::Finished { failed: true, .. })), "{state:?}");
    scene.finish();
}

#[test]
fn commands_that_fail_say_so() {
    let mut scene = Scene::open("command_fails");
    scene.to("ready");
    scene.kr.say(
        "Run exactly these two shell commands, each in a call of its own and one after the other: \
         false and then ls nothing-there . Then say done.",
    );
    scene.to("done");
    assert!(has_finished(&scene));
    let ran = scene.kr.items.iter().filter_map(|(_, what)| match what {
        What::Ran(ran) => Some((ran.detail.as_str(), ran.state, ran.exit)),
        _ => None,
    });
    let ran: Vec<_> = ran.collect();
    assert_eq!(
        ran,
        [("false", RunState::Failed, Some(1)), ("ls nothing-there .", RunState::Failed, Some(2))]
    );
    scene.finish();
}

#[test]
fn kr_hears_of_the_addresses_in_a_new_answer_only() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    let says = |turn: u32, text: &str| {
        let content = json!([{ "type": "text", "text": text }]);
        let at = format!("2026-01-01T00:0{turn}:00.000Z");
        let record = json!({ "type": "assistant", "uuid": format!("a{turn}"), "timestamp": at,
                             "message": { "role": "assistant", "content": content } });
        format!("{record}\n")
    };
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(|_, _| (b"{}".to_vec(), 0))
        .file(TRANSCRIPT, says(0, "It is on http://localhost:8000/old.html"))
        .start();
    let event = json!({ "cwd": "/home/me", "transcript_path": TRANSCRIPT, "source": "resume", "prompt": "Go" });
    // That port may be another program's by now.
    kr.hook_tells("SessionStart", &event);
    kr.pass(Duration::from_secs(5));
    assert_eq!(kr.items.len(), 1);
    assert!(kr.links.is_empty(), "{:?}", kr.links);
    kr.hook_tells("UserPromptSubmit", &event);
    kr.append(TRANSCRIPT, says(1, "It has no address"));
    kr.append(TRANSCRIPT, says(2, "Open http://localhost:8000/tides.html"));
    kr.pass(Duration::from_secs(5));
    assert_eq!(kr.links, ["Open http://localhost:8000/tides.html"]);
}

/// The phone rings with this line, so whoever is asked something has to find it there.
#[test]
fn a_finished_turn_is_told_with_the_question_that_it_ends_on() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(|_, _| (b"{}".to_vec(), 0))
        .file(TRANSCRIPT, String::new())
        .start();
    let event = json!({ "cwd": "/home/me", "transcript_path": TRANSCRIPT, "source": "startup",
                        "prompt": "Go" });
    kr.hook_tells("SessionStart", &event);
    let report = "The page has its new name, and all of its links work. The pictures are still the \
                  old ones, because nobody has sent any others so far.";
    for (turn, reply, line) in [
        (1, format!("{report} Shall it go out at noon?"), "Shall it go out at noon?"),
        (2, "It is out.\n\nNobody has seen it yet.".to_owned(), "It is out."),
    ] {
        kr.hook_tells("UserPromptSubmit", &event);
        let content = json!([{ "type": "text", "text": reply }]);
        let record = json!({ "type": "assistant", "uuid": format!("a{turn}"),
                             "timestamp": format!("2026-01-01T00:0{turn}:00.000Z"),
                             "message": { "role": "assistant", "content": content } });
        kr.append(TRANSCRIPT, format!("{record}\n"));
        kr.pass(Duration::from_secs(2));
        kr.hook_tells("Stop", &event);
        kr.pass(Duration::from_secs(5));
        assert!(matches!(kr.shows.state, Some(SessionState::Finished { failed: false, .. })));
        assert_eq!(kr.shows.line.as_deref(), Some(line));
    }
}

/// On a busy computer the transcript has a short answer before we hear of the message that it is to,
/// and its own hook comes last.
#[test]
fn an_answer_that_is_written_before_its_hooks_come_shows_once() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    // `open`: whether we follow the transcript by then, or read it only with that hook.
    for open in [false, true] {
        let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
            .on_run(|_, _| (b"{}".to_vec(), 0))
            .start();
        let hook = |kr: &mut Kr, name: &str, mut event: Value| {
            event["hook_event_name"] = name.into();
            event["session_id"] = "s".into();
            event["cwd"] = "/home/me".into();
            event["transcript_path"] = TRANSCRIPT.into();
            kr.hook_tells(name, &event);
        };
        kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
        if open {
            hook(&mut kr, "SessionStart", json!({ "source": "startup" }));
            kr.pass(Duration::from_secs(5));
        }
        for turn in 1..3 {
            let at = |ms: u64| format!("2026-01-01T00:0{turn}:00.{ms:03}Z");
            let content = json!([{ "type": "text", "text": "OK" }]);
            let records = [
                json!({ "type": "user", "uuid": format!("u{turn}"), "timestamp": at(100),
                        "message": { "role": "user", "content": format!("Q{turn}") } }),
                json!({ "type": "assistant", "uuid": format!("a{turn}"), "timestamp": at(900),
                        "message": { "role": "assistant", "content": content } }),
            ];
            let records: String = records.iter().map(|record| format!("{record}\n")).collect();
            let minute = Duration::from_secs(turn * 60).as_millis() as u64;
            kr.pass(Duration::from_millis(BEGAN + minute - now()));
            // Nobody has looked at it yet as the hook comes.
            kr.files.get_mut(TRANSCRIPT).unwrap().extend(records.as_bytes());
            hook(&mut kr, "UserPromptSubmit", json!({ "prompt": format!("Q{turn}") }));
            let message = format!("m{turn}");
            let piece = json!({ "message_id": message, "index": 0, "delta": "OK", "final": true });
            hook(&mut kr, "MessageDisplay", piece);
            hook(&mut kr, "Stop", json!({ "last_assistant_message": "OK" }));
            kr.pass(Duration::from_secs(5));
        }
        let texts = kr.items.iter().filter_map(|(_, what)| match what {
            What::Said(said) => Some(said.text.as_str()),
            What::Wrote { text, .. } => Some(text.as_str()),
            _ => None,
        });
        assert_eq!(texts.collect::<Vec<_>>(), ["Q1", "OK", "Q2", "OK"], "open: {open}");
    }
}

/// `kr` can be killed in any moment, and goes on with what it had saved some time before that: the
/// rows, and the plugin's own. All turns get the same answer.
#[test]
fn the_same_answer_shows_once_in_each_turn_when_kr_is_killed() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    let hook = |kr: &mut Kr, name: &str, mut event: Value| {
        event["cwd"] = "/home/me".into();
        event["transcript_path"] = TRANSCRIPT.into();
        kr.hook_tells(name, &event);
    };
    let write = |kr: &mut Kr, turn: u32, kind: &str, content: &Value| {
        let ms = now() - BEGAN;
        let at =
            format!("2026-01-01T00:{:02}:{:02}.{:03}Z", ms / 60_000, ms / 1000 % 60, ms % 1000);
        let record = json!({ "type": kind, "uuid": format!("{kind}-{turn}"), "timestamp": at,
                             "message": { "role": kind, "content": content } });
        kr.append(TRANSCRIPT, format!("{record}\n"));
    };
    let step = |kr: &mut Kr, turn: u32, what: &str| match what {
        "asks" => {
            hook(kr, "UserPromptSubmit", json!({ "prompt": format!("Q{turn}") }));
            write(kr, turn, "user", &json!(format!("Q{turn}")));
        }
        "shows" => {
            let id = format!("m{turn}");
            let piece = json!({ "message_id": id, "index": 0, "delta": "OK", "final": true });
            hook(kr, "MessageDisplay", piece);
        }
        "writes" => write(kr, turn, "assistant", &json!([{ "type": "text", "text": "OK" }])),
        _ => hook(kr, "Stop", json!({ "last_assistant_message": "OK" })),
    };
    let orders = [["asks", "shows", "writes", "ends"], ["asks", "writes", "shows", "ends"]];
    let mut wrong = Vec::new();
    for (order, killed) in orders.iter().flat_map(|order| (0..=4).map(move |at| (order, at))) {
        for (older, pause) in (0..=killed).flat_map(|older| [20, 1500].map(|ms| (older, ms))) {
            let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
                .on_run(|_, _| (b"{}".to_vec(), 0))
                .start();
            kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
            hook(&mut kr, "SessionStart", json!({ "source": "startup" }));
            kr.pass(Duration::from_secs(5));
            for turn in 1..4 {
                let mut saved = vec![(kr.saved.clone(), kr.items.clone())];
                for at in 0..=4 {
                    if turn == 2 && at == killed {
                        (kr.saved, kr.items) = saved[at - older].clone();
                        kr.restart();
                        kr.pass(Duration::from_millis(pause));
                    }
                    if let Some(what) = order.get(at) {
                        step(&mut kr, turn, what);
                        kr.pass(Duration::from_millis(pause));
                        saved.push((kr.saved.clone(), kr.items.clone()));
                    }
                }
                kr.pass(Duration::from_secs(5));
            }
            let texts = kr.items.iter().filter_map(|(_, what)| match what {
                What::Said(said) => Some(said.text.as_str()),
                What::Wrote { text, .. } => Some(text.as_str()),
                _ => None,
            });
            let texts = texts.collect::<Vec<_>>();
            if texts != ["Q1", "OK", "Q2", "OK", "Q3", "OK"] {
                wrong.push(format!(
                    "{order:?} {pause} ms, killed at {killed}, saved {older} before: {texts:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The file that a command makes counts from the moment that Claude Code asked whether it may run,
/// however late a busy computer brings that hook.
#[test]
fn a_command_begins_with_its_hook_and_not_when_that_comes_here() {
    let mut kr =
        Kr::new(kr_claude::plugin(), program("claude")).on_run(|_, _| (b"{}".to_vec(), 0)).start();
    let event = json!({ "tool_name": "Bash", "tool_input": { "command": "python3 plot.py a.png" },
                        "tool_use_id": "t1", "cwd": "/home/me", "source": "startup" });
    kr.hook_tells("SessionStart", &event);
    kr.hook_tells("UserPromptSubmit", &event);
    kr.pass(Duration::from_secs(5));
    let began = now() - 400;
    kr.hook_since(began, "PreToolUse", &event);
    kr.hook_tells("PostToolUse", &event);
    kr.hook_tells("Stop", &event);
    kr.pass(Duration::from_secs(1));
    let ran: Vec<_> = kr.made.iter().flat_map(|made| &made.ran).map(|ran| ran.at).collect();
    assert_eq!(ran, [began]);
}

/// Nothing else is heard while an old conversation is read. One of 90 MB once kept a question from
/// the phone for a minute.
#[test]
fn a_long_conversation_is_read_back_only_so_far() {
    let line = |kind: &str, id: String, content: Value| {
        let message = json!({ "role": kind, "content": content });
        let at = "2025-12-31T10:00:00.000Z";
        json!({ "type": kind, "uuid": id, "timestamp": at, "message": message }).to_string() + "\n"
    };
    let source =
        json!({ "type": "base64", "media_type": "image/png", "data": "A".repeat(390_000) });
    let output = format!("begins\n{}ends", "a line of output\n".repeat(20_000));
    let report = format!("All is well.\n\n{}\n\nThe end.", "Read it. ".repeat(900));
    let told = format!(
        "<task-notification>\n<status>completed</status>\n<summary>Agent \"Look\" \
         finished</summary>\n<result>{report}</result>\n</task-notification>"
    );
    let mut file = line("user", "report".to_owned(), json!(told));
    // Longer than any line that is read again.
    file += &line("user", "huge".to_owned(), json!("A".repeat(20_000_000)));
    for n in 0..230 {
        let text = json!({ "type": "text", "text": format!("Look at picture {n}") });
        let picture = json!({ "type": "image", "source": source });
        file += &line("user", format!("u{n}"), json!([text, picture]));
    }
    let run =
        json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } });
    file += &line("assistant", "c".to_owned(), json!([run]));
    let ran = json!({ "type": "tool_result", "tool_use_id": "t1", "content": output });
    file += &line("user", "r".to_owned(), json!([ran]));
    assert!(file.len() > 89_000_000);

    let path = "/home/me/.claude/projects/work/s.jsonl";
    let mut kr = Kr::new(kr_claude::plugin(), program("claude"))
        .on_run(|_, _| (b"{}".to_vec(), 0))
        .file(path, file)
        .start();
    let event = json!({ "session_id": "s", "transcript_path": path, "cwd": "/work", "source": "resume",
                        "tool_name": "Bash", "tool_input": { "command": "touch new" } });
    kr.hook_tells("SessionStart", &event);
    kr.hook("PermissionRequest", &event);
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.asks.len(), 1);

    let said = |what: &What| match what {
        What::Said(said) => said.text.strip_prefix("Look at picture ")?.parse::<u32>().ok(),
        _ => None,
    };
    let pictures: Vec<u32> = kr.items.iter().filter_map(|(_, what)| said(what)).collect();
    assert_eq!(pictures.last(), Some(&229));
    // 16 MB of them.
    assert!((185..195).contains(&pictures[0]), "from picture {}", pictures[0]);
    let older = |what: &What| matches!(what, What::Note { text, .. } if text.starts_with("Older"));
    assert!(kr.items.iter().any(|(_, what)| older(what)));

    // The output came cut, but the phone can still have all of it.
    let is_run = |what: &What| matches!(what, What::Ran(ran) if ran.output.ends_with("ends"));
    let (item, _) = kr.items.iter().find(|(_, what)| is_run(what)).expect("the command");
    let wish = kr.wish(Wish::Output { item: item.clone() });
    kr.pass(Duration::from_secs(1));
    assert!(matches!(kr.did(wish), Some(Did::Text { text }) if *text == output));

    // So it can of a report from before all that was read, which `kr` has a row of, also once
    // another conversation goes on in its place.
    let whole_report = |kr: &mut Kr| {
        let wish = kr.wish(Wish::Output { item: "report".to_owned() });
        kr.pass(Duration::from_secs(1));
        assert!(matches!(kr.did(wish), Some(Did::Text { text }) if *text == report));
    };
    whole_report(&mut kr);
    let event = json!({ "session_id": "n", "transcript_path": "/home/me/.claude/projects/work/n.jsonl",
                        "cwd": "/work", "source": "clear" });
    kr.hook_tells("SessionStart", &event);
    kr.pass(Duration::from_secs(1));
    whole_report(&mut kr);
    let wish = kr.wish(Wish::Output { item: "none".to_owned() });
    kr.pass(Duration::from_secs(1));
    assert!(matches!(kr.did(wish), Some(Did::No { .. })), "{:?}", kr.did(wish));
}

/// Each of two subagents gives its report as a message, and then Claude Code says that it ended.
#[test]
fn the_report_of_a_subagent_is_one_row_with_what_it_was_for() {
    let mut scene = Scene::open("agents_at_work");
    scene.to("two agents begin");
    let words = scene.next_prompt();
    scene.kr.say(&words);
    scene.to("both are done");
    let ran = scene.kr.items.iter().filter_map(|(_, what)| match what {
        What::Ran(ran) => Some((ran.title.as_str(), ran.state, ran.output.as_str())),
        _ => None,
    });
    let good = |title, output| (title, RunState::Good, output);
    let rows = [
        good(
            "Subagent: Look at the till",
            "Run the Bash command sleep 8 with run_in_background false, then reply: The till is right.",
        ),
        good(
            "Subagent: Look at the door",
            "Run the Bash command sleep 24 with run_in_background false, then reply: The door is shut.",
        ),
        good("Subagent finished: Look at the till", "The till is right."),
        good("Subagent finished: Look at the door", "The door is shut."),
    ];
    assert_eq!(ran.collect::<Vec<_>>(), rows);
    // `kr` keeps less of old words, so a phone can ask for all of them.
    let is_report =
        |what: &What| matches!(what, What::Ran(ran) if ran.output == "The till is right.");
    let (item, _) = scene.kr.items.iter().find(|(_, what)| is_report(what)).expect("the report");
    let wish = scene.kr.wish(Wish::Output { item: item.clone() });
    scene.kr.pass(Duration::from_secs(1));
    let all = scene.kr.did(wish);
    assert!(matches!(all, Some(Did::Text { text }) if text == "The till is right."), "{all:?}");
}

/// The states in which the phones see Claude Code, one after the other, and the line below its name.
fn states(scene: &mut Scene, mark: &str) -> Vec<(&'static str, String)> {
    let mut seen: Vec<(&str, String)> = Vec::new();
    while !scene.is_before(mark) {
        scene.step();
        let state = match scene.kr.shows.state {
            Some(SessionState::Working { .. }) => "works",
            Some(SessionState::Finished { .. }) => "finished",
            Some(SessionState::Idle) => "idle",
            _ => continue,
        };
        // What it does just now changes all the time.
        let told = (state, line(scene).to_owned());
        match seen.last_mut() {
            Some(last) if last.0 == state => *last = told,
            _ => seen.push(told),
        }
    }
    seen
}

/// Two subagents end one after the other, and Claude Code begins a turn for each. The person hears
/// the reply to their own words, and that all is done.
#[test]
fn the_phones_ring_for_a_reply_and_once_when_the_last_subagent_is_done() {
    let play = |can_notify: bool| {
        let about = |kr: &mut Kr| kr.can.retain(|_| can_notify);
        let mut scene = Scene::open_in("agents_at_work", about);
        scene.to("two agents begin");
        let words = scene.next_prompt();
        scene.kr.say(&words);
        let marks = ["they work and the turn is over", "the first is done", "both are done"];
        let ends = marks.map(|mark| states(&mut scene, mark).pop().expect("a state"));
        (ends, scene.kr.notified.clone())
    };
    let door = "The \"Look at the door\" subagent finished and reported: \"The door is shut.\"";
    let told = |ends: [(&'static str, &str); 3]| ends.map(|(state, line)| (state, line.to_owned()));
    let quiet = told([
        ("works", "2 agents still work"),
        ("works", "An agent still works: Look at the door"),
        ("finished", door),
    ]);
    assert_eq!(play(true), (quiet, vec!["STARTED".to_owned()]));
    // Without a notification only the end of a turn rings for the reply.
    let ends = told([
        ("finished", "STARTED"),
        ("works", "An agent still works: Look at the door"),
        ("finished", door),
    ]);
    assert_eq!(play(false), (ends, Vec::new()));
}

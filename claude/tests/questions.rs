// SPDX-License-Identifier: Apache-2.0

//! What Claude Code asks, and who answers it: a phone or somebody at the desk.

mod support;

use kr_plugin::api::talk::{Answer, AskWhat, QuestionReply, SessionState, What};
use kr_plugin::api::{Desk, Not, Over, Phones, Stands, Taken, Typed};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::{Duration, now};
use serde_json::{Value, json};
use support::Scene;

fn run(command: &str) -> String {
    format!(
        "Run exactly this shell command, once and in the foreground, and nothing else: {command} . \
         If it is refused, stop and say so. Then answer with one word."
    )
}

#[test]
fn a_phone_allows_denies_and_says_always() {
    let mut scene = Scene::open("permission_by_phone");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt && echo made"));
    scene.to("the dialog stands");
    let ask = scene.asked();
    let AskWhat::Permission { detail, .. } = &ask.what else { panic!("{ask:?}") };
    assert!(detail.starts_with("touch one.txt && echo made"), "{detail}");
    assert_eq!(ask.folder.as_deref(), Some("/home/me/rec/permission_by_phone"));
    scene.kr.answer(&ask.id, Answer::Allow { always: None });

    scene.to("denied with words");
    scene.kr.say(&run("touch two.txt"));
    let ask = scene.until_answer();
    let say = Some("Not now. Say why you wanted it.".to_owned());
    scene.kr.answer(&ask.id, Answer::Deny { say });

    scene.to("always");
    scene.kr.say(&run("touch three.txt"));
    let ask = scene.until_answer();
    let AskWhat::Permission { always, .. } = &ask.what else { panic!("{ask:?}") };
    let first = Some(always[0].id.clone());
    scene.kr.answer(&ask.id, Answer::Allow { always: first });

    scene.to("answered");
    assert_eq!(
        scene.in_short(),
        [
            "me",
            "ran",
            "asked -> Allowed",
            "claude",
            "me",
            "ran, stopped",
            "asked -> Denied: Not now. Say why you wanted it.",
            "claude",
            "me",
            "ran",
            "asked -> Always allowed",
            "claude",
        ]
    );
    let kr = scene.finish();
    assert!(kr.asks.is_empty());
    assert_eq!(kr.answered.len(), 3);
    assert!(kr.answered.iter().all(|(_, how)| matches!(how, Taken::Taken)), "{:?}", kr.answered);
}

#[test]
fn the_desk_answers_and_the_phones_hear_how() {
    let mut scene = Scene::open("permission_at_desk");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt"));
    scene.to("Enter at the desk");
    scene.asked();
    scene.to("asks again");
    scene.kr.say(&run("touch two.txt"));
    scene.to("Esc at the desk");
    scene.asked();
    scene.to("stopped");
    assert_eq!(
        scene.in_short(),
        [
            "me",
            "ran",
            "asked -> Allowed",
            "claude",
            "me",
            "ran, stopped",
            "asked -> Denied at the computer",
            "note: Stopped."
        ]
    );
    let kr = scene.finish();
    let how: Vec<_> = kr.unasked.iter().map(|(_, how)| format!("{how:?}")).collect();
    let here = |reply: &str| format!("{:?}", Over::Here { reply: reply.to_owned() });
    assert_eq!(how, [here("Allowed"), here("Denied")]);
}

#[test]
fn an_edit_and_a_new_file_show_what_they_change() {
    let mut scene = Scene::open("edits");
    scene.to("edits");
    scene.kr.say(
        "In tides.py change 'tides' to 'sea tides' with the Edit tool, then write a new file \
         notes.md with the one line \"High water\". Then say done.",
    );
    let edit = scene.until_answer();
    let AskWhat::Permission { detail, .. } = &edit.what else { panic!("{edit:?}") };
    assert_eq!(detail, "/home/me/rec/edits/tides.py");
    // The host makes the diff itself, with the whole lines of the file.
    let files = edit.files.clone().unwrap();
    assert_eq!(files.edits.len(), 1);
    assert_eq!(files.edits[0].path, "/home/me/rec/edits/tides.py");
    assert!(files.edits[0].new.contains("sea tides") && !files.edits[0].old.contains("sea"));
    scene.kr.answer(&edit.id, Answer::Allow { always: None });

    let new = scene.until_answer();
    let AskWhat::Permission { diff, .. } = &new.what else { panic!("{new:?}") };
    assert!(diff.as_ref().is_some_and(|diff| diff.contains("+High water")), "{diff:?}");
    scene.kr.answer(&new.id, Answer::Allow { always: None });
    scene.to("done");
    assert_eq!(
        scene.in_short(),
        [
            "me",
            "ran",
            "asked -> Allowed",
            "edited tides.py +1 -1",
            "edited notes.md +1 -0",
            "asked -> Allowed",
            "claude",
        ]
    );
    scene.finish();
}

#[test]
fn a_cell_of_a_notebook_is_a_change_too() {
    let mut scene = Scene::open("notebook");
    scene.to("a cell is to change");
    scene.kr.say(
        "Read tides.ipynb. Then with the NotebookEdit tool replace the source of its only cell by \
         print('high'). Then say done.",
    );
    let ask = scene.until_answer();
    let AskWhat::Permission { diff, .. } = &ask.what else { panic!("{ask:?}") };
    assert!(diff.as_ref().is_some_and(|diff| diff.contains("print('high')")), "{diff:?}");
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.finish();
}

fn replies(to: &AskWhat, given: &[(&[&str], Option<&str>)]) -> Answer {
    let AskWhat::Question { questions } = to else { panic!("{to:?}") };
    assert_eq!(questions.len(), given.len());
    let replies = questions.iter().zip(given).map(|(question, (names, text))| {
        let named = |name: &&str| question.choices.iter().find(|choice| choice.name == *name);
        QuestionReply {
            question: question.id.clone(),
            choices: names.iter().map(|name| named(name).expect("a choice").id.clone()).collect(),
            text: text.map(str::to_owned),
        }
    });
    Answer::Replies { replies: replies.collect() }
}

#[test]
fn a_question_is_answered_by_a_phone_and_the_next_at_the_desk() {
    let mut scene = Scene::open("question");
    scene.to("asks a question");
    scene.kr.say(
        "Ask me with AskUserQuestion which colour I like: red, green or blue. One question, one \
         choice. Then name it in one word.",
    );
    let ask = scene.until_answer();
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    assert_eq!(questions[0].text, "Which colour do you like?");
    assert!(!questions[0].many);
    scene.kr.answer(&ask.id, replies(&ask.what, &[(&["Green"], None)]));

    scene.to("asks for several");
    scene.kr.say(
        "Ask me with AskUserQuestion which fruits I like: apple, pear or plum. One question, \
         multiSelect true. Then name them.",
    );
    scene.to("answered at the desk");
    let ask = scene.asked();
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    assert!(questions[0].many);
    scene.to("done");
    assert!(scene.kr.asks.is_empty());
    let over = format!("{:?}", scene.kr.unasked);
    assert!(over.contains("Pear"), "{over}");
    scene.finish();
}

#[test]
fn several_questions_and_an_answer_in_own_words() {
    let mut scene = Scene::open("questions");
    scene.to("two at once");
    scene.kr.say(
        "Call AskUserQuestion once with two questions in it: which colour I like (red, green or \
         blue; one choice) and which fruits I like (apple, pear or plum; multiSelect true). Then \
         name all of them.",
    );
    let ask = scene.until_answer();
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    let own = (&[][..], Some("a dark violet"));
    let several = (&["Apple", "Pear"][..], None);
    let given: Vec<_> = questions.iter().map(|one| if one.many { several } else { own }).collect();
    scene.kr.answer(&ask.id, replies(&ask.what, &given));

    scene.to("dismissed at the desk");
    // Each question has its own answer below it.
    let rows = scene.kr.items.iter().filter_map(|(_, what)| match what {
        What::Asked { title, reply, .. } => Some((title.as_str(), reply.as_deref()?)),
        _ => None,
    });
    let both = [
        ("Which colour do you like?", "a dark violet"),
        ("Which fruits do you like?", "Apple, Pear"),
    ];
    assert_eq!(rows.collect::<Vec<_>>(), both);
    scene.kr.say(
        "Ask me with AskUserQuestion which day suits me: Monday or Friday. One question, one \
         choice.",
    );
    scene.to("closed");
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.kr.unasked.len(), 1);
    let kr = scene.finish();
    assert_eq!(kr.answered.len(), 1);
}

#[test]
fn a_plan_is_sent_back_with_words_and_the_next_one_goes_ahead() {
    let mut scene = Scene::open("plan");
    scene.to("plans");
    scene.kr.say(
        "Plan to add a function low() to tides.py that returns 2. Keep the plan to three lines, \
         look at nothing else, then ask me to approve it. After that only change the file: run \
         nothing, check nothing.",
    );
    let plan = scene.until_answer();
    let AskWhat::Permission { always, .. } = &plan.what else { panic!("{plan:?}") };
    assert!(!always.is_empty());
    let say = Some("Call it ebb() instead.".to_owned());
    scene.kr.answer(&plan.id, Answer::Deny { say });

    let plan = scene.until_answer();
    let AskWhat::Permission { detail, always, .. } = &plan.what else { panic!("{plan:?}") };
    assert!(detail.contains("ebb()"), "{detail}");
    scene.kr.answer(&plan.id, Answer::Allow { always: Some(always[0].id.clone()) });
    scene.to("done");
    let plans = scene.kr.items.iter().filter(|(_, what)| matches!(what, What::Plan { .. })).count();
    assert_eq!(plans, 2);
    scene.finish();
}

fn agent(task: &str) -> String {
    format!(
        "Start one general-purpose subagent with the Agent tool, in the background if you can. Its \
         task: run the shell command `{task}` once and report. Then say that it runs."
    )
}

#[test]
fn a_subagent_asks_the_phones_at_once_while_nobody_is_at_the_desk() {
    let mut scene = Scene::open("subagent");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    let ask = scene.until_answer();
    let AskWhat::Permission { detail, .. } = &ask.what else { panic!("{ask:?}") };
    assert!(detail.starts_with("touch from-agent.txt"), "{detail}");
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.finish();
}

#[test]
fn a_subagent_asks_somebody_who_is_at_the_desk_there() {
    let mut scene = Scene::open("subagent_at_desk");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    scene.kr.desk(Desk { window: true, keys: 7, last: Some(now()) });
    // The hook ends without a word, and Claude Code draws its dialog.
    scene.to("the hook says nothing");
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.kr.printed.last().map(|(_, words)| words.as_slice()), Some(&b""[..]));
    // What waits behind a question goes out after it, so this one must not stay open for ever.
    let kept: serde_json::Value =
        serde_json::from_slice(&scene.kr.saved.as_ref().unwrap().1).unwrap();
    assert_eq!(kept["asked"], json!({}));
    scene.finish();
}

/// They have the session on a phone in their hand.
#[test]
fn a_subagent_asks_somebody_who_looks_at_a_phone_there() {
    let mut scene = Scene::open("subagent");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    scene.kr.desk(Desk { window: true, keys: 7, last: Some(now()) });
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    let ask = scene.until_answer();
    // It stays there when they put the phone away, also over an update of `kr`.
    scene.kr.phones(Phones { look: false, show_held: true, ..Phones::default() });
    scene.kr.pass(Duration::from_secs(5));
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(5));
    assert_eq!(scene.kr.asks.iter().map(|open| &open.id).collect::<Vec<_>>(), [&ask.id]);
    scene.kr.answer(&ask.id, Answer::Allow { always: None });
    scene.finish();
}

/// Else Claude Code would stand still, with no sign at the desk and nobody who can answer.
#[test]
fn a_subagent_waits_for_no_phone_where_none_is_paired() {
    let mut scene = Scene::open("subagent_at_desk");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    scene.kr.phones(Phones { none: true, ..Phones::default() });
    scene.until_hook("PermissionRequest");
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.kr.printed.last().map(|(_, words)| words.as_slice()), Some(&b""[..]));
    // The last one is removed while its card is open.
    let mut scene = Scene::open("subagent");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    let ask = scene.until_answer();
    scene.kr.phones(Phones::default());
    assert_eq!(scene.kr.asks, [ask]);
    scene.kr.phones(Phones { none: true, ..Phones::default() });
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.kr.printed.last().map(|(_, words)| words.as_slice()), Some(&b""[..]));
}

const UP: &str = "            Jump to bottom (ctrl+end) ↓";

/// Claude Code on the full screen, with a conversation.
fn full_screen() -> Kr {
    let mut kr =
        Kr::new(kr_claude::plugin(), program("claude")).on_run(|_, _| (b"{}".to_vec(), 0)).start();
    kr.hook_tells("SessionStart", &json!({ "source": "startup", "cwd": "/home/me/w" }));
    kr.change(|on| (on.full, on.paste) = (true, true));
    kr
}

fn below(hint: &str, held: &str) -> String {
    let rule = "─".repeat(100);
    format!("● one\n● two{hint}\n{rule}\n❯{held}\n{rule}\n  ⏸ manual mode on")
}

/// A subagent asks for a command.
fn asks(kr: &mut Kr) {
    let input = json!({ "command": "ls" });
    let call = json!({ "agent_id": "a1", "tool_name": "Bash", "tool_input": input });
    kr.hook("PermissionRequest", &call);
}

/// Claude Code would draw its dialog below what they see.
#[test]
fn a_subagent_asks_the_phones_while_somebody_reads_further_up() {
    for (hint, asked) in [("", 0), (UP, 1)] {
        let mut kr = full_screen();
        kr.draw(&below(hint, ""));
        kr.typed_at_the_desk();
        asks(&mut kr);
        kr.pass(Duration::from_secs(5));
        assert_eq!(kr.asks.len(), asked, "{hint:?}: {:?}", kr.asks);
    }
}

/// Between two keys the second would answer the dialog.
#[test]
fn a_subagents_dialog_comes_up_under_nobodys_fingers() {
    let ended = |kr: &Kr| kr.printed.iter().any(|(_, words)| words.is_empty());
    let mut kr = full_screen();
    kr.draw(&below("", ""));
    kr.typed_at_the_desk();
    asks(&mut kr);
    for _ in 0..3 {
        kr.pass(Duration::from_millis(700));
        kr.typed_at_the_desk();
    }
    kr.pass(Duration::from_millis(900));
    assert!(!ended(&kr));
    kr.pass(Duration::from_millis(200));
    assert!(ended(&kr) && kr.asks.is_empty());
    // It counts from the last key, so there is nothing to wait for now.
    let mut kr = full_screen();
    kr.draw(&below("", ""));
    kr.typed_at_the_desk();
    kr.pass(Duration::from_secs(60));
    asks(&mut kr);
    kr.pass(Duration::from_millis(50));
    assert!(ended(&kr) && kr.asks.is_empty());
}

/// They may only think about the next word, and the dialog would take that for an answer.
#[test]
fn a_subagent_waits_longer_for_somebody_who_has_begun_a_message() {
    let ended = |kr: &Kr| kr.printed.iter().any(|(_, words)| words.is_empty());
    let mut kr = full_screen();
    kr.draw(&below("", ""));
    kr.typed_at_the_desk();
    asks(&mut kr);
    kr.draw(&below("", " and then"));
    kr.pass(Duration::from_millis(2800));
    assert!(!ended(&kr));
    kr.pass(Duration::from_millis(400));
    assert!(ended(&kr) && kr.asks.is_empty());
}

/// The last phone goes just then: the dialog still comes up under nobody's fingers.
#[test]
fn a_subagent_waits_for_the_end_of_a_word_when_the_last_phone_goes() {
    let ended = |kr: &Kr| kr.printed.iter().any(|(_, words)| words.is_empty());
    let mut kr = full_screen();
    kr.draw(&below("", ""));
    asks(&mut kr);
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.asks.len(), 1);
    kr.typed_at_the_desk();
    kr.phones(Phones { none: true, ..Phones::default() });
    kr.pass(Duration::from_millis(800));
    assert!(!ended(&kr));
    kr.pass(Duration::from_millis(400));
    assert!(ended(&kr) && kr.asks.is_empty());
}

/// Claude Code would draw its dialog where they don't see it.
#[test]
fn a_subagent_asks_the_phones_when_somebody_goes_further_up_just_then() {
    let mut kr = full_screen();
    kr.draw(&below("", ""));
    kr.typed_at_the_desk();
    asks(&mut kr);
    kr.typed_at_the_desk();
    kr.draw(&below(UP, ""));
    kr.pass(Duration::from_secs(2));
    assert_eq!(kr.asks.len(), 1);
    assert!(kr.printed.iter().all(|(_, words)| !words.is_empty()));
}

/// Without this the desk shows nothing of the question, and only a phone could answer it.
#[test]
fn a_subagents_question_goes_to_somebody_who_comes_back_to_the_desk() {
    let mut scene = Scene::open("subagent");
    scene.to("a subagent asks");
    scene.kr.say(&agent("touch from-agent.txt"));
    let ask = scene.until_answer();
    scene.kr.desk(Desk { window: true, keys: 1, last: Some(now()) });
    scene.kr.pass(Duration::from_millis(700));
    assert_eq!(scene.kr.asks, [ask]);
    scene.kr.pass(Duration::from_millis(400));
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.kr.printed.last().map(|(_, words)| words.as_slice()), Some(&b""[..]));
}

#[test]
fn a_folder_is_trusted_from_a_phone() {
    let mut scene = Scene::open("trust");
    scene.to("asks whether to trust the folder");
    let ask = scene.asked();
    let AskWhat::Question { questions } = &ask.what else { panic!("{ask:?}") };
    let ids: Vec<_> = questions[0].choices.iter().map(|choice| choice.id.as_str()).collect();
    assert_eq!(ids, ["yes", "no"]);
    let yes = replies(&ask.what, &[(&["Yes, I trust this folder"], None)]);
    scene.kr.answer(&ask.id, yes);
    scene.to("ready");
    scene.kr.say("Say hello in five words.");
    scene.to("answered");
    assert_eq!(scene.kr.answered.len(), 1);
    scene.finish();
}

/// Enter was pressed, or may have been. Nobody says then that it wasn't answered, and only where no
/// key went in is a person told so.
#[test]
fn an_answer_that_may_have_arrived_is_not_called_unanswered() {
    let late = "asked -> Yes, I trust this folder, but it may not have arrived";
    let not = Typed::No { why: Not::Gone };
    for (typed, row) in
        [(Typed::Unknown, late), (Typed::Read, late), (Typed::Part { read: 1 }, late), (not, "")]
    {
        let mut scene = Scene::open("trust");
        scene.to("asks whether to trust the folder");
        let ask = scene.asked();
        let yes = replies(&ask.what, &[(&["Yes, I trust this folder"], None)]);
        // First the arrow. Then the dialog stays there, whatever came of Enter.
        scene.kr.next_typed(Typed::Read);
        scene.kr.next_typed(typed);
        scene.kr.answer(&ask.id, yes);
        scene.to("the cursor is on yes");
        scene.kr.pass(Duration::from_secs(20));
        let (_, taken) = scene.kr.answered.last().unwrap();
        let row = if row.is_empty() { "asked -> Not answered" } else { row };
        assert_eq!(scene.in_short(), [row], "{typed:?}");
        let refused = matches!(taken, Taken::Refused { .. });
        let unsure = matches!(taken, Taken::Unsure);
        assert_eq!((refused, unsure), (typed == not, typed != not), "{taken:?}");
    }
}

#[test]
fn a_plan_is_refused_and_the_next_one_taken_at_the_desk() {
    let mut scene = Scene::open("plan_at_desk");
    let plan = |low: u32| {
        format!(
            "Plan to add a function low() to tides.py that returns {low}. Keep the plan to three \
             lines, look at nothing else, then ask me to approve it. After that only change the \
             file: run nothing, check nothing."
        )
    };
    scene.to("plans");
    scene.kr.say(&plan(2));
    scene.to("Esc at the desk");
    scene.asked();
    scene.to("the plan is refused");
    assert!(scene.kr.asks.is_empty(), "{:?}", scene.kr.asks);
    scene.kr.say(&plan(3));
    scene.to("yes at the desk, and it asks before each change");
    scene.asked();
    scene.to("the change is asked");
    let change = scene.asked();
    assert!(change.files.as_ref().unwrap().edits[0].new.contains("def low"), "{change:?}");
    scene.kr.answer(&change.id, Answer::Allow { always: None });
    scene.to("done");
    assert!(scene.kr.asks.is_empty(), "{:?}", scene.kr.asks);
    let short = scene.in_short();
    assert_eq!(short[..4], ["me", "plan", "asked -> Denied", "note: Stopped."]);
    assert_eq!(short[4..7], ["me", "plan", "asked -> Approved"]);
    assert_eq!(short[8..], ["edited tides.py +4 -0", "asked -> Allowed", "claude"]);
    scene.finish();
}

#[test]
fn a_no_without_words_ends_the_turn() {
    let mut scene = Scene::open("plain_no");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt"));
    scene.to("denied");
    let ask = scene.asked();
    scene.kr.answer(&ask.id, Answer::Deny { say: None });
    scene.to("stopped");
    let short = ["me", "ran, stopped", "asked -> Denied", "note: Stopped."];
    assert_eq!(scene.in_short(), short);
    assert!(matches!(scene.kr.shows.state, Some(SessionState::Idle)));
    scene.to("says: Say hello.");
    scene.kr.say("Say hello.");
    scene.finish();
}

/// The state of a version from before this was a plugin, which had these fields.
#[test]
fn an_update_from_before_the_plugin_loses_nothing() {
    let mut scene = Scene::open("permission_by_phone");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt && echo made"));
    scene.to("the dialog stands");
    let ask = scene.asked();
    scene.kr.phones(Phones { look: true, show_held: true, ..Phones::default() });
    scene.kr.say("And then say apple.");
    let later = scene.kr.waits[0].item.clone();
    let rows = scene.in_short();
    let (_, kept) = scene.kr.saved.take().unwrap();
    let mut kept: serde_json::Value = serde_json::from_slice(&kept).unwrap();
    let fields = kept.as_object_mut().unwrap();
    assert!(fields.remove("working").is_some() && fields.remove("behind").is_some());
    let typed = json!({
        "serial": 7, "id": later, "words": "And then say apple.", "files": [], "at": 1, "taken": false,
    });
    // A reply that Claude Code was still writing, and a message that it had taken.
    let reply = json!({
        "id": "m", "parts": {"0": "I will"}, "writing": true, "whole": false, "done": false,
    });
    let sent = json!({
        "serial": 6, "id": null, "words": "Say pear.", "files": [], "at": 1, "taken": true,
    });
    fields.extend([
        ("later".into(), json!([typed])),
        ("card".into(), json!(null)),
        ("unwritten".into(), json!([reply])),
        ("typed".into(), json!([sent])),
    ]);
    // `kr` takes what waits from before plugins for what is on its way.
    scene.kr.waits[0].stands = Stands::Sent;
    scene.kr.saved = Some((0, kept.to_string().into_bytes()));
    scene.kr.restart();
    scene.kr.pass(Duration::from_secs(1));
    assert_eq!(scene.in_short(), rows);
    // It still waits, and isn't held.
    assert_eq!((scene.kr.waits.len(), scene.kr.waits[0].stands), (1, Stands::Waits));
    scene.kr.waits.clear();
    assert!(scene.kr.answer_to_what_it_saw(&ask, Answer::Allow { always: None }));
    // It knows where Claude Code runs without a new hook, and so has its lists.
    assert!(scene.kr.shows.commands.iter().flatten().any(|button| button.id == "model"));
}

#[test]
fn a_question_is_the_same_one_after_a_restart() {
    let mut scene = Scene::open("permission_by_phone");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt && echo made"));
    scene.to("the dialog stands");
    let ask = scene.asked();
    scene.kr.restart();
    // `kr` keeps an answer until the new instance has asked the same.
    scene.kr.pass(Duration::from_secs(1));
    // No phone rings twice, and one that has it open answers what it sees.
    assert!(scene.kr.answer_to_what_it_saw(&ask, Answer::Allow { always: None }));
    scene.to("denied with words");
    assert_eq!(scene.in_short(), ["me", "ran", "asked -> Allowed", "claude"]);
}

/// The call goes on, so the row must not say for ever that it waits.
#[test]
fn a_question_that_the_desk_answered_while_kr_was_away_is_answered() {
    let mut scene = Scene::open("permission_at_desk");
    scene.to("asks for a command");
    scene.kr.say(&run("touch one.txt"));
    scene.to("Enter at the desk");
    scene.asked();
    scene.away_until("asks again");
    scene.kr.pass(Duration::from_secs(10));
    assert!(scene.kr.asks.is_empty());
    assert_eq!(scene.in_short(), ["me", "ran", "asked -> Answered at the computer", "claude"]);
}

/// Claude Code writes down when a command begins to run, and not when a page is fetched.
#[test]
fn the_time_of_a_step_begins_with_the_yes_of_a_phone() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    const BEGAN: u64 = 1_767_225_600_000;
    let mut kr =
        Kr::new(kr_claude::plugin(), program("claude")).on_run(|_, _| (b"{}".to_vec(), 0)).start();
    let write = |kr: &mut Kr, kind: &str, content: Value| {
        let ms = now() - BEGAN;
        let at =
            format!("2026-01-01T00:{:02}:{:02}.{:03}Z", ms / 60_000, ms / 1000 % 60, ms % 1000);
        let record = json!({ "type": kind, "uuid": format!("r{ms}"), "timestamp": at,
                             "message": { "role": kind, "content": content } });
        kr.append(TRANSCRIPT, format!("{record}\n"));
    };
    let input = json!({ "url": "https://example.com/", "prompt": "Read it" });
    let event = json!({ "tool_name": "WebFetch", "tool_input": input, "cwd": "/home/me",
                        "transcript_path": TRANSCRIPT, "tool_use_id": "t1", "source": "startup" });
    kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
    kr.hook_tells("SessionStart", &event);
    write(&mut kr, "user", json!("Read that page"));
    let call = json!([{ "type": "tool_use", "id": "t1", "name": "WebFetch", "input": input }]);
    write(&mut kr, "assistant", call);
    kr.hook_tells("PreToolUse", &event);
    kr.hook("PermissionRequest", &event);
    kr.pass(Duration::from_secs(45));
    let ask = kr.asks[0].id.clone();
    kr.answer(&ask, Answer::Allow { always: None });
    kr.pass(Duration::from_secs(3));
    let result = json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "It is there." }]);
    write(&mut kr, "user", result);
    kr.pass(Duration::from_secs(3));
    let took = kr.items.iter().find_map(|(_, what)| match what {
        What::Ran(ran) => ran.took,
        _ => None,
    });
    assert!(took.is_some_and(|took| (2500..3500).contains(&took)), "{took:?}");
}

/// Claude asks the same as before, word for word, and a busy computer brings the hook late, before
/// the call is written down. It is a new question, and not the one that was answered.
#[test]
fn a_question_that_comes_late_is_not_taken_for_the_one_before() {
    const TRANSCRIPT: &str = "/home/me/.claude/projects/w/s.jsonl";
    let mut kr =
        Kr::new(kr_claude::plugin(), program("claude")).on_run(|_, _| (b"{}".to_vec(), 0)).start();
    let write = |kr: &mut Kr, kind: &str, content: Value| {
        let ms = now() - 1_767_225_600_000;
        let at =
            format!("2026-01-01T00:{:02}:{:02}.{:03}Z", ms / 60_000, ms / 1000 % 60, ms % 1000);
        let record = json!({ "type": kind, "uuid": format!("r{ms}"), "timestamp": at,
                             "message": { "role": kind, "content": content } });
        kr.append(TRANSCRIPT, format!("{record}\n"));
    };
    let input = json!({ "questions": [{ "question": "Which fruit?", "header": "Fruit",
        "multiSelect": false, "options": [{ "label": "Apple" }, { "label": "Pear" }] }] });
    let event = json!({ "tool_name": "AskUserQuestion", "tool_input": input, "cwd": "/home/me",
                        "transcript_path": TRANSCRIPT, "source": "startup" });
    kr.files.insert(TRANSCRIPT.to_owned(), Vec::new());
    kr.hook_tells("SessionStart", &event);
    write(&mut kr, "user", json!("Ask me twice"));
    let call =
        json!([{ "type": "tool_use", "id": "t1", "name": "AskUserQuestion", "input": input }]);
    write(&mut kr, "assistant", call);
    kr.hook("PermissionRequest", &event);
    kr.pass(Duration::from_secs(1));
    let first = kr.asks[0].id.clone();
    kr.answer(&first, Answer::Deny { say: None });
    write(
        &mut kr,
        "user",
        json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "No" }]),
    );
    kr.pass(Duration::from_secs(20));
    assert!(kr.asks.is_empty());

    kr.hook_since(now() - 5000, "PermissionRequest", &event);
    kr.pass(Duration::from_secs(1));
    assert_eq!(kr.asks.len(), 1);
    assert_ne!(kr.asks[0].id, first);
}

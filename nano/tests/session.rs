// SPDX-License-Identifier: Apache-2.0

//! Words, files, buttons and taps in a nano and in a pico.

mod editor;

use editor::{Editor, GERMAN, Shared};
use kr_plugin::api::talk::{FileRef, Why};
use kr_plugin::api::{Did, Shown, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;
use std::fmt::Write as _;

const SENT: &str = "/home/me/.kalareach/uploads/todo.txt";

fn open(editor: &Shared, typed: Option<&str>) -> Kr {
    let mut program = program("nano");
    program.typed = typed.map(str::to_owned);
    let reads = editor.clone();
    let kr = Kr::new(kr_nano::plugin(), program)
        .file(SENT, "milk")
        .file("/work/b.txt", "bread")
        .on_type(move |screen, bytes| reads.borrow_mut().reads(screen, bytes));
    let mut kr = kr.start();
    kr.change(|screen| editor.borrow().draw(screen));
    kr
}

fn say(kr: &mut Kr, words: &str, files: &[&str]) -> u64 {
    let file = |path: &&str| FileRef { path: (*path).to_owned(), ..FileRef::default() };
    let files = files.iter().map(file).collect();
    kr.wish(Wish::Say { text: words.to_owned(), files, now: false })
}

fn done(kr: &mut Kr, wish: u64) {
    kr.until("an answer", |kr| kr.did(wish).is_some());
    assert!(matches!(kr.did(wish), Some(Did::Done)), "{:?}", kr.did(wish));
}

fn refused(kr: &mut Kr, wish: u64) -> (Why, String) {
    kr.until("an answer", |kr| kr.did(wish).is_some());
    match kr.did(wish) {
        Some(Did::No { why, text }) => (*why, text.clone()),
        did => panic!("{did:?}"),
    }
}

fn buttons(kr: &Kr) -> Vec<String> {
    let all = kr.shows.commands.iter().flatten();
    all.map(|button| button.id.clone()).collect()
}

#[test]
fn a_nano_on_another_computer_takes_words_and_no_file() {
    let editor = Editor::nano("a.txt").shared();
    let mut program = program("ssh");
    (program.drawn, program.away) = (true, true);
    let reads = editor.clone();
    let kr = Kr::new(kr_nano::plugin(), program)
        .on_type(move |screen, bytes| reads.borrow_mut().reads(screen, bytes));
    let mut kr = kr.start();
    kr.change(|screen| editor.borrow().draw(screen));
    let file = say(&mut kr, "[todo.txt]", &[SENT]);
    assert_eq!(refused(&mut kr, file).0, Why::Unsupported);
    let words = say(&mut kr, "hello", &[]);
    done(&mut kr, words);
}

#[test]
fn words_and_files_go_into_nano() {
    // A nano that puts files into the open one, one that has buffers switched on, and one that asks
    // for them in German.
    // The last one is set up without its key rows.
    for (words, new_buffer, no_keys) in [
        (editor::ENGLISH, false, false),
        (editor::ENGLISH, true, false),
        (GERMAN, false, false),
        (GERMAN, true, false),
        (editor::ENGLISH, false, true),
    ] {
        let disk = vec![(SENT, "milk"), ("/work/b.txt", "bread")];
        let editor = Editor { words, new_buffer, no_keys, disk, ..Editor::nano("a.txt") }.shared();
        let mut kr = open(&editor, None);
        let said = kr.say("hello\nyou");
        done(&mut kr, said);
        assert_eq!(editor.borrow().text(), "hello\ryou");
        // What a person wrote stays as it is, down to the spaces in front.
        let said = say(&mut kr, "[todo.txt]   and\n", &[SENT, "/work/b.txt"]);
        done(&mut kr, said);
        assert_eq!(editor.borrow().files(), ["a.txt", SENT, "/work/b.txt"]);
        assert_eq!(editor.borrow().text(), "bread  and\r");
        let Some(Shown::Rows { first: 1, cursor: true, title, .. }) = &kr.shows.screen else {
            panic!("{:?}", kr.shows.screen)
        };
        assert_eq!(title, "b.txt");
    }
}

/// As under a program that nobody knows to lead to another computer.
#[test]
fn a_file_that_nano_does_not_find_takes_no_words() {
    // The open one has the same name.
    for name in ["a.txt", "/other/todo.txt"] {
        let editor = Editor { new_buffer: true, ..Editor::nano(name) }.shared();
        let mut kr = open(&editor, None);
        let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
        let why = refused(&mut kr, said).1;
        assert_eq!(why, "nano didn't find the file. It may run on another computer.");
        assert_eq!((editor.borrow().text(), editor.borrow().files()), ("", vec![name]));
    }
}

/// The shell would run them.
#[test]
fn words_are_no_command() {
    let editor = Editor::nano("a.txt").shared();
    let mut kr = open(&editor, None);
    editor.borrow_mut().asks = editor::Asks::Command;
    kr.change(|screen| editor.borrow().draw(screen));
    let said = kr.say("date");
    assert_eq!(refused(&mut kr, said).0, Why::NotNow);
    kr.pass(Duration::from_millis(100));
    assert_eq!(buttons(&kr), ["cancel"]);
}

/// The program that nano was started in would run what is for nano.
#[test]
fn nothing_goes_to_the_program_around_nano() {
    let editor = Editor::nano("a.txt").shared();
    let mut program = program("ssh");
    (program.drawn, program.away) = (true, true);
    let mut kr = Kr::new(kr_nano::plugin(), program).start();
    kr.change(|screen| editor.borrow().draw(screen));
    kr.pass(Duration::from_millis(100));
    kr.draw("me@host:~$ ");
    let said = kr.say("rm notes");
    assert_eq!(refused(&mut kr, said).0, Why::NotNow);
    kr.pass(Duration::from_millis(100));
    assert!(matches!(kr.shows.screen, Some(Shown::Plain)));
    assert_eq!(kr.all_typed(), "");
}

/// It would put the file into the one that is open.
#[test]
fn a_nano_with_one_buffer_gets_no_file() {
    let editor = Editor { one_file: true, ..Editor::nano("a.txt") }.shared();
    let mut kr = open(&editor, None);
    let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
    assert_eq!(refused(&mut kr, said).1, "This nano can't open a second file.");
    let said = kr.say("more");
    done(&mut kr, said);
    assert_eq!((editor.borrow().text(), editor.borrow().files()), ("more", vec!["a.txt"]));
}

/// The first letter would be the answer, and the rest the name of the file or the shell's.
#[test]
fn only_a_yes_or_a_no_answers_whether_to_save() {
    for no_keys in [false, true] {
        let editor = Editor { modified: true, no_keys, ..Editor::nano("a.txt") }.shared();
        let mut kr = open(&editor, Some("nano"));
        let exit = kr.run("exit", None);
        done(&mut kr, exit);
        for words in ["no, wait", "yes please", "notes"] {
            let said = kr.say(words);
            assert_eq!(refused(&mut kr, said).0, Why::NotNow, "{words}");
        }
        assert_eq!(kr.all_typed(), "\x18");
        // A button of the text, and a page of it, are too late now. nano takes the key for a page
        // for a yes.
        let late = kr.run("find", Some("function"));
        assert_eq!(refused(&mut kr, late).0, Why::NotNow);
        let page = kr.wish(Wish::Scroll { rows: -40 });
        assert_eq!(refused(&mut kr, page).0, Why::NotNow);
        let yes = kr.say("Yes");
        done(&mut kr, yes);
        // Tapped twice, and it asks for the name by now.
        let again = kr.run("yes", None);
        assert_eq!(refused(&mut kr, again).0, Why::NotNow);
        // Another name takes the place of the old one.
        let name = kr.say("b.txt");
        done(&mut kr, name);
        assert_eq!(editor.borrow().files(), ["b.txt"]);
        assert!(editor.borrow().gone && !editor.borrow().discarded);
    }
}

#[test]
fn a_stop_ends_the_way_to_the_new_file() {
    let editor = Editor { modified: true, ..Editor::pico("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "[todo.txt]", &[SENT]);
    refused(&mut kr, said);
    // pico asks nothing any more, as while a slow disk writes.
    editor.borrow_mut().slow = true;
    let opens = kr.run("save-open", None);
    let stop = kr.wish(Wish::Stop);
    kr.until("an answer", |kr| kr.did(stop).is_some());
    assert!(matches!(kr.did(stop), Some(Did::Plain)));
    assert_eq!(refused(&mut kr, opens).0, Why::NotNow);
    assert!(kr.at_prompt.is_none());
}

#[test]
fn a_file_for_a_pico_starts_it_again() {
    let editor = Editor::pico("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
    assert!(editor.borrow().gone);
    assert_eq!(kr.did(said).map(|_| ()), None, "answered before the file is open");
    assert_eq!(kr.starts_again().as_deref(), Some(SENT));
    // The second one is another pico, which the person has started.
    for name in ["", "b.txt"] {
        *editor.borrow_mut() = Editor::pico(name);
        kr.change(|screen| editor.borrow().draw(screen));
        kr.pass(Duration::from_millis(100));
        assert_eq!(editor.borrow().text(), "", "typed before the file was there");
    }
    *editor.borrow_mut() = Editor::pico(SENT);
    kr.change(|screen| editor.borrow().draw(screen));
    done(&mut kr, said);
    assert_eq!(editor.borrow().text(), "buy");
}

#[test]
fn a_pico_with_changes_is_saved_only_when_a_person_says_so() {
    let editor = Editor { modified: true, ..Editor::pico("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
    assert_eq!(refused(&mut kr, said).0, Why::Held);
    assert_eq!(kr.all_typed(), "");
    assert!(kr.at_prompt.is_none());
    assert_eq!(buttons(&kr)[0], "save-open");

    // The offer outlives this instance.
    kr.restart();
    kr.pass(Duration::from_millis(100));
    assert_eq!(buttons(&kr)[0], "save-open");
    // A save that fails leaves the file open, and the message waits on.
    editor.borrow_mut().cannot_save = true;
    let opens = kr.run("save-open", None);
    assert_eq!(refused(&mut kr, opens).1, "nano couldn't save the file.");
    assert!(kr.at_prompt.is_none());
    assert_eq!(buttons(&kr)[0], "save-open");

    editor.borrow_mut().cannot_save = false;
    let opens = kr.run("save-open", None);
    assert!(editor.borrow().gone);
    assert_eq!(kr.starts_again().as_deref(), Some(SENT));
    *editor.borrow_mut() = Editor::pico(SENT);
    kr.change(|screen| editor.borrow().draw(screen));
    done(&mut kr, opens);
    assert_eq!(editor.borrow().text(), "buy");
    assert_eq!(buttons(&kr)[0], "save");
}

/// The person deletes the message while pico is being left for it.
#[test]
fn nothing_starts_for_a_message_that_was_deleted() {
    let editor = Editor { modified: true, ..Editor::pico("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
    refused(&mut kr, said);
    editor.borrow_mut().slow = true;
    let opens = kr.run("save-open", None);
    let deleted = kr.run("forget", None);
    done(&mut kr, deleted);
    assert_eq!(refused(&mut kr, opens).0, Why::NotNow);
    assert!(kr.at_prompt.is_none());
}

#[test]
fn a_message_that_was_deleted_takes_its_button_with_it() {
    let editor = Editor { modified: true, ..Editor::pico("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "", &[SENT]);
    refused(&mut kr, said);
    let deleted = kr.run("forget", None);
    done(&mut kr, deleted);
    assert_eq!(buttons(&kr)[0], "save");
}

/// `git commit` would go on with half a message.
#[test]
fn a_pico_that_another_program_started_is_not_left() {
    for modified in [false, true] {
        let editor = Editor { modified, ..Editor::pico("COMMIT_EDITMSG") }.shared();
        let mut kr = open(&editor, None);
        let said = say(&mut kr, "[todo.txt]", &[SENT]);
        let why = refused(&mut kr, said);
        assert_eq!(why, (Why::Unsupported, "This nano can't open a second file.".to_owned()));
        assert_eq!(kr.all_typed(), "");
        let said = kr.say("more");
        done(&mut kr, said);
        assert_eq!(editor.borrow().text(), "more");
    }
}

#[test]
fn a_picture_is_no_text() {
    let editor = Editor::pico("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    kr.files.insert(SENT.to_owned(), b"\x89PNG\0\0".to_vec());
    let said = say(&mut kr, "", &[SENT]);
    assert_eq!(refused(&mut kr, said).1, "nano can only open text files.");
    // One that is gone by now doesn't end what is open either.
    kr.files.remove(SENT);
    let said = say(&mut kr, "", &[SENT]);
    assert_eq!(refused(&mut kr, said).0, Why::NotNow);
    assert!(!editor.borrow().gone);
}

#[test]
fn a_button_is_for_what_nano_asks_now() {
    let editor = Editor { modified: true, ..Editor::nano("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let exit = kr.run("exit", None);
    done(&mut kr, exit);
    kr.pass(Duration::from_millis(100));
    assert_eq!(buttons(&kr), ["yes", "no", "cancel"]);
    let cancel = kr.run("cancel", None);
    done(&mut kr, cancel);
    kr.pass(Duration::from_millis(100));
    assert_eq!(buttons(&kr)[0], "save");
    let find = kr.run("find", Some("a\x1bb"));
    done(&mut kr, find);
    assert!(kr.all_typed().ends_with("\x17ab\r"), "{:?}", kr.all_typed());
}

#[test]
fn a_tap_moves_the_cursor() {
    let editor = Editor::nano("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    let said = kr.say("one\ntwo\nthree");
    done(&mut kr, said);
    let before = kr.all_typed().len();
    // Past the end of the line it stays on it.
    let tap = kr.wish(Wish::MoveTo { picture: 0, row: 1, col: 9 });
    done(&mut kr, tap);
    assert_eq!(&kr.all_typed()[before..], "\x1b[A\x1b[A\x01\x1b[C\x1b[C\x1b[C");
    let before = kr.all_typed().len();
    let down = kr.wish(Wish::Scroll { rows: 2 });
    done(&mut kr, down);
    assert_eq!(&kr.all_typed()[before..], "\x1b=\x1b=");
    // nano is about to put the cursor back from its last rows.
    let before = kr.all_typed().len();
    kr.change(|screen| screen.cursor = (21, 0));
    let tap = kr.wish(Wish::MoveTo { picture: 0, row: 1, col: 0 });
    kr.pass(Duration::from_millis(50));
    assert!(kr.did(tap).is_none());
    kr.change(|screen| screen.cursor = (2, 0));
    done(&mut kr, tap);
    assert_eq!(&kr.all_typed()[before..], "\x1b[A\x01");
}

/// One without its title, as `set zero` has it, is any program on a screen.
#[test]
fn a_nano_without_a_title_is_shown_as_it_is() {
    let editor = Editor::nano("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    kr.draw("just text");
    kr.pass(Duration::from_millis(100));
    assert!(matches!(kr.shows.screen, Some(Shown::Plain)));
    let said = kr.say("more");
    assert!(matches!(kr.did(said), Some(Did::Plain)));
}

/// The buttons in each state, held against rows.txt, so that a change of any of them shows there. The
/// demo of KalaReach's apps is made of that file. Run with `KR_BLESS=1` to write it again.
#[test]
fn offers_in_each_state_what_the_file_says() {
    let mut text = String::new();
    let mut kr = open(&Editor::nano("a.txt").shared(), None);
    kr.pass(Duration::from_millis(500));
    row(&mut text, "open", &kr);

    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rows.txt");
    if std::env::var_os("KR_BLESS").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(file).unwrap_or_default());
}

fn row(text: &mut String, state: &str, kr: &Kr) {
    let mut buttons = kr.shows.commands.clone().unwrap();
    buttons.sort_by_key(|button| button.order);
    writeln!(text, "== {state}").unwrap();
    for button in buttons {
        writeln!(text, "{}", serde_json::to_string(&button).unwrap()).unwrap();
    }
}

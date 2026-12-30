// SPDX-License-Identifier: Apache-2.0

//! Words, files, buttons and taps in a nano and in a pico.

mod editor;

use editor::{Editor, GERMAN, Shared};
use kr_plugin::api::talk::{FileRef, Why};
use kr_plugin::api::{Did, Shown, Wish};
use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;

const SENT: &str = "/home/me/.kalareach/uploads/todo.txt";

fn open(editor: &Shared, typed: Option<&str>) -> Kr {
    let mut program = program("nano");
    program.typed = typed.map(str::to_owned);
    let reads = editor.clone();
    let kr = Kr::new(kr_nano::plugin(), program)
        .file(SENT, "milk")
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
    for (words, new_buffer) in
        [(editor::ENGLISH, false), (editor::ENGLISH, true), (GERMAN, false), (GERMAN, true)]
    {
        let editor = Editor { words, new_buffer, ..Editor::nano("a.txt") }.shared();
        let mut kr = open(&editor, None);
        let said = kr.say("hello\nyou");
        done(&mut kr, said);
        assert_eq!(editor.borrow().text(), "hello\ryou");
        let said = say(&mut kr, "[todo.txt] buy", &[SENT, "/work/b.txt"]);
        done(&mut kr, said);
        assert_eq!(editor.borrow().files(), ["a.txt", SENT, "/work/b.txt"]);
        assert_eq!(editor.borrow().text(), "buy");
        let Some(Shown::Rows { first: 1, cursor: true, title, .. }) = &kr.shows.screen else {
            panic!("{:?}", kr.shows.screen)
        };
        assert_eq!(title, "b.txt");
    }
}

#[test]
fn a_file_for_a_pico_starts_it_again() {
    let editor = Editor::pico("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    let said = say(&mut kr, "[todo.txt] buy", &[SENT]);
    assert!(editor.borrow().gone);
    assert_eq!(kr.did(said).map(|_| ()), None, "answered before the file is open");
    assert_eq!(kr.starts_again().as_deref(), Some(SENT));
    *editor.borrow_mut() = Editor::pico("");
    kr.change(|screen| editor.borrow().draw(screen));
    kr.pass(Duration::from_millis(100));
    assert_eq!(editor.borrow().text(), "", "typed before the file was there");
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
}

#[test]
fn a_button_is_for_what_nano_asks_now() {
    let editor = Editor { modified: true, ..Editor::nano("a.txt") }.shared();
    let mut kr = open(&editor, Some("nano"));
    let exit = kr.run("exit", None);
    done(&mut kr, exit);
    kr.pass(Duration::from_millis(100));
    assert_eq!(buttons(&kr), ["yes", "no", "cancel"]);
    let said = kr.say("[x]");
    done(&mut kr, said);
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
}

/// One without its title, as `set zero` has it, is any program on a screen.
#[test]
fn a_nano_without_a_title_is_shown_as_it_is() {
    let editor = Editor::nano("a.txt").shared();
    let mut kr = open(&editor, Some("nano"));
    kr.draw("just text");
    assert!(matches!(kr.shows.screen, Some(Shown::Plain)));
    let said = kr.say("more");
    assert!(matches!(kr.did(said), Some(Did::Plain)));
}

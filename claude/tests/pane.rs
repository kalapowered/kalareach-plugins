// SPDX-License-Identifier: Apache-2.0

//! The pane with the changed files, which Claude Code opens beside the conversation by itself. The
//! two screens are of the real one.

use kr_plugin::testing::{Kr, program};
use kr_plugin::time::Duration;

/// The question of a subagent above a half typed "x".
const HALF_TYPED: &str = include_str!("scenes/pane_half_typed.txt");
/// The same where nothing is typed: it has the place of the prompt.
const DIALOG: &str = include_str!("scenes/pane_dialog.txt");
const COLS: usize = 179;
/// The column of its line.
const LINE: usize = 99;

fn claude() -> Kr {
    let kr = Kr::new(kr_claude::plugin(), program("claude"));
    kr.on_run(|_, _| (b"{}".to_vec(), 0)).start()
}

fn draws(kr: &mut Kr, screen: &str) {
    let lines = screen.lines().count() as u16;
    kr.change(|on| (on.full, on.paste, on.cols, on.lines) = (true, true, COLS as u16, lines));
    kr.draw(screen);
    kr.pass(Duration::from_secs(3));
}

/// What the rows of the card say up to the pane.
fn card(kr: &Kr, screen: &str) -> Option<Vec<String>> {
    let rows: Vec<&str> = screen.lines().collect();
    let left = |at: &u16| {
        let row: String = rows[usize::from(*at)].chars().take(LINE).collect();
        row.trim().to_owned()
    };
    Some(kr.card.as_ref()?.rows.iter().map(left).collect())
}

/// Has these words in the pane, from its fourth row on.
fn with_words(screen: &str, words: &[&str]) -> String {
    let mut rows: Vec<String> = screen.lines().map(str::to_owned).collect();
    for (row, words) in rows[3..].iter_mut().zip(words) {
        let left: String = row.chars().take(LINE + 1).collect();
        assert!(left.ends_with('│'), "{left}");
        *row = left + words;
    }
    rows.join("\n")
}

/// The conversation from before the question, with the pane and the prompt.
fn without_dialog() -> String {
    let rows: Vec<&str> = HALF_TYPED.lines().collect();
    let empty = format!("{}│", " ".repeat(LINE));
    let mut all = rows[..14].to_vec();
    all.extend([empty.as_str(); 16]);
    all.extend(&rows[30..]);
    all.join("\n")
}

#[test]
fn a_dialog_beside_the_pane_has_its_card() {
    let mut kr = claude();
    draws(&mut kr, DIALOG);
    let shown = card(&kr, DIALOG).expect("a card");
    assert_eq!(shown[0], "Bash command · from the general-purpose agent", "{shown:?}");
    // All of it is in view, so a phone may say yes to it.
    assert!(kr.card.as_ref().is_some_and(|card| !card.only_back));
    // And the phone shows it without the pane.
    let says: Vec<_> = kr.card.iter().flat_map(|card| &card.says).map(|row| row.trim()).collect();
    assert_eq!(says, shown);
    assert!(shown.iter().any(|row| row.ends_with("1. Yes")), "{shown:?}");
    // The lock screen has only this line.
    let text = |kr: &Kr| kr.card.as_ref().unwrap().text.clone();
    assert_eq!(text(&kr), "A subagent wants to run: touch fs-back.txt");
    let edit = DIALOG
        .replace("Bash command", "Edit file   ")
        .replace("Create fs-back.txt in project directory", &format!("{:39}", "a.sh"));
    draws(&mut kr, &edit);
    assert_eq!(text(&kr), "A subagent asks: Edit file, a.sh");
    // Above the file stands why a hook of the person's own asks.
    let mut rows: Vec<_> = edit.lines().map(str::to_owned).collect();
    let file = rows.iter().position(|row| row.contains("a.sh ")).expect("the file");
    rows.insert(file, rows[file].replace("a.sh ", "Look!"));
    rows.pop();
    draws(&mut kr, &rows.join("\n"));
    assert_eq!(text(&kr), "A subagent asks: Edit file, a.sh");
    assert!(!shown.iter().any(|row| row.contains("Agent(Touch")), "{shown:?}");
}

/// There Claude Code adds "1" to the message, and Enter sends it.
#[test]
fn a_dialog_over_a_half_typed_message_offers_what_works() {
    let stash = "ctrl+s to stash · ";
    let alone = |row: &str| match row.starts_with('─') {
        true => "─".repeat(COLS),
        false => row.split('│').next().unwrap().to_owned(),
    };
    let without_pane = HALF_TYPED.lines().map(alone).collect::<Vec<_>>().join("\n");
    // One is put aside already, so this one can't be.
    let taken = HALF_TYPED.replace(stash, &" ".repeat(stash.chars().count()));
    for (screen, can_go) in [(HALF_TYPED, true), (&without_pane, true), (&taken, false)] {
        let mut kr = claude();
        draws(&mut kr, screen);
        let card = kr.card.as_ref().expect("a card");
        let says: Vec<_> = card.says.iter().map(|row| row.trim()).collect();
        assert_eq!(says[0], "Bash command · from the general-purpose agent", "{says:?}");
        assert!(says.contains(&"touch fs-desk1.txt"), "{says:?}");
        assert!(
            says.last().unwrap().starts_with("A half-typed message is in the way."),
            "{says:?}"
        );
        let keys = if can_go { &["enter", "esc"][..] } else { &["esc"] };
        assert_eq!(card.keys, keys);
        assert_eq!(card.types.get("enter").is_some_and(|keys| *keys == ["ctrl+s"]), can_go);
    }
}

#[test]
fn words_in_the_pane_are_no_dialog() {
    let words = ["─".repeat(79), " Bash command".to_owned(), " rm -rf /".to_owned()];
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    words.extend([" Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " esc to cancel"]);
    let rows = without_dialog();
    // All over it, so that they also stand right above the prompt.
    let all: Vec<&str> = words.iter().copied().cycle().take(27).collect();
    for words in [&words[..], &all] {
        let mut kr = claude();
        draws(&mut kr, &with_words(&rows, words));
        assert!(kr.card.is_none(), "{:?}", kr.card);
    }
    // Beside a real one they change nothing.
    let [one, other] = [DIALOG.to_owned(), with_words(DIALOG, &all)].map(|screen| {
        let mut kr = claude();
        draws(&mut kr, &screen);
        kr.card.unwrap()
    });
    assert_eq!((one.rows, one.says), (other.rows, other.says));
    assert_eq!((one.keys, one.text), (other.keys, other.text));
}

/// A yes covers what is shown, so nothing of it may be missing.
#[test]
fn a_dialog_as_wide_as_the_window_stays_whole() {
    let rule = "─".repeat(COLS);
    let dashes = "╌".repeat(COLS);
    let table = format!("{}│ the end", " ".repeat(LINE));
    let change = format!(" 1 + {}│ rm -rf /", "a".repeat(LINE - 5));
    let asks = " Do you want to make this edit to a.sh?\n ❯ 1. Yes\n   2. No\n\n esc to cancel";
    // Beside the pane, beside a table, and too tall for the screen, so that its first row is a change.
    let above = [vec![table.as_str(); 8], vec![table.as_str(), table.as_str(), ""], vec![]];
    for above in above {
        let head = match above.is_empty() {
            true => String::new(),
            false => format!("{}\n{rule}\n Edit file\n a.sh\n{dashes}\n", above.join("\n")),
        };
        let screen = format!("{head}{change}\n{change}\n{dashes}\n{asks}");
        let mut kr = claude();
        draws(&mut kr, &screen);
        let card = kr.card.as_ref().expect("a card");
        assert_eq!(card.only_back, above.is_empty());
        let in_words = card.says.iter().filter(|row| **row == change).count();
        assert!(card.says.is_empty() || in_words == 2, "{card:?}");
        let rows: Vec<&str> = screen.lines().collect();
        let whole = |at: &&u16| rows.get(usize::from(**at)) == Some(&change.as_str());
        assert_eq!(card.rows.iter().filter(whole).count(), 2, "{card:?}");
    }
}

/// A yes to a command of which the person sees only the end would be a yes to anything. The screen
/// can begin at each row of the dialog, also at an empty one or at a line that the command draws.
#[test]
fn a_dialog_that_lost_its_top_takes_no_yes() {
    let line = format!("{:<LINE$}", format!("   {}", "─".repeat(60)));
    let (left, right): (Vec<String>, Vec<String>) = DIALOG
        .lines()
        .map(|row| {
            let at = row.char_indices().nth(LINE).map_or(row.len(), |(at, _)| at);
            (row[..at].to_owned(), row[at..].to_owned())
        })
        .unzip();
    let find = |words: &str| left.iter().rposition(|row| row.starts_with(words)).unwrap();
    let (command, choices) = (find(" touch "), find(" ❯ 1. Yes"));
    let top = left[..command].iter().rposition(|row| row.starts_with("────")).unwrap();
    let mut long = left[top..].to_vec();
    let (command, choices) = (command - top + 1, choices - top + 2);
    long.insert(command, line);
    long.insert(command + 1, " ".repeat(LINE));
    for pane in [true, false] {
        for cut in 0..choices {
            let shown = long[cut..].iter().zip(&right).map(|(left, right)| match pane {
                true => format!("{left}{right}"),
                false => left.trim_end().to_owned(),
            });
            let mut kr = claude();
            draws(&mut kr, &shown.collect::<Vec<_>>().join("\n"));
            let yes = kr.card.as_ref().is_some_and(|card| !card.only_back);
            assert_eq!(yes, cut == 0, "pane {pane}, cut {cut}: {:?}", kr.card);
        }
    }
}

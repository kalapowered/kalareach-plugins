// SPDX-License-Identifier: Apache-2.0

//! What to call a menu of Codex's that no request of its server explains: the update offer, folder
//! trust, sign-in and the like, and where its dialog begins. The phone shows that piece of the screen
//! with its keys.

use kr_plugin::View;
use kr_plugin::api::Card;
use kr_plugin::text::dialog_keys;
use std::collections::BTreeMap;

/// What the card of the update offer is called.
pub const UPDATE: &str = "Codex offers an update.";
/// What Codex writes while it updates itself.
const UPDATING: &str = "Updating Codex via";
/// Where the API key is typed, which takes words and keeps them as the key.
const API_KEY: &str = "Paste or type your API key";

/// Words on the screen, and what to call it.
const KNOWN: [(&str, &str); 13] = [
    // Not its title, which a note in the conversation repeats.
    ("Skip until next version", UPDATE),
    ("Trust this folder?", "Codex asks whether you trust this folder."),
    // The steps of the first start. A sign-in through the browser ends at an address of the
    // computer, which a phone can't open: Codex's other way works from anywhere. These two come
    // before "Sign in with", which both screens say too.
    (CODE, "Open the link and enter the code. Codex goes on by itself."),
    (
        BROWSER,
        "Finish in the browser on the computer. To use this phone instead, press Esc, then Sign in \
         with a device code.",
    ),
    (API_KEY, "Open Terminal to type your API key."),
    ("Sign in with", "Codex needs you to sign in. From a phone, choose Sign in with Device Code."),
    ("Sign in another way", "Codex needs you to sign in."),
    ("Hooks need review", "Codex asks you to look at new hooks."),
    ("Lifecycle hooks from config", "Codex shows its hooks."),
    ("Approaching rate limits", "Codex says that you are near your usage limit."),
    ("reached your workspace", "Codex says that your workspace reached its limit."),
    ("Resume a previous session", "Codex shows its list of conversations."),
    ("is no longer available", "Codex says that your model is gone."),
];

/// Codex waits while the person signs in somewhere else: with a code, or in a browser.
const CODE: &str = "Enter this one-time code";
const BROWSER: &str = "Finish signing in via your browser";

/// The first screen of a sign-in, by the numbers that Codex takes for its three ways.
const SIGN_IN: [&str; 3] =
    ["1. Sign in with ChatGPT", "2. Sign in with Device Code", "3. Sign in another way"];

/// The numbers that the buttons of our card for it type. The way that works from a phone comes
/// first; Codex lists the browser first, which a phone can't finish.
const SIGN_IN_KEYS: [(&str, &str); 3] = [("1", "2"), ("2", "1"), ("3", "3")];

/// What our card for the sign-in screen says, or none where that reads otherwise than we know. Codex
/// asks to press Enter there, which keeps the screen's numbers off a card.
fn sign_in(rows: &[String]) -> Option<Vec<String>> {
    let choice = |row: &String| row.trim_start_matches(['›', ' ']).trim_end().to_owned();
    let end = rows.iter().rposition(|row| row.trim() == "Press enter to continue")?;
    let first = rows[..end].iter().rposition(|row| choice(row) == SIGN_IN[0])?;
    let numbered = rows[first..end].iter().map(choice);
    let numbered = numbered.filter(|row| row.starts_with(|c: char| c.is_ascii_digit()));
    if !numbered.eq(SIGN_IN) {
        return None;
    }
    // What went wrong with a sign-in stands below the menu.
    let error = rows[end + 1..].iter().map(|row| row.trim()).filter(|row| !row.is_empty());
    let mut card: Vec<String> = error.map(str::to_owned).collect();
    // Behind the third may be more than an API key, and then a list to choose from.
    let more = rows[first..end].iter().any(|row| row.contains("another provider"));
    let third = if more {
        ["  3. Use an API key or another provider", "     You choose which on the next screen"]
    } else {
        ["  3. Use an OpenAI API key", "     You type the key in Terminal"]
    };
    let ours = [
        "› 1. Sign in with a device code",
        // OpenAI has it off until a person or their workspace turns it on.
        "     A one-time code, which ChatGPT's security settings have to allow",
        "  2. Sign in with ChatGPT",
        "     In the browser on the computer",
    ];
    card.extend(ours.into_iter().chain(third).map(str::to_owned));
    Some(card)
}

/// The card for what waits on this screen of Codex's. `waits` is what to call it.
pub fn card(view: &View, waits: &str) -> Option<Card> {
    let screen = view.text_rows();
    let dialog = dialog(&screen);
    let first = screen.len() - dialog.len();
    let rows = marked(dialog);
    let mut card = Card {
        picture: view.picture(),
        // The empty ones too: words that come up in one of them make it another question, and only
        // these rows are compared before a key goes in.
        rows: (first..screen.len()).filter_map(|at| u16::try_from(at).ok()).collect(),
        says: shown(&unbroken(&rows, view.cols())),
        text: waits.to_owned(),
        keys: dialog_keys(&rows),
        types: BTreeMap::new(),
        only_back: !top_in_view(&screen) || only_back(&screen),
        page: None,
    };
    if card.says.is_empty() {
        return None;
    }
    if let Some(ours) = sign_in(&rows) {
        // Nothing is allowed by it, so nobody has to read the screen's top first.
        (card.says, card.only_back) = (shown(&ours), false);
        card.text = "Codex needs you to sign in.".to_owned();
        card.keys = SIGN_IN_KEYS.map(|(ours, _)| ours.to_owned()).to_vec();
        let types = SIGN_IN_KEYS.map(|(ours, codexs)| (ours.to_owned(), vec![codexs.to_owned()]));
        card.types = types.into();
    } else if let Some(digit) = confirms(&rows) {
        let enter = "enter".to_owned();
        card.types = [(digit.to_string(), vec![digit.to_string(), enter])].into();
    } else if waits == UPDATE && card.keys.iter().any(|key| key.parse::<u8>().is_ok()) {
        // Its mark stands on the update when it comes up, and somebody who only wants it gone would
        // take that with Enter. Each choice has a button of its own.
        card.keys.retain(|key| !["enter", "up", "down", "left", "right"].contains(&&**key));
    }
    Some(card)
}

/// The rows with each paragraph in one, where Codex broke it only because its terminal is this wide:
/// the next word had no room. A phone breaks it anew.
fn unbroken(rows: &[String], cols: usize) -> Vec<String> {
    // Codex leaves this much free at the right.
    const MARGIN: usize = 2;
    let indent = |row: &str| row.len() - row.trim_start().len();
    let mut whole: Vec<String> = Vec::new();
    let mut above = String::new();
    for row in rows {
        let next = row.split_whitespace().next().unwrap_or_default();
        let full = above.trim_end().chars().count() + 1 + next.chars().count() + MARGIN > cols;
        // An entry of a list starts a row of its own, however long the one above it is.
        let prose = next.starts_with(char::is_alphabetic) && above.trim().contains(' ');
        match whole.last_mut() {
            Some(last) if full && prose && indent(row) == indent(&above) => {
                last.truncate(last.trim_end().len());
                last.push(' ');
                last.push_str(row.trim_start());
            }
            _ => whole.push(row.clone()),
        }
        above.clone_from(row);
    }
    whole
}

/// Rows in place of the screen's, which has none that are empty on a card.
fn shown(rows: &[String]) -> Vec<String> {
    rows.iter().filter(|row| !row.trim().is_empty()).cloned().collect()
}

/// On such a screen only Esc does anything, although its two steps have numbers.
fn only_back(rows: &[String]) -> bool {
    rows.iter().any(|row| row.contains(CODE) || row.contains(BROWSER))
}

/// Entries that Codex lets no digit alone take, so that no stray reply of a terminal can say yes:
/// the digit only moves the mark to them. The same in every version that writes them so.
const NEEDS_ENTER: [&str; 7] = [
    "Trust and continue",
    "Trust all and continue",
    "Use non-admin sandbox",
    "Use Codex with non-admin sandbox",
    "Acknowledge findings and continue",
    "Update and exit",
    "Discard and exit",
];

/// The digit of such an entry on these rows. Enter has to follow it, so that its button does what
/// it says.
fn confirms(rows: &[String]) -> Option<char> {
    rows.iter().find_map(|row| {
        let row = row.trim_start_matches(|c: char| c.is_whitespace() || c == '›');
        let digit = row.chars().next().filter(char::is_ascii_digit)?;
        let label = row[1..].strip_prefix(". ")?;
        let named = NEEDS_ENTER.iter().any(|entry| {
            // Alone, or before what it says about itself.
            let rest = label.strip_prefix(entry);
            rest.is_some_and(|rest| {
                rest.is_empty() || rest.starts_with("  ") || rest.starts_with(" (")
            })
        });
        named.then_some(digit)
    })
}

/// The sign-in screens mark the chosen line with ">", where Codex elsewhere and the phone's buttons
/// have "›".
fn marked(rows: &[String]) -> Vec<String> {
    let mark = |row: &String| match row.strip_prefix("> ") {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => format!("› {rest}"),
        _ => row.clone(),
    };
    rows.iter().map(mark).collect()
}

/// Titles of the dialogs that Codex opens below a conversation, whole and as they begin. Where one
/// of them stands, it is sure where a dialog begins.
const TITLES: [&str; 22] = [
    "Select Model",
    "Select Model and Effort",
    "Select Approval Mode",
    "Select a review preset",
    "Select a base branch",
    "Select a commit to review",
    "Select Syntax Theme",
    "Update Model Permissions",
    "Enable full access?",
    "Approaching rate limits",
    "Implement this plan?",
    "Use this reset?",
    "Usage limit resets",
    "Skills",
    "Hooks",
    "Apps",
    "Plugins",
    "Subagents",
    "Experimental features",
    "Configure Status Line",
    "Archive this session?",
    "Delete this session?",
];
const BEGINNINGS: [&str; 3] =
    ["Would you like to ", "Do you want to approve ", "Select Reasoning Level for "];
/// A form, and a question: "Field 1/2", "Question 1/1".
const NUMBERED: [&str; 2] = ["Field ", "Question "];

/// The row of the dialog's title. Codex writes it two columns in, below two empty rows or at the top
/// of the screen. The first such row, so that nothing below a dialog's own title can cut it.
fn title(rows: &[String]) -> Option<usize> {
    rows.iter().enumerate().position(|(at, row)| {
        let Some(row) = row.strip_prefix("  ").map(str::trim_end) else { return false };
        let numbered = |word: &&str| {
            let rest = row.strip_prefix(word);
            rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        };
        rows[..at].iter().rev().take(2).all(|above| above.trim().is_empty())
            && (TITLES.contains(&row)
                || BEGINNINGS.iter().any(|words| row.starts_with(words))
                || NUMBERED.iter().any(numbered))
    })
}

/// What a card shows of the screen: the dialog where it is sure where that begins, and else all.
fn dialog(rows: &[String]) -> &[String] {
    &rows[title(rows).unwrap_or(0)..]
}

/// Whether the top of what waits is on the screen. It is below an empty row, under a title that we
/// know, or below the conversation, whose rows alone start in the first column. A dialog that fills
/// the screen has none of these, and may have lost its top.
fn top_in_view(rows: &[String]) -> bool {
    // A dialog marks the chosen line and says that there is more there.
    let above = |row: &String| row.starts_with(|c: char| !c.is_whitespace() && !"›↑↓".contains(c));
    rows.first().is_none_or(|row| row.trim().is_empty())
        || title(rows).is_some()
        || rows.iter().any(above)
}

/// Pages that the person opened at the desk to read: the transcript and the changes.
const READING: [&str; 2] = ["T R A N S C R I P T", "D I F F"];

/// Whether Codex's box for a message is on the screen, so that words typed now go into it. Its
/// update offer, whether to trust the folder, a sign-in and its lists hide the cursor, or have no
/// box, and may answer to Enter. `cursor` is the row of the cursor, where it shows.
pub fn takes_words(rows: &[String], cursor: Option<usize>) -> bool {
    // A box that asks for a name or a goal says how to leave it. In vim's other modes letters
    // are commands: the mode stands apart, so that such a word in a title is not it.
    let dialog = |row: &String| {
        let apart = format!("  {}", row.trim());
        ["esc back", "esc normal mode"].iter().any(|how| row.contains(how))
            || ["  NORMAL", "  REPLACE"].iter().any(|mode| apart.contains(mode))
    };
    let Some(cursor) = cursor else { return false };
    // What is written in the box may say anything: only what stands above and below it counts.
    the_box(rows, Some(cursor)).is_some_and(|at| {
        let below = rows.iter().skip(cursor.max(at) + 1);
        !below.clone().any(dialog) && !rows[..at].iter().chain(below).any(|r| r.contains(API_KEY))
    })
}

/// Whether Codex's box is empty, with the cursor in it: it then shows words of its own, faint.
/// Only then are words typed now all that it holds, so that Enter sends nothing else and they can
/// be taken back.
pub fn box_is_empty(rows: &[String], cursor: (usize, usize), faint: bool) -> bool {
    // The mark and a space stand before the first letter. Without the cursor's help a numbered
    // line is no box: an empty one never starts so.
    cursor.1 == 2
        && the_box(rows, None) == Some(cursor.0)
        && (faint || rows[cursor.0].contains(PLACEHOLDER))
}

/// Codex's words in its empty box.
const PLACEHOLDER: &str = "Ask Codex to do anything";

/// Codex's commands, as 0.179 has them.
const COMMANDS: &str = "agents app approve apps archive btw cd clean clear compact config copy \
    cwd daemon daybreak debug-config debug-m-drop debug-m-update delete diff dot exit experimental \
    export feedback fork goal hooks ide import init keymap logout mcp memories mention model new \
    permissions persistent pet pets plan plugins presets ps pwd quit raw rc recap remote rename \
    resume review rollout setup-default-sandbox side skills status statusline stop subagents \
    test-approval theme title tui usage vim voice warnings worktree";

/// Why words can't go into Codex's box, where its Enter would do something else than they say: a
/// line that starts with "!" runs as a command without asking, and a command's name that isn't
/// whole picks one from a list.
pub fn cant_type(words: &str) -> Option<&'static str> {
    if words.starts_with('!') {
        return Some("Codex runs a line that starts with ! as a command. Type it in Terminal.");
    }
    let name = words.strip_prefix('/')?;
    // "/tmp/notes is empty" names a path.
    let first = name.split_whitespace().next().unwrap_or_default();
    let command = !first.contains('/');
    let whole = COMMANDS.split_whitespace().any(|known| known == name);
    (command && !whole)
        .then_some("Send a Codex command alone and in full, like /status, or type it in Terminal.")
}

/// Whether a turn runs: Codex then says how to stop it, offers to queue what is typed, or spins in
/// the window's title. An approval can appear at any moment of it.
pub fn works(rows: &[String], cursor: Option<usize>, title: Option<&str>) -> bool {
    let title = title.unwrap_or_default();
    if title.contains("Action Required")
        || rows.iter().any(|row| row.starts_with(['•', '◦']) && row.contains(" to interrupt)"))
    {
        return true;
    }
    // It spins and offers to queue also until its tool servers have started. One that never does
    // takes a minute, and Codex takes words all that time.
    if is_new(rows, cursor) || is_over(rows, cursor) {
        return false;
    }
    // The offer to queue stands below the box, whose words may say the same.
    let below = cursor.map_or(0, |at| at + 1);
    title.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
        || rows.iter().skip(below).any(|row| row.contains("to queue message"))
}

/// Whether nothing has been said yet: Codex's heading is there, and nothing between it and the box.
fn is_new(rows: &[String], cursor: Option<usize>) -> bool {
    let Some(at) = the_box(rows, cursor) else { return false };
    let above = &rows[..at];
    let heading = above.iter().rposition(|row| row.contains(">_ OpenAI Codex"));
    let said = |row: &String| row.starts_with(['›', '»', '•', '◦', '■', '⚠', '✗', '✔', '>']);
    heading.is_some_and(|at| !above[at + 1..].iter().any(said))
}

/// Whether the last thing above the box says how long a turn took: "Worked for 3s • 7:46 PM".
fn is_over(rows: &[String], cursor: Option<usize>) -> bool {
    let Some(at) = the_box(rows, cursor) else { return false };
    let line = |c: char| c == '─' || c.is_whitespace();
    let last =
        rows[..at].iter().rev().map(|row| row.trim_matches(line)).find(|row| !row.is_empty());
    let took = last.and_then(|row| row.strip_prefix("Worked for "));
    took.is_some_and(|took| {
        let first = took.split_whitespace().next().unwrap_or_default();
        // "<1s" for a turn that took less than a second.
        let first = first.trim_start_matches('<');
        let (number, unit) = first.split_at(first.len().saturating_sub(1));
        number.parse::<u32>().is_ok() && ["s", "m", "h"].contains(&unit)
    })
}

/// Whether Codex's box holds these words and nothing before them, so that Enter sends them and
/// nothing else. A long paste shows as "[Pasted Content 1234 chars]", a picture as "[Image #1]".
/// A box that is too low for the words shows their end, with an arrow for what is above.
pub fn box_holds(rows: &[String], cursor: usize, words: &str) -> bool {
    // Codex wraps the words as it likes, and draws its sparkles in empty places. It leaves out what
    // takes no room, and terminals differ over emoji: of what isn't ASCII, letters and digits count.
    let bare = |text: &str| -> String {
        let counts =
            |c: char| if c.is_ascii() { c.is_ascii_graphic() } else { c.is_alphanumeric() };
        text.chars().filter(|&c| counts(c)).collect()
    };
    // After "!" the box is marked with that instead, which is then the first letter held.
    let marks: &[char] = if words.starts_with('!') { &['!'] } else { &['›', '»'] };
    // The cursor stands on the last row of what was typed.
    let Some(typed) = rows.get(..=cursor) else { return false };
    let Some(at) = typed.iter().rposition(|row| row.starts_with(marks)) else { return false };
    let words = bare(words);
    let first = typed[at].trim_start_matches(['›', '»']).trim_end();
    let under: String = typed[at + 1..].iter().map(|row| bare(row)).collect();
    if reads(&(bare(first) + &under), &words) {
        return true;
    }
    let Some(seen) = first.strip_suffix('↑') else { return false };
    let held = bare(seen) + &under;
    // Whatever stands for the part that isn't seen, the rest is the end of the words.
    !held.is_empty() && reads(&format!("[PastedContent]{held}"), &words)
}

/// Whether the words read as what is held, where each of Codex's placeholders stands for any part
/// of them.
fn reads(held: &str, words: &str) -> bool {
    let mut parts = Vec::new();
    let mut rest = held;
    while let Some(start) = ["[PastedContent", "[Image#"].iter().filter_map(|p| rest.find(p)).min()
    {
        let Some(end) = rest[start..].find(']') else { break };
        parts.push(&rest[..start]);
        rest = &rest[start + end + 1..];
    }
    let Some((first, middle)) = parts.split_first() else { return held == words };
    let Some(mut left) = words.strip_prefix(first) else { return false };
    for part in middle {
        let Some(at) = left.find(part) else { return false };
        left = &left[at + part.len()..];
    }
    left.ends_with(rest)
}

/// Whether Codex is past its start. Before that it already draws a box to write in, with only
/// "? for shortcuts" under it, and can put its offer to update or its question about the folder in
/// its place seconds later, where the Enter of a message that is on its way would answer. A Codex
/// that is up has its model and folder, or more hints, under the box.
pub fn is_up(rows: &[String], cursor: Option<usize>) -> bool {
    takes_words(rows, cursor)
        && the_box(rows, cursor).is_some_and(|at| {
            let under = &rows[at + 1..];
            // Somebody pressed Enter in the box of its start, which says so with such a dot too.
            under.iter().any(|row| row.contains(" · ") && !row.contains("Waiting for startup"))
        })
}

/// The row of the box: it starts with Codex's mark. A menu's chosen line has a number after it, and
/// hides the cursor, so a numbered line with the cursor on it or in the rows right under it is the
/// start of a list in a message.
fn the_box(rows: &[String], cursor: Option<usize>) -> Option<usize> {
    let goes_on = |row: &String| row.trim().is_empty() || row.starts_with("  ");
    let holds_cursor = |at: usize| {
        cursor.is_some_and(|cursor| {
            rows.get(at + 1..=cursor).is_some_and(|under| under.iter().all(goes_on))
        })
    };
    (0..rows.len()).rev().find(|&at| {
        let Some(rest) = rows[at].strip_prefix(['›', '»']) else { return false };
        let numbered = rest.trim_start().split_once('.');
        !numbered.is_some_and(|(number, _)| number.parse::<u8>().is_ok()) || holds_cursor(at)
    })
}

/// Whether it updates itself right now.
pub fn updating(rows: &[String]) -> bool {
    rows.iter().any(|row| row.starts_with(UPDATING))
}

/// What to call a menu of a Codex that nothing of ours follows: a numbered choice that is lit, or a
/// screen that we know. Its box shows the cursor, and no menu does.
pub fn asks(rows: &[String], cursor_shown: bool) -> Option<&'static str> {
    let lit = |row: &String| {
        let rest = row.trim_start().strip_prefix(['›', '>']).map(str::trim_start);
        let number = rest.and_then(|rest| rest.split_once(". "));
        number.is_some_and(|(number, _)| number.parse::<u8>().is_ok())
    };
    let known = name(rows)?;
    let asks = !cursor_shown && (!known.is_empty() || rows.iter().any(lit));
    asks.then_some(if known.is_empty() { "Codex asks something." } else { known })
}

pub fn name(rows: &[String]) -> Option<&'static str> {
    let shows = |words: &str| rows.iter().any(|row| row.contains(words));
    if rows.iter().all(|row| row.trim().is_empty()) || READING.into_iter().any(&shows) {
        return None;
    }
    let known = KNOWN.iter().find(|(words, _)| shows(words));
    Some(known.map_or("", |(_, called)| called))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_it_knows() {
        let rows = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
        let update =
            rows("  Update available · 1 → 2\n› 1. Update now\n  3. Skip until next version");
        assert_eq!(name(&update), Some("Codex offers an update."));
        assert_eq!(name(&rows("› 1. Something new\n")), Some(""));
        let later = rows("Update available! 1 -> 2\n› 1. Something new\n");
        assert_eq!(name(&later), Some(""));
        assert_eq!(name(&rows("/ T R A N S C R I P T /\nhello")), None);
        assert_eq!(name(&rows("\n\n")), None);
    }

    fn rows(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_sign_in_has_the_phone_s_way_first() {
        // As Codex 0.180 draws it, the mark on the second.
        let screen = "  Sign in with ChatGPT to use Codex as part of your paid plan\n  or connect \
            an API key for usage-based billing\n\n  1. Sign in with ChatGPT\n     Usage included \
            with Plus, Pro, Business, and Enterprise plans\n\n› 2. Sign in with Device Code\n     \
            Sign in from another device with a one-time code\n\n  3. Sign in another way\n     \
            Use an OpenAI API key\n\n  Press enter to continue";
        let card = sign_in(&rows(screen)).unwrap();
        assert_eq!(card[0], "› 1. Sign in with a device code");
        assert_eq!(
            card[2..4],
            ["  2. Sign in with ChatGPT", "     In the browser on the computer"]
        );
        assert_eq!(card[4], "  3. Use an OpenAI API key");
        let with_more =
            screen.replace("Use an OpenAI API key", "Use an API key or another provider");
        let third = sign_in(&rows(&with_more)).unwrap().split_off(4);
        assert_eq!(third[0], "  3. Use an API key or another provider");
        // What went wrong stays on the card.
        let failed = format!("{screen}\n\n  Device code login failed");
        assert_eq!(sign_in(&rows(&failed)).unwrap()[0], "Device code login failed");
        // A menu that reads otherwise keeps its keys and its own words.
        assert!(sign_in(&rows(&screen.replace("Device Code", "Passkey"))).is_none());
        let fourth = screen.replace("  Press enter", "  4. Use a passkey\n\n  Press enter");
        assert!(sign_in(&rows(&fourth)).is_none());
        assert!(sign_in(&rows(&screen.replace("Press enter to continue", ""))).is_none());
    }

    #[test]
    fn knows_a_menu_of_a_codex_that_runs_alone() {
        // As Codex 0.180 asks before a command.
        let approval = rows(
            "  Would you like to run the following command?\n\n  $ touch x\n\n› 1. Yes, proceed \
             (y)\n  2. No (esc)\n\n  Press enter to confirm or esc to cancel",
        );
        assert_eq!(asks(&approval, false), Some("Codex asks something."));
        assert_eq!(asks(&rows("  Trust this folder?\n› 1. Yes"), false).map(|_| ()), Some(()));
        // Its box shows the cursor, also over a list that a person writes or wrote.
        assert_eq!(asks(&rows("› 1. check the build\n  2. fix it"), true), None);
        assert_eq!(asks(&rows("› fix it\n\n• Working"), false), None);
        assert_eq!(asks(&rows("/ T R A N S C R I P T /\n› 1. one"), false), None);
    }

    #[test]
    fn leads_a_phone_through_the_first_start() {
        // As Codex 0.180 shows them.
        let pick = rows(
            "  Sign in with ChatGPT to use Codex\n\n> 1. Sign in with ChatGPT\n\n  2. Sign in with \
             Device Code\n\n  3. Sign in another way",
        );
        assert!(
            name(&pick).is_some_and(|called| called.contains("choose Sign in with Device Code"))
        );
        assert_eq!(marked(&pick)[2], "› 1. Sign in with ChatGPT");
        assert!(!only_back(&pick));
        let code = rows(
            "  Finish signing in via your browser\n\n  1. Open this link\n\n  2. Enter this one-time \
             code after you are signed in\n  Press esc to cancel",
        );
        assert_eq!(name(&code), Some("Open the link and enter the code. Codex goes on by itself."));
        assert!(only_back(&code));
        let browser = rows(
            "  Finish signing in via your browser\n\n  Press esc and choose Sign in with Device Code.",
        );
        assert!(name(&browser).is_some_and(|called| called.starts_with("Finish in the browser")));
        assert!(only_back(&browser));
        assert_eq!(confirms(&pick), None);
    }

    #[test]
    fn knows_when_a_turn_runs() {
        assert!(works(&rows("• Working (3s • esc to interrupt)\n\n› "), Some(2), None));
        assert!(works(&rows("› and\n  tab to queue message"), Some(0), None));
        assert!(works(&rows("› "), Some(0), Some("⠹ work")));
        assert!(works(&rows("› "), Some(0), Some("[ ! ] Action Required | work")));
        // Its tool servers still start.
        let new = "  >_ OpenAI Codex (v0.180.0)\n     ~/work\n";
        let starts = rows(&format!("{new}› fix it\n  tab to queue message"));
        assert!(!works(&starts, Some(2), Some("⠹ work")));
        assert!(works(&starts, Some(2), Some("[ ! ] Action Required | work")));
        let turn = rows(&format!("{new}› fix it\n\n› and\n  gpt-6 · ~/work"));
        assert!(works(&turn, Some(4), Some("⠹ work")));
        let line = "─".repeat(20);
        let over =
            format!("› fix it\n• Done.\n\n  Worked for 3s • 7:46 PM\n\n{line}\n› and\n  gpt-6");
        assert!(!works(&rows(&over), Some(6), Some("⠹ work")));
        let short = over.replace("3s", "<1s");
        assert!(!works(&rows(&short), Some(6), Some("⠹ work")));
        let next =
            rows(&format!("• Done.\n  Worked for 3s • 7:46 PM\n› more\n{line}\n› \n  gpt-6"));
        assert!(works(&next, Some(4), Some("⠹ work")));
        assert!(!works(&rows("• Done. Press esc to leave.\n\n› "), Some(2), Some("work")));
        // Words in the box that say the same.
        assert!(!works(&rows("› how do I get\n  to queue message\n  gpt-6"), Some(1), None));
    }

    #[test]
    fn presses_enter_only_on_its_own_words() {
        // The cursor stands where the box's last row is: right above the empty row, or the end.
        let holds = |screen: &str, words: &str| {
            let screen = rows(screen);
            let below = screen.iter().position(String::is_empty).unwrap_or(screen.len());
            box_holds(&screen, below - 1, words)
        };
        let words = "fix the test\nand say why";
        assert!(holds("› fix the test\n  and say why\n\n  gpt-6 · ~/work", words));
        assert!(holds("» fix the   ⠈ test\n  and say\n  why ⢀", words));
        // Something was in the box before, or another box holds the cursor.
        assert!(!holds("› oldfix the test\n  and say why", words));
        assert!(!holds("› Ask Codex to do anything", words));
        assert!(!holds("  Name thread\n› my work", words));
        let long = "a".repeat(1200);
        assert!(holds("› [Pasted Content 1200 chars]\n\n  gpt-6 · ~/work", &long));
        assert!(holds("› see [Image #1] please", "see /tmp/shot.png please"));
        assert!(!holds("› see [Image #1] please", "see /tmp/shot.png now"));
        assert!(holds("! ls", "!ls"));
        assert!(holds(
            "› thanks ❤ 👨‍ done 漢 字 zerowidth",
            "thanks ❤️ 👨‍👩‍👧 done 漢字 zero\u{200b}width"
        ));
        assert!(!holds("› thanks 漢", "thanks 字"));
        // A box that is too low shows the end of the words, and an arrow.
        let plan = "1. one\n2. two\n3. three\n4. four";
        assert!(holds("› 3. three          ↑\n  4. four", plan));
        assert!(holds("›                   ↑\n  4. four", plan));
        assert!(!holds("› 3. three          ↑\n  4. four\n  an old draft", plan));
        assert!(!holds("› 3. three\n  4. four", plan));
        assert!(!holds("›                   ↑", plan));
    }

    #[test]
    fn finds_its_box_when_a_message_is_a_list() {
        let typed = rows("› 1. one\n  2. two\n\n  gpt-6 · ~/work");
        assert!(takes_words(&typed, Some(1)));
        assert!(!takes_words(&typed, None));
        // A menu's chosen line, with the cursor somewhere above it.
        assert!(!takes_words(&rows("  Search: \n\n› 1. one\n  2. two"), Some(0)));
        assert!(box_is_empty(&rows("› Ask Codex to do anything"), (0, 2), false));
        // Other words of its own, which are faint.
        assert!(box_is_empty(&rows("• Done.\n\n» Ask a side question"), (2, 2), true));
        // Drafts, with the cursor at their start or their end.
        assert!(!box_is_empty(&rows("› half a line"), (0, 2), false));
        assert!(!box_is_empty(&rows("› half a line"), (0, 13), false));
        assert!(!box_is_empty(&rows("› \n  a second line"), (0, 2), false));
        assert!(!box_is_empty(&rows("› [Image #1]"), (0, 2), false));
    }

    #[test]
    fn types_no_words_that_would_do_something_else() {
        for words in ["!ls", "! rm it", "/", "/ini", "/status now", "/nothing", "/init\nplease"] {
            assert!(cant_type(words).is_some(), "{words}");
        }
        for words in ["/status", "/new", "/tmp/notes.txt is empty", "say /ini", " /ini", "a!"] {
            assert!(cant_type(words).is_none(), "{words}");
        }
    }

    #[test]
    fn takes_words_only_at_its_box() {
        let composer = rows("• Done.\n\n› Ask Codex to do anything\n\n  gpt-6 · ~/work");
        assert!(takes_words(&composer, Some(2)));
        // A dialog below the conversation hides the cursor.
        assert!(!takes_words(&composer, None));
        for menu in [
            "  Update available · 1 → 2\n› 1. Update now (runs `npm install`)\n  2. Skip",
            "> You are in /tmp\n\n› 1. Yes, continue\n  2. No, quit",
        ] {
            // Codex hides the cursor under its menus.
            assert!(!takes_words(&rows(menu), None), "{menu}");
        }
        for dialog in [
            "  Paste or type your API key\n› sk-",
            "  Name thread\n› Type a name\n  enter save · esc back",
            "ready> codex\n",
            "Starting Codex ...",
        ] {
            let screen = rows(dialog);
            let cursor = screen.iter().position(|row| row.starts_with('›')).unwrap_or(0);
            assert!(!takes_words(&screen, Some(cursor)), "{dialog}");
        }
        // vim's mode, with the placeholder of an empty box, and a title that only has the word.
        for footer in ["  NORMAL · ? for shortcuts", "  gpt-6 · ~/work      NORMAL | Plan"] {
            let screen = rows(&format!("› Ask Codex to do anything\n\n{footer}"));
            assert!(!takes_words(&screen, Some(0)), "{footer}");
        }
        assert!(takes_words(&rows("› \n\n  gpt-6 · ~/work · add REPLACE INTO"), Some(0)));
        assert!(is_up(&composer, Some(2)));
        // The box of its start, and then the same with a menu that has a middle dot.
        assert!(!is_up(
            &rows("  >_ OpenAI Codex\n› Ask Codex to do anything\n  ? for shortcuts"),
            Some(1)
        ));
        assert!(!is_up(&rows("› 1. Update now\n  2. Skip\n  enter continue · esc skip"), None));
        assert!(!is_up(&rows("› fix it\n  Waiting for startup · esc cancel"), Some(0)));
        assert!(is_up(&rows("» Ask Codex to do anything\n  gpt-6 · ~/work"), Some(0)));
    }

    #[test]
    fn a_paragraph_is_broken_by_the_phone() {
        let whole = "  Trust this folder? Codex can read, edit, and run files here, subject to your \
                     permission settings. Folder settings can run code automatically, even without a \
                     model request. Continue only if you trust these files. Your trust decision will \
                     be saved.";
        // As 0.180.0 draws it.
        let at_80 = "  Folder access\n  /home/sam/w\n\n  Trust this folder? Codex can read, edit, and \
                     run files here, subject to your\n  permission settings. Folder settings can run \
                     code automatically, even\n  without a model request. Continue only if you trust \
                     these files. Your trust\n  decision will be saved.\n\n› 1. Trust and continue\n  \
                     2. Back to Agent Command Center";
        let at_60 = "  Folder access\n  /home/sam/w\n\n  Trust this folder? Codex can read, edit, and \
                     run files\n  here, subject to your permission settings. Folder\n  settings can run \
                     code automatically, even without a\n  model request. Continue only if you trust \
                     these files.\n  Your trust decision will be saved.\n\n› 1. Trust and continue\n  \
                     2. Back to Agent Command Center";
        let choices = ["› 1. Trust and continue", "  2. Back to Agent Command Center"];
        for (screen, cols) in [(at_80, 80), (at_60, 60)] {
            let says = shown(&unbroken(&rows(screen), cols));
            assert_eq!(says[..3], ["  Folder access", "  /home/sam/w", whole], "at {cols}");
            assert_eq!(says[3..], choices);
        }
        // What fills its row and is a choice, or what stood in rows of its own, stays so.
        let list = "  1. Balances speed and depth\n  2. Greater depth\n  Skip\n  Until later";
        assert_eq!(unbroken(&rows(list), 30), rows(list));
    }

    #[test]
    fn sends_enter_only_where_a_digit_does_not_answer() {
        let trust = rows("  Trust this folder?\n\n› 1. Trust and continue\n  2. Back to the list");
        assert_eq!(confirms(&trust), Some('1'));
        let hooks = rows("  Hooks need review\n› 1. Review hooks\n  2. Trust all and continue");
        assert_eq!(confirms(&hooks), Some('2'));
        let sandbox = rows("  2. Use non-admin sandbox (higher risk if prompt injected)");
        assert_eq!(confirms(&sandbox), Some('2'));
        // A digit takes these by itself: a second key would answer what comes next.
        let update = rows("› 1. Update now\n  2. Skip\n  3. Skip until next version");
        assert_eq!(confirms(&update), None);
        assert_eq!(confirms(&rows("› 1. Trust and continued work")), None);
    }

    #[test]
    fn cuts_only_where_a_dialog_surely_begins() {
        // As Codex 0.179 and 0.180 ask before an MCP tool, under what was said.
        let screen = rows(
            "• I'll delete them.\n\n    ▸ Calling records.delete_records\n\n\n  Field 1/1\n  \
             Allow the records MCP server to run tool \"delete_records\"?\n\n  ids: [1]\n\n  \
             › 1. Allow\n    4. Cancel\n  enter to submit | esc to cancel",
        );
        assert_eq!(dialog(&screen)[0], "  Field 1/1");
        assert!(top_in_view(&screen));
        // A picker has empty rows under its title too, and what it asks stays with it. A form's
        // words can't cut it: its own title comes first.
        let picker =
            rows("• Done.\n\n\n  Select Model and Effort\n\n\n  1. GPT\n› 2. Luna\n↓\n  esc back");
        assert_eq!(dialog(&picker)[0], "  Select Model and Effort");
        let tricked = rows("\n  Field 1/2\n  Delete all?\n\n\n  Field 1/1\n  Say hello?");
        assert_eq!(dialog(&tricked)[0], "  Field 1/2");
        // Words of the conversation are no title, and a dialog that we don't know is shown whole.
        let unknown = rows("• Here is how.\n\n  Skills\n  matter.\n\n\n  Rename it?\n› 1. Yes");
        assert_eq!(dialog(&unknown).len(), unknown.len());
        assert!(top_in_view(&unknown));
        // Nothing but a dialog's own rows: where it began has left the screen.
        let tall = rows("  and the rest of it\n\n› 1. Yes\n  2. No\n↓\n  enter to confirm");
        assert!(!top_in_view(&tall));
    }
}

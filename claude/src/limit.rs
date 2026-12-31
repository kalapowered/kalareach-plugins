// SPDX-License-Identifier: Apache-2.0

//! The menu that Claude Code opens by itself once a limit of the account is reached. No hook tells of
//! it. A person who is away can say there that it is to go on by itself once the limit is over. Other
//! rows cost money: a phone never gets those, and Enter is never pressed on one.

use crate::follow::Follow;
use crate::held::Follower;
use crate::shown::Turn;
use crate::yes_no::{CLOSES, Chosen, FOLLOWS, Picks, until};
use crate::{held, say, screen};
use kr_plugin::api::Typed;
use kr_plugin::api::talk::{Choice, SessionState};
use kr_plugin::random;
use kr_plugin::sync::oneshot;
use kr_plugin::time::{Duration, Instant, now};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// How long after the end of the turn the menu may come. It is there at once, as a rule.
const COMES: Duration = Duration::from_secs(1);
/// How long it, or the word that it goes on by itself, may be off the screen while Claude Code draws.
const REDRAWS: Duration = Duration::from_secs(1);
/// What the transcript has for the menu, as if the person had typed it.
pub const OPENS: &str = "/rate-limit-options";

/// The rows of the menu, and the one that the cursor is on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    rows: Vec<String>,
    pub at: usize,
}

/// The menu while it is a question on the phones.
pub struct Open {
    rows: Vec<String>,
    settle: oneshot::Sender<()>,
    /// Since when it isn't on the screen.
    gone: Option<Instant>,
}

impl Open {
    pub fn is_open(&self) -> bool {
        !self.settle.is_closed()
    }
}

/// Whether this may be a menu of that kind, also one that isn't drawn as we know it: many a row of it
/// sells something, in words that nobody has listed.
pub fn may_sell(rows: &[String]) -> bool {
    screen::packed(&rows[screen::asked_about(rows)]).contains("whatdoyouwanttodo?")
}

/// The menu, if it is drawn just as we know it.
pub fn menu(rows: &[String]) -> Option<Menu> {
    if screen::mode(rows).is_some() {
        return None;
    }
    let asks = rows.iter().rposition(|row| row.trim() == "What do you want to do?")?;
    // Whatever else it says there, a yes may agree to.
    let above = rows[..asks].iter().rev().find(|row| !row.trim().is_empty())?.trim_end();
    if !above.starts_with("────") || above.chars().any(|c| c != '─') {
        return None;
    }
    let mut below = rows[asks + 1..].iter().map(|row| row.trim_end());
    let first = below.by_ref().find(|row| !row.is_empty())?;
    let column = |row: &str| row.chars().take_while(|c| [' ', '❯'].contains(c)).count();
    let (mut names, mut at) = (Vec::<String>::new(), None);
    for row in std::iter::once(first).chain(below.by_ref().take_while(|row| !row.is_empty())) {
        let here = row.trim_start().starts_with('❯');
        let words = row.trim_start_matches([' ', '❯']);
        let number = format!("{}. ", names.len() + 1);
        // One that ends at the edge may be cut there.
        if row.chars().count() >= above.chars().count() {
            return None;
        }
        match (words.strip_prefix(&number), names.last_mut()) {
            (Some(name), _) if column(row) == column(first) => {
                if here && at.replace(names.len()).is_some() {
                    return None;
                }
                names.push(name.trim().to_owned());
            }
            // A narrow terminal breaks it, also before a number.
            (_, Some(last)) if !here && column(row) > column(first) => {
                *last = format!("{last} {words}");
            }
            _ => return None,
        }
    }
    // Nothing else may stand below it: that would get the keys.
    let hint = screen::packed(&below.map(str::to_owned).collect::<Vec<_>>());
    let at = at.filter(|_| hint == "entertoconfirm·esctocancel")?;
    Some(Menu { rows: names, at })
}

/// Whether a row costs nothing. Only whole rows that we know: one that is cut, or that says
/// anything more, may cost money or agree to something, and is for the computer.
fn is_free(name: &str) -> bool {
    const ROWS: [&str; 3] = [
        "stop and wait for limit to reset",
        "wait for limit to reset",
        "don't continue automatically",
    ];
    let name = name.to_lowercase().replace('’', "'");
    let number = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit());
    if let Some(when) = name.strip_prefix("wait here, then continue automatically") {
        is_a_time(when)
    } else if let Some(model) = name.strip_prefix("switch to ") {
        let mut words = model.split_whitespace();
        matches!(words.next(), Some("opus" | "sonnet" | "haiku"))
            && words.all(|word| word.split('.').all(number))
    } else {
        ROWS.contains(&name.as_str())
    }
}

/// "at Jan 2, 2027 at 3:30pm", or another whole one. Of one that is cut nobody knows how it ends.
fn is_a_time(when: &str) -> bool {
    const WORDS: [&str; 25] = [
        "at", "on", "today", "tomorrow", "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug",
        "sep", "sept", "oct", "nov", "dec", "mon", "tue", "wed", "thu", "fri", "sat", "sun", "",
    ];
    if ["", " shortly", " when your usage limit resets"].contains(&when) {
        return true;
    }
    let Some(when) = when.strip_prefix(" at ").or_else(|| when.strip_prefix(" on ")) else {
        return false;
    };
    let hour = when.strip_suffix("am").or_else(|| when.strip_suffix("pm")).map(str::trim_end);
    let digits = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit());
    let clock = |word: &str| {
        word.split_once(':')
            .is_some_and(|(hour, minutes)| digits(hour) && digits(minutes) && minutes.len() == 2)
    };
    let number = |word: &str| digits(word) || clock(word);
    let words = hour.unwrap_or(when);
    let last = words.rsplit(' ').next().unwrap_or_default();
    (clock(last) || hour.is_some() && digits(last))
        && words.split(' ').all(|word| {
            let word = word.trim_end_matches(',');
            WORDS.contains(&word) || number(word)
        })
}

/// The rows that a phone may pick.
fn free(rows: &[String]) -> Vec<&String> {
    rows.iter().filter(|name| is_free(name)).collect()
}

const GOES_ON: &str = "Continuing automatically";

/// "Continuing automatically at Jan 2, 2027 at 3pm", as Claude Code says it below its prompt while it
/// waits for that.
fn goes_on(rows: &[String]) -> Option<String> {
    let (_, bottom) = screen::box_of(rows)?;
    let below = &rows[bottom + 1..];
    // A narrow terminal breaks it, also within a word, and cuts it.
    if !screen::packed(below).contains("continuingautom") {
        return None;
    }
    let words = below.iter().flat_map(|row| row.split_whitespace()).collect::<Vec<_>>().join(" ");
    let whole = words.find(GOES_ON).and_then(|from| words[from..].split(" · ").next());
    Some(whole.unwrap_or(GOES_ON).to_owned())
}

/// Whether it only waits: any Esc would end that, and there is no turn to stop. Beside a draft the
/// footer doesn't say that a turn runs.
pub fn only_waits(rows: &[String]) -> bool {
    goes_on(rows).is_some() && !say::turns(rows) && is_bare(rows)
}

fn is_bare(rows: &[String]) -> bool {
    screen::prompt(rows).as_deref().is_some_and(say::empty)
}

/// "You've hit your weekly limit · resets Jan 2, 2027 at 3pm (Africa/Cairo) · out of usage credits"
/// without what is of no use on a phone.
fn plainly(said: &str) -> String {
    let parts = said.lines().next().unwrap_or_default().split(" · ").enumerate();
    let parts = parts.filter(|(at, part)| *at == 0 || part.starts_with("resets "));
    let parts: Vec<&str> =
        parts.map(|(_, part)| part.split(" (").next().unwrap_or_default().trim()).collect();
    parts.join(" · ")
}

/// When a turn ended at a limit, and until when its menu may come.
pub fn due(at: u64) -> (u64, Instant) {
    (at, Instant::now() + COMES)
}

impl Follow {
    /// A turn has ended at a limit. If the menu comes, a phone rings for that, and not for the end of
    /// the turn as well.
    pub fn ends_at_limit(&mut self, at: u64) {
        // The menu may have come before the hook that says so, and even its answer.
        if self.working.is_some() || self.limited_at.is_none() {
            self.limit_due = Some(due(at));
            self.watch_end(&self.screen.rows());
        }
    }

    pub fn watch_end(&mut self, rows: &[String]) {
        let Some((at, until)) = self.limit_due else { return };
        let asks = menu(rows).is_some() || may_sell(rows) && !screen::input(rows);
        // One that waits already has no menu.
        if asks {
            self.turn_over(SessionState::Idle);
            self.limited_at = Some(at);
        } else if goes_on(rows).is_some() || Instant::now() > until {
            self.turn_over(SessionState::Finished { at, failed: true });
        } else {
            return;
        }
        self.keep();
    }

    /// Another turn begins before the menu came.
    pub fn ends_without_menu(&mut self) {
        if let Some((at, _)) = self.limit_due {
            self.turn_over(SessionState::Finished { at, failed: true });
        }
    }

    pub fn watch_limit(&mut self, rows: &[String]) {
        let shown = menu(rows);
        let input = shown.is_none() && screen::input(rows);
        self.screen.finds(shown.as_ref(), input);
        let desk = self.cx.desk().keys;
        if shown.is_some() {
            self.limit_desk.get_or_insert(self.prompt_desk.unwrap_or(desk));
        } else if input {
            (self.limit_desk, self.prompt_desk) = (None, Some(desk));
        }
        let asks = shown.filter(|menu| !free(&menu.rows).is_empty());
        match (asks, self.limit.take()) {
            (Some(menu), Some(open)) if free(&menu.rows) == free(&open.rows) && open.is_open() => {
                self.limit = Some(Open { gone: None, ..open });
            }
            // It has other rows now, or an answer didn't reach it. The next look asks again.
            (Some(_), Some(open)) => self.limit_is_over(open),
            // Where a key of ours went in and nothing moved, nobody knows where the cursor is. And no
            // answer from a phone counts once somebody has typed there.
            (Some(_), None)
                if self.screen.lost.borrow().is_some() || self.limit_desk != Some(desk) => {}
            (Some(menu), None) if self.connected.is_some() => self.ask_at_limit(menu.rows),
            (Some(_), None) => {}
            (None, Some(mut open)) => {
                let gone = *open.gone.get_or_insert_with(Instant::now);
                if input || gone.elapsed() > REDRAWS {
                    self.limit_is_over(open);
                } else {
                    self.limit = Some(open);
                }
            }
            // It was answered while kr was away.
            (None, None) if input => {
                if let Some((title, id)) = self.limit_id.take() {
                    self.answered_away(id, title);
                }
            }
            (None, None) => {}
        }
        if input && self.working.is_none() {
            self.watch_wait(rows);
        }
    }

    fn ask_at_limit(&mut self, rows: Vec<String>) {
        if self.working.is_some() {
            // The hook that says so may come later than the menu.
            self.turn_over(SessionState::Idle);
            self.limited_at = Some(now());
        }
        // As the instance before this one asked it.
        let (title, id) = self.limit_id.take().unwrap_or_else(|| {
            let said = plainly(&self.said);
            let known = said.to_lowercase().contains("limit");
            let title = if known { said } else { "What to do at the limit?".to_owned() };
            (title, random::hex(16))
        });
        self.limit_id = Some((title.clone(), id.clone()));
        let desk_only = match rows.iter().all(|name| is_free(name)) {
            true => "",
            false => ". Adding funds is only possible at the computer.",
        };
        let desk = self.limit_desk.unwrap_or(self.cx.desk().keys);
        let picks = Picks::Limit(rows.clone(), self.me.clone(), desk);
        let settle = self.ask_to_pick(picks, id, title, desk_only);
        self.limit = Some(Open { rows, settle, gone: None });
    }

    fn limit_is_over(&mut self, open: Open) {
        self.limit_id = None;
        // Its task has ended if a phone answered it.
        let _ = open.settle.send(());
    }

    /// Whatever was picked, its prompt is back. For days it may say there that it goes on by itself:
    /// then it neither works nor needs anybody.
    fn watch_wait(&mut self, rows: &[String]) {
        if let Some(words) = goes_on(rows) {
            self.wait_gone = None;
            // Nobody has stopped the turn that begins then.
            if only_waits(rows) && self.reading.waiting().is_empty() {
                self.goes_on_alone();
            }
            if self.goes_on.replace(words.clone()).is_none() {
                self.limited_at.get_or_insert_with(now);
                self.rests(SessionState::Idle);
                self.cx.line(words);
            }
            return;
        }
        // A draft at the desk hides it.
        if self.goes_on.is_none() && self.limited_at.is_none() || !is_bare(rows) {
            self.wait_gone = None;
            return;
        }
        if self.wait_gone.get_or_insert_with(Instant::now).elapsed() > REDRAWS {
            (self.wait_gone, self.goes_on) = (None, None);
            if let Some(at) = self.limited_at.take() {
                // Phones have rung already, for the menu or for the turn that the limit ended.
                self.rang = Some((self.reading.said, self.reading.unasked));
                self.rests(SessionState::Finished { at, failed: true });
            }
        }
    }

    /// Another conversation is on the screen.
    pub fn forget_limit(&mut self) {
        (self.limit_due, self.limited_at) = (None, None);
        (self.wait_gone, self.goes_on) = (None, None);
    }
}

/// How the row begins that waits. The time follows.
const WAITS: &str = "Wait here, then continue automatically";

pub fn choices(rows: &[String]) -> Vec<Choice> {
    let choice = |row: &String| {
        // With its time the name is too long for a button on a lock screen, and the title has that.
        let whole = row.split_at_checked(WAITS.len());
        let (name, when) = whole.filter(|(name, _)| *name == WAITS).unwrap_or((row, ""));
        // By its words: after a restart another row may stand in its place.
        Choice { id: row.clone(), name: name.to_owned(), detail: when.trim().to_owned() }
    };
    free(rows).into_iter().map(choice).collect()
}

/// The row that a phone means when it wants none of them.
pub fn stops(rows: &[String]) -> Option<String> {
    let stops = |name: &&String| {
        let words = name.to_lowercase();
        is_free(name) && (words.starts_with("stop") || words.starts_with("wait for"))
    };
    rows.iter().find(stops).cloned()
}

/// Moves the cursor to this row and presses Enter: only in the menu that was asked about, only while
/// the cursor is seen on the row, and only if nobody has typed at the desk since it came up. A
/// Claude Code that hangs takes such a key later, and then our Enter would be on the next row.
pub async fn choose(
    screen: &Turn,
    asked: &[String],
    wanted: &str,
    (me, desk): (&Follower, u64),
) -> Chosen {
    // One that was typed just before the menu came may be on its way too.
    if screen.quiet_desk().await != Some(desk) {
        return Chosen::Not;
    }
    for _ in 0..=asked.len() {
        let seen = menu(&screen.rows()).filter(|seen| free(&seen.rows) == free(asked));
        let Some(seen) = seen.filter(|_| screen.lost.borrow().is_none()) else {
            return Chosen::Not;
        };
        let to = seen.rows.iter().position(|name| name == wanted && is_free(name));
        let Some(to) = to else { return Chosen::Not };
        let same = |rows: &[String]| menu(rows).as_ref() == Some(&seen);
        let (key, next): (&[u8], _) = match seen.at.cmp(&to) {
            Ordering::Equal => (b"\r", None),
            Ordering::Less => (b"\x1b[B", Some(seen.at + 1)),
            Ordering::Greater => (b"\x1b[A", Some(seen.at - 1)),
        };
        // Until this key shows, nobody knows what the next one would do: so the next instance has to
        // know of it too.
        *screen.lost.borrow_mut() = Some(seen.clone());
        held::keep(me).await;
        let typed = screen.press_surely(key, desk, same).await;
        let took = || menu(&screen.rows()).map(|now| now.at) == next;
        let most = if next.is_none() { CLOSES } else { FOLLOWS };
        let took = typed == Typed::Read && until(most, took).await;
        if took || matches!(typed, Typed::No { .. }) {
            *screen.lost.borrow_mut() = None;
        }
        match (next, typed) {
            (None, _) if took => return Chosen::Taken,
            (None, Typed::Read | Typed::Part { .. } | Typed::Unknown) => return Chosen::Unsure,
            _ if !took => return Chosen::Not,
            _ => {}
        }
    }
    Chosen::Not
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::api::manifest::Manifest;

    fn rows(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    fn shows(names: &[&str], at: usize) -> Vec<String> {
        let mut all = rows("❯ /rate-limit-options\n");
        all.extend(["─".repeat(100), "  What do you want to do?".to_owned(), String::new()]);
        for (row, name) in names.iter().enumerate() {
            all.push(format!("  {} {}. {name}", if row == at { "❯" } else { " " }, row + 1));
        }
        all.extend(rows("\n  enter to confirm · esc to cancel"));
        all
    }

    fn offers(names: &[&str]) -> Vec<String> {
        let menu = menu(&shows(names, 0));
        menu.map_or(Vec::new(), |menu| choices(&menu.rows).into_iter().map(|one| one.id).collect())
    }

    const STOP: &str = "Stop and wait for limit to reset";
    const WAIT: &str = "Wait here, then continue automatically at Jan 2, 2027 at 3pm";
    const FUNDS: &str = "Add funds to continue with usage credits";

    #[test]
    fn a_row_that_costs_something_is_never_a_choice() {
        assert_eq!(offers(&[STOP, WAIT, FUNDS]), [STOP, WAIT]);
        assert_eq!(offers(&[FUNDS, STOP, "Upgrade your plan", WAIT]), [STOP, WAIT]);
        let switch = "Switch to Sonnet 5.6";
        let admin = "Request more usage from your admin";
        assert_eq!(offers(&[STOP, switch, admin, "Something new"]), [STOP, switch]);
        for when in
            ["", " shortly", " when your usage limit resets", " at 3:30pm", " on Fri at 9 AM"]
        {
            assert!(is_free(&format!("Wait here, then continue automatically{when}")), "{when}");
        }
        for cut in [
            "Switch to Opus 5...",
            "Switch to Opus 5.",
            "Wait here, then continue automatically when your usage",
            "Wait here, then continue automatically at",
            "Wait here, then continue automatically at Jan 2, 2027",
            "Wait here, then continue automatically at Jan 2, 2027 at 3",
            "Wait here, then continue automatically at Jan 2, 2027 at 3p",
            "Wait here, then continue automatically at 3:3",
            "Wait here, then continue automatically at 3:",
        ] {
            assert!(!is_free(cut), "{cut}");
        }
        // Whatever stands behind the words that we know: also what the manifest holds back
        // everywhere, and a row that is cut or broken in the middle of a word.
        let manifest: Manifest = toml::from_str(crate::MANIFEST).unwrap();
        let more =
            ["add funds", "$5", "using usage cre dits", "with usa…", "(you agree to the terms)"];
        let more = more.map(str::to_owned);
        for words in manifest.screen.buys.iter().chain(&more).filter(|words| !words.is_empty()) {
            for start in [STOP, WAIT, "Wait for limit to reset", "Switch to Opus"] {
                assert!(!is_free(&format!("{start} {words}")), "{start} {words}");
            }
        }
    }

    /// A lock screen has them only up to 40 letters, and the wide ones count twice.
    #[test]
    fn both_answers_fit_on_a_button() {
        for one in choices(&[STOP, WAIT, "Switch to Sonnet 5.6"].map(str::to_owned)) {
            let wide = one.name.chars().filter(|c| c.is_uppercase() || "mw".contains(*c)).count();
            assert!(one.name.chars().count() + wide <= 40, "{one:?}");
            assert_eq!(format!("{} {}", one.name, one.detail).trim_end(), one.id);
        }
    }

    #[test]
    fn only_that_menu_is_taken_for_it() {
        let seen = menu(&shows(&[STOP, WAIT, FUNDS], 1)).unwrap();
        assert_eq!((seen.rows.len(), seen.at), (3, 1));
        // A narrow terminal breaks a row.
        let narrow = rows(
            "────────────────────────────────────\n  What do you want to do?\n\n  ❯ 1. Stop and wait for limit to\n       \
             reset\n    2. Wait here, then continue\n       automatically at 3pm\n\n  enter to confirm · esc \
             to\n  cancel",
        );
        let seen = menu(&narrow).unwrap();
        assert_eq!(seen.rows, [STOP, "Wait here, then continue automatically at 3pm"]);
        // Also before a number, which begins no row then. Nobody sees whether the last word is whole
        // where a row ends at the edge.
        let broken = |row: &str| {
            let mut all = shows(&[STOP, "Switch to Sonnet"], 0);
            all.insert(6, row.to_owned());
            menu(&all)
        };
        let seen = broken("       3. This uses usage credits.").unwrap();
        assert_eq!(seen.rows, [STOP, "Switch to Sonnet 3. This uses usage credits."]);
        assert_eq!(broken(&format!("       {}", "x".repeat(93))), None);
        // Whatever the rule says, a yes agrees to.
        let mut agrees = shows(&[STOP, WAIT], 0);
        agrees[1] = "──── By going on you agree to the terms ────".to_owned();
        assert_eq!(menu(&agrees), None);
        // Without a cursor, with two, with a row that is missing, or a question of another kind.
        let mut none = shows(&[STOP, WAIT], 5);
        assert_eq!(menu(&none), None);
        none = shows(&[STOP, WAIT], 0);
        none[5] = none[5].replacen("   ", "  ❯", 1);
        assert_eq!(menu(&none), None, "{none:?}");
        assert_eq!(menu(&shows(&[STOP, WAIT], 0)[..5]), None);
        // One that was drawn over it, and gets the keys.
        let mut other = shows(&[STOP, WAIT], 0);
        other.extend(rows(
            "\n  Agree to the terms?\n  ❯ 1. Yes\n\n  enter to confirm · esc to cancel",
        ));
        assert_eq!(menu(&other), None);
        // Its words in the conversation, with the prompt below them.
        let mut said = shows(&[STOP, WAIT], 0);
        said.extend(rows("────────\n❯\n────────\n  ⏸ manual mode on"));
        assert_eq!(menu(&said), None);
    }

    #[test]
    fn the_title_says_which_limit_and_until_when() {
        let said = "You've hit your weekly limit · resets Jan 2, 2027 at 3pm (Africa/Cairo) · out of \
                    usage credits";
        assert_eq!(plainly(said), "You've hit your weekly limit · resets Jan 2, 2027 at 3pm");
        assert_eq!(plainly("You've hit your session limit"), "You've hit your session limit");
    }
}

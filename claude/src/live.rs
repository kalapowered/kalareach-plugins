// SPDX-License-Identifier: Apache-2.0

//! The text that Claude Code is writing now, from its `MessageDisplay` hook. The transcript gets
//! a message only once it is done, and by then the item is there, under the same id.

use kr_plugin::api::talk::What;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// How many messages are kept to match the transcript with.
const KEPT: usize = 16;

/// One message as far as it has come. Each piece comes from a process of its own, so a later one can
/// overtake an earlier one.
#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
    id: String,
    /// When the hook of its first piece started. A version from before plugins says nothing of it.
    #[serde(default)]
    since: u64,
    parts: BTreeMap<u64, String>,
    writing: bool,
    /// The last piece has come. One before it may still be on its way.
    whole: bool,
    /// The transcript has it, so pieces that come late change nothing.
    done: bool,
}

impl Message {
    /// Its text up to the first piece that is missing.
    fn text(&self) -> String {
        let parts = (0..).map_while(|index| self.parts.get(&index));
        parts.map(String::as_str).collect::<String>().trim().to_owned()
    }

    /// Every piece is here.
    fn complete(&self) -> bool {
        self.whole && self.parts.keys().copied().eq(0..self.parts.len() as u64)
    }

    /// Whether the pieces that are here can be of the message with this text. The turn may end, and
    /// the transcript be read, before the others come.
    fn fits(&self, text: &str) -> bool {
        if self.complete() {
            return self.text() == text;
        }
        let (mut rest, mut said) = (text, false);
        for (index, part) in &self.parts {
            // The transcript has the message without the space around it.
            let part = part.trim();
            let Some(at) = rest.find(part) else { return false };
            if *index == 0 && at > 0 {
                return false;
            }
            said |= !part.is_empty();
            rest = &rest[at + part.len()..];
        }
        let last = self.parts.values().next_back().map_or("", |part| part.trim());
        said && text.starts_with(&self.text()) && (!self.whole || text.ends_with(last))
    }

    fn item(&self) -> (String, What) {
        let what = What::Wrote { text: self.text(), writing: self.writing };
        (format!("live:{}", self.id), what)
    }
}

/// What the transcript said before any piece of it came.
#[derive(Clone, Serialize, Deserialize)]
pub struct Told {
    text: String,
    /// When Claude Code wrote it.
    at: u64,
    /// When the next turn began.
    until: Option<u64>,
}

#[derive(Default)]
pub struct Live {
    messages: Vec<Message>,
    /// The next instance needs them too: the pieces may come only there.
    pub told: Vec<Told>,
}

impl Live {
    /// Whether the transcript has said this message already. On a busy computer its hook can come
    /// when the next turn has begun, which may say the same again.
    fn is_told(told: &[Told], message: &Message) -> bool {
        told.iter().any(|told| {
            told.until.is_none_or(|until| message.since < until) && message.fits(&told.text)
        })
    }

    /// Takes one piece, whose hook started at `since`, and gives the item as it is now.
    pub fn piece(&mut self, event: &Value, since: u64) -> Option<(String, What)> {
        let id = event["message_id"].as_str()?;
        let delta = event["delta"].as_str()?;
        let at = self.messages.iter().position(|message| message.id == id).unwrap_or_else(|| {
            self.messages.push(Message {
                id: id.to_owned(),
                since,
                parts: BTreeMap::new(),
                writing: true,
                whole: false,
                done: false,
            });
            if self.messages.len() > KEPT {
                self.messages.remove(0);
            }
            self.messages.len() - 1
        });
        let message = &mut self.messages[at];
        message.since = message.since.min(since);
        message.parts.insert(event["index"].as_u64().unwrap_or(0), delta.to_owned());
        message.whole |= event["final"] == true;
        message.writing &= !message.complete();
        let text = message.text();
        let told = Live::is_told(&self.told, message);
        // Its item is there under another id. Left open, it would be taken for a later message with
        // the same words, and that one would show twice.
        message.done |= told && message.complete();
        (!message.done && !told && !text.is_empty()).then(|| message.item())
    }

    /// The transcript has a message with this text, written `at`. Gives the id of the item that shows
    /// it.
    pub fn taken(&mut self, text: &str, at: u64) -> Option<String> {
        // One whose words the transcript said in an earlier turn is that one, also while pieces of it
        // are still missing.
        let earlier = |one: &Message| {
            let before = |told: &Told| told.until.is_some_and(|until| one.since < until);
            self.told.iter().any(|told| before(told) && one.fits(&told.text))
        };
        let which = |all: bool| {
            let fits = |one: &Message| {
                !one.done && one.complete() == all && one.fits(text) && !earlier(one)
            };
            self.messages.iter().position(fits)
        };
        // The end of one that isn't all here can be the end of another one too.
        match which(true).or_else(|| which(false)).map(|at| &mut self.messages[at]) {
            Some(message) => {
                message.done = true;
                Some(message.item().0)
            }
            None => {
                self.told.push(Told { text: text.to_owned(), at, until: None });
                if self.told.len() > KEPT {
                    self.told.remove(0);
                }
                None
            }
        }
    }

    /// What the transcript doesn't have yet, for a later main process to go on with, and what still
    /// misses pieces: they change nothing when they come.
    pub fn unwritten(&self) -> Vec<Message> {
        let unwritten = self.messages.iter().filter(|one| !one.done || !one.complete());
        let said = |message: &&Message| message.parts.values().any(|part| !part.trim().is_empty());
        unwritten.filter(said).cloned().collect()
    }

    /// Goes on with what an earlier main process had. Pieces that came here already join theirs.
    pub fn restore(&mut self, mut earlier: Vec<Message>) {
        for new in self.messages.drain(..) {
            match earlier.iter_mut().find(|old| old.id == new.id) {
                Some(old) => {
                    old.parts.extend(new.parts);
                    old.whole |= new.whole;
                    old.writing &= new.writing && !old.complete();
                    old.done |= new.done;
                    old.since = old.since.min(new.since);
                }
                None => earlier.push(new),
            }
        }
        self.messages = earlier;
    }

    /// The turn is over, so nothing is being written any more.
    pub fn stop(&mut self) -> Vec<(String, What)> {
        for message in self.messages.iter_mut().filter(|message| !message.done) {
            message.done = Live::is_told(&self.told, message);
        }
        let writing = self.messages.iter_mut().filter(|message| message.writing && !message.done);
        writing
            .filter_map(|message| {
                message.writing = false;
                (!message.text().is_empty()).then(|| message.item())
            })
            .collect()
    }

    /// A new turn may say again what an earlier one said. `at`: when the hook that begins it started.
    /// The transcript may have an answer of this turn by the time that we hear of that hook.
    pub fn new_turn(&mut self, at: u64) {
        for told in self.told.iter_mut().filter(|told| told.at < at) {
            told.until.get_or_insert(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Live;
    use kr_plugin::api::talk::What;
    use serde_json::json;

    #[test]
    fn a_turn_that_ends_before_the_last_piece_leaves_one_message() {
        let mut live = Live::default();
        live.piece(&json!({ "message_id": "m", "index": 0, "delta": "Done.", "final": false }), 1);
        live.stop();
        assert_eq!(live.taken("Done. All is well.", 0), Some("live:m".to_owned()));
    }

    /// Each piece comes from a process of its own, and the first one is often the slowest.
    #[test]
    fn a_piece_that_is_overtaken_leaves_one_message() {
        let all = "I wrote two lines:\n\n> The first line.\n> The second line.";
        let pieces = ["I wrote two lines:\n\n", "> The first line.\n", "> The second line."];
        let piece = |at: usize| json!({ "message_id": "m", "index": at, "delta": pieces[at], "final": at == 2 });
        let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
        // The transcript has the message after so many pieces, and the turn ends before or after.
        for (order, taken, stopped) in orders.into_iter().flat_map(|order| {
            (0..=3).flat_map(move |taken| (0..=3).map(move |stopped| (order, taken, stopped)))
        }) {
            let case = format!("{order:?}, taken after {taken}, stopped after {stopped}");
            let mut live = Live::default();
            let mut shown = Vec::new();
            let mut id = None;
            for step in 0..=3 {
                if step == stopped {
                    shown.extend(live.stop());
                }
                if step == taken {
                    id = live.taken(all, 0);
                }
                if let Some(at) = order.get(step) {
                    let item = live.piece(&piece(*at), 1);
                    assert!(step < taken || item.is_none(), "{case}: late, and shown");
                    shown.extend(item);
                }
            }
            // Before any piece, the item has the id of the record, and no piece makes another one.
            assert_eq!(id.as_deref(), (taken > 0).then_some("live:m"), "{case}");
            for (_, what) in &shown {
                let What::Wrote { text, .. } = what else { panic!("{case}") };
                assert!(!text.is_empty() && all.starts_with(text), "{case}: {text}");
            }
            if taken == 3 {
                let last = What::Wrote { text: all.to_owned(), writing: false };
                assert_eq!(shown.last().map(|(_, what)| what), Some(&last), "{case}");
            }
            assert!(live.unwritten().is_empty(), "{case}");
            // The next turn says the same again.
            live.new_turn(2);
            let next = json!({ "message_id": "n", "index": 0, "delta": all, "final": true });
            assert!(live.piece(&next, 3).is_some(), "{case}");
            assert_eq!(live.taken(all, 0).as_deref(), Some("live:n"), "{case}");
        }
    }

    #[test]
    fn an_end_that_two_messages_share_belongs_to_its_own() {
        let piece = |id: &str, at: u64, text: &str, last: bool| json!({ "message_id": id, "index": at, "delta": text, "final": last });
        for written_first in [true, false] {
            let mut live = Live::default();
            if written_first {
                assert_eq!(live.taken("First.", 0), None);
            }
            assert!(live.piece(&piece("b", 1, ".", true), 1).is_none());
            assert_eq!(live.piece(&piece("a", 0, "First.", true), 1).is_none(), written_first);
            if !written_first {
                assert_eq!(live.taken("First.", 0).as_deref(), Some("live:a"));
            }
            assert!(live.piece(&piece("b", 0, "Second", false), 1).is_some());
            assert_eq!(live.taken("Second.", 0).as_deref(), Some("live:b"));
        }
    }

    #[test]
    fn a_piece_that_comes_after_a_restart_changes_only_what_is_unfinished() {
        let piece = |at: u64, text: &str| json!({ "message_id": "m", "index": at, "delta": text, "final": at == 1 });
        for written in [true, false] {
            let mut before = Live::default();
            before.piece(&piece(1, "world"), 1);
            if written {
                assert_eq!(before.taken("Hello world", 0).as_deref(), Some("live:m"));
            }
            let mut live = Live::default();
            // It came before what the last main process had was read.
            live.piece(&piece(0, "Hello "), 1);
            let mut later = Live::default();
            live.restore(before.unwritten());
            later.restore(before.unwritten());
            assert!(live.stop().is_empty(), "it is complete");
            let shown = later.piece(&piece(0, "Hello "), 1).map(|(_, what)| what);
            let all = What::Wrote { text: "Hello world".to_owned(), writing: false };
            assert_eq!(shown, (!written).then_some(all));
        }
    }

    #[test]
    fn a_reply_with_the_words_of_an_earlier_one_shows_once() {
        // Whether the last piece of the earlier one came or not.
        for last in [true, false] {
            let mut live = Live::default();
            let piece = |id: &str, last: bool| json!({ "message_id": id, "index": 0, "delta": "It is there.", "final": last });
            live.new_turn(0);
            assert_eq!(live.taken("It is there.", 0), None);
            assert!(live.piece(&piece("m1", last), 1).is_none());
            assert!(live.stop().is_empty());
            live.new_turn(2);
            let shown = live.piece(&piece("m2", true), 3).map(|(id, _)| id);
            assert_eq!(shown.as_deref(), Some("live:m2"));
            assert_eq!(live.taken("It is there.", 0), shown);
        }
    }

    /// On a busy computer we hear of the hook that begins a turn when its answer is written already.
    #[test]
    fn an_answer_that_is_read_before_its_turn_is_known_shows_once() {
        let piece =
            |id: &str| json!({ "message_id": id, "index": 0, "delta": "OK", "final": true });
        let mut live = Live::default();
        assert_eq!(live.taken("OK", 12), None);
        live.new_turn(10);
        assert!(live.piece(&piece("m1"), 11).is_none());
        // The same words of the next turn are another answer.
        live.new_turn(20);
        assert!(live.piece(&piece("m2"), 21).is_some());
        assert_eq!(live.taken("OK", 22), Some("live:m2".to_owned()));
    }

    /// The first piece of the earlier one comes when the next turn has begun, and its last one never.
    #[test]
    fn a_reply_that_never_came_in_full_takes_no_later_one() {
        let piece = |id: &str, text: &str, last: bool| json!({ "message_id": id, "index": 0, "delta": text, "final": last });
        let mut live = Live::default();
        live.new_turn(1);
        assert_eq!(live.taken("OK", 0), None);
        live.new_turn(5);
        assert!(live.piece(&piece("m1", "O", false), 3).is_none());
        // The transcript is the faster one again.
        assert_eq!(live.taken("OK", 0), None);
        assert!(live.piece(&piece("m2", "OK", true), 7).is_none());
    }
    /// A busy computer passes on the hook of the first reply only when the next turn has begun.
    #[test]
    fn a_reply_that_comes_in_the_next_turn_shows_once() {
        let piece =
            |id: &str| json!({ "message_id": id, "index": 0, "delta": "OK", "final": true });
        let mut live = Live::default();
        live.new_turn(1);
        assert_eq!(live.taken("OK", 0), None);
        live.new_turn(5);
        assert!(live.piece(&piece("m1"), 3).is_none());
        let shown = live.piece(&piece("m2"), 7).map(|(id, _)| id);
        assert_eq!(shown.as_deref(), Some("live:m2"));
        assert_eq!(live.taken("OK", 0), shown);
        assert!(live.unwritten().is_empty());
    }
}

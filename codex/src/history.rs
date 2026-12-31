// SPDX-License-Identifier: Apache-2.0

//! The conversation on the screen as the server has it: read when it comes to the screen, and again
//! whenever something may have been missed.

use crate::files;
use crate::follow::{Follow, News};
use crate::items::{self, Row};
use crate::queue;
use crate::shared::{OUTPUTS, Refused, Shared};
use kr_plugin::api::Made;
use kr_plugin::api::talk::What;
use kr_plugin::file_ref;
use kr_plugin::time::{Duration, Instant, now, timeout, timeout_at};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;

/// How many items of an earlier conversation are shown: as far as a phone can scroll back.
const HISTORY: usize = 1000;
/// How many rows they may be: one can be a row for each of many files, and `kr` takes some thousand.
const ROWS: usize = 800;
/// How long the server may take to give the last of them.
const READING: Duration = Duration::from_secs(10);
/// No older ones are asked for after this. All that the server says in the meantime waits, and it can
/// be a question to the person.
const ENOUGH: Duration = Duration::from_secs(4);
/// The most items that the server gives at once.
pub const PAGE: usize = 100;
/// How long the files of old turns may be looked for.
const LOOKING: Duration = Duration::from_secs(2);

/// What was read of a conversation.
pub struct History {
    pub thread: String,
    pub items: Vec<Listed>,
    made: Vec<MadeBack>,
    /// There are older ones, which weren't read.
    more: bool,
    /// Nothing of it came in time, so nobody knows what is in it.
    silent: bool,
    /// The messages of ours that waited, and those that wait in Codex's queue, if it could be read
    /// whole. That was before the items were, so one that Codex has taken since is among those.
    queue: Option<(Vec<String>, HashSet<String>)>,
}

/// An item of a conversation that is read back.
pub struct Listed {
    turn: String,
    /// When it began and when it was over, in milliseconds, where the server says.
    at: Option<u64>,
    till: Option<u64>,
    /// When the item itself began. An older conversation keeps only the times of its turns.
    began: Option<u64>,
    pub item: Value,
    /// What the conversation shows of it, once it is drawn.
    rows: Vec<Row>,
}

impl Listed {
    fn of(entry: &mut Value) -> Self {
        Listed {
            turn: entry["turnId"].as_str().unwrap_or_default().to_owned(),
            at: entry["startedAtMs"].as_u64(),
            till: entry["completedAtMs"].as_u64(),
            began: entry["startedAtMs"].as_u64(),
            item: entry["item"].take(),
            rows: Vec::new(),
        }
    }

    /// When it was over, as for a row that came as it happened, else when it began.
    fn over(&self) -> Option<u64> {
        // Where only the turn has its times, the person's message began it.
        let first = self.began.is_none() && self.item["type"] == "userMessage";
        self.till.filter(|_| !first).or(self.at)
    }
}

/// The files that one turn of a conversation read back made.
struct MadeBack {
    turn: String,
    /// Where its items are among those of the conversation.
    items: Range<usize>,
    /// When it was over.
    until: u64,
    files: Vec<String>,
}

impl Follow {
    /// Reads the conversation. What the server says of it waits until that is done.
    pub fn load_history(&mut self, thread: String) {
        let (shared, news, folder) = (self.shared.clone(), self.news.clone(), self.folder.clone());
        // The turn that goes on gives its files when it is over.
        let going = shared.state().thread.as_ref().and_then(|thread| thread.turn.clone());
        self.tasks.spawn(async move {
            let ours = queue::at_rest(&shared, &thread);
            let queue = match ours.is_empty() {
                true => None,
                false => queue::listed(&shared, &thread).await,
            };
            let queue =
                queue.map(|queue| (ours, queue.into_iter().map(|(message, _)| message).collect()));
            // A conversation that nothing was said in yet has no history to give.
            let read = history(&shared, &thread, &folder).await;
            // Not knowing what is in it, nobody can say of a message that it isn't.
            let queue = queue.filter(|_| read.is_ok());
            let silent = matches!(read, Err(Refused::Unheard));
            let (items, more) = read.unwrap_or_default();
            let looks = made_back(&shared, &items, &folder, going.as_deref());
            let made = timeout(LOOKING, looks).await.unwrap_or_default();
            let _ = news.send(News::History(History { thread, items, made, more, silent, queue }));
        });
    }

    pub fn history(&mut self, read: History) {
        let History { thread, items: mut listed, mut made, mut more, silent, queue } = read;
        if self.thread.as_deref() != Some(&thread) {
            return;
        }
        let first = first_that_fits(&listed);
        if first > 0 {
            more = true;
            listed.drain(..first);
            made.retain(|made| made.items.start >= first);
            for made in &mut made {
                made.items = made.items.start - first..made.items.end - first;
            }
        }
        let oldest = listed.iter().find_map(|listed| listed.at);
        let times: Vec<_> = listed.iter().map(|listed| listed.over().unwrap_or_else(now)).collect();
        let (items, mut rows): (Vec<Value>, Vec<_>) =
            listed.into_iter().map(|listed| (listed.item, listed.rows)).unzip();
        if !items.is_empty() {
            self.goes_on();
        }
        self.shared.state().empty = !silent && !self.said;
        if std::mem::take(&mut self.note) {
            let name = self
                .shared
                .state()
                .thread
                .as_ref()
                .and_then(|thread| thread.settings["name"].as_str().map(str::to_owned));
            let text = match (items.is_empty(), name) {
                (true, None) if silent => "Another conversation".to_owned(),
                (true, _) if !silent => "New conversation".to_owned(),
                (_, Some(name)) => format!("Resumed: {name}"),
                (_, None) => "Resumed an earlier conversation".to_owned(),
            };
            // Not a count: a later Codex in this session would write over the note.
            self.note(text, false);
        }
        // The files of turns that the conversation doesn't hold yet. Those it holds keep the ones
        // that were listed when they happened.
        let both = items.iter().zip(&rows);
        let held: Vec<bool> = both.map(|(item, rows)| self.holds(item, rows)).collect();
        // The conversation may be there already, or its newest part: from before a restart or an
        // update. What is older than that and isn't there would be added after the newest, so it
        // stays out.
        let newest = newest_held(&items, &held);
        let missing = match newest {
            _ if silent => "Codex didn't send its messages in time. Look in Terminal for them.",
            None if more => "Older messages are only in Terminal.",
            _ => "",
        };
        if !missing.is_empty() {
            let text = missing.to_owned();
            let at = oldest.unwrap_or_else(now);
            self.cx.put_at(format!("older:{thread}"), What::Note { text, bad: false }, at);
        }
        let older = |at: usize| newest.is_some_and(|newest| at < newest);
        let mut made: Vec<MadeBack> = made
            .into_iter()
            .filter(|made| !older(made.items.end - 1))
            .filter(|made| !held[made.items.clone()].contains(&true))
            .collect();
        made.reverse();
        for (at, item) in items.iter().enumerate() {
            if held[at] || !older(at) {
                self.catches_up(item, held[at]);
                self.puts(item, std::mem::take(&mut rows[at]), times[at]);
                if !done(item) {
                    self.keep_going(item.clone());
                }
            } else {
                // What is left out may begin or end a review, or be a message that waited.
                self.reviews(item);
                self.takes(item);
            }
            // Below the last item of their turn, as when it happened.
            while let Some(made) = made.pop_if(|made| made.items.end == at + 1) {
                for (number, path) in made.files.iter().enumerate() {
                    let id = format!("made-{}-{number}", made.turn);
                    self.cx.put_at(id, What::File { file: file_ref(path) }, made.until);
                }
            }
        }
        if let Some((ours, queue)) = queue {
            queue::settle(&self.shared, &thread, &ours, &queue, oldest.filter(|_| more));
        }
        for message in self.loading.take().into_iter().flatten() {
            self.server(message);
        }
        self.publish();
    }

    /// Something that was said while we were away can answer what still waits on the phones, and a
    /// plan that the turn has made is asked about at its end. `held`: the conversation had it, so it
    /// was said before what waits.
    fn catches_up(&mut self, item: &Value, held: bool) {
        match item["type"].as_str() {
            Some("userMessage") => {
                if !held {
                    self.answered_in_passing(item);
                    self.plan_answered(item);
                }
                self.plan = None;
            }
            Some("plan") if self.since.is_some() => {
                self.plan = item["text"].as_str().map(str::to_owned);
            }
            _ => {}
        }
    }

    /// Whether the conversation has this item of Codex's.
    fn holds(&self, item: &Value, rows: &[Row]) -> bool {
        match item["clientId"].as_str().filter(|id| id.starts_with("kr-")) {
            Some(ours) => self.cx.has(ours),
            None => rows.iter().any(|row| self.cx.has(&row.id)),
        }
    }
}

fn done(item: &Value) -> bool {
    item["status"] != "inProgress"
}

/// Makes the rows of items, and lets go of the outputs that nobody could ask for afterwards: all of
/// a long conversation's would fill our memory. `outputs`: how many more are kept.
fn draw<'a>(newest_first: impl Iterator<Item = &'a mut Listed>, folder: &str, outputs: &mut usize) {
    for Listed { item, rows, .. } in newest_first {
        let done = done(item);
        *rows = items::shown(item, done, folder);
        for row in rows.iter_mut().rev().filter(|row| row.whole.is_some()) {
            match outputs.checked_sub(1) {
                Some(left) => *outputs = left,
                None => row.whole = None,
            }
        }
        // The rows have what is shown of these.
        for key in ["aggregatedOutput", "result"] {
            if let Some(text) = item.get_mut(key).filter(|_| done) {
                *text = Value::Null;
            }
        }
    }
}

/// From which item on they all have room: one can be a row for each of many files.
fn first_that_fits(listed: &[Listed]) -> usize {
    let mut room = ROWS;
    let too_many = |listed: &Listed| {
        let full = listed.rows.len() > room;
        room = room.saturating_sub(listed.rows.len());
        full
    };
    listed.iter().rposition(too_many).map_or(0, |at| at + 1)
}

/// What was done in one turn, oldest first.
pub async fn made_in(shared: &Shared, thread: &str, turn: &str, folder: &str) -> Made {
    let params = json!({ "threadId": thread, "turnId": turn, "limit": PAGE });
    let listed = shared.read("thread/items/list", params).await;
    let mut listed = listed.unwrap_or_default();
    let page = listed["data"].as_array_mut().into_iter().flatten();
    let items: Vec<Listed> = page.map(Listed::of).collect();
    made_of(&items, folder)
}

fn made_of(items: &[Listed], folder: &str) -> Made {
    let mut made = Made { folder: folder.to_owned(), ..Made::default() };
    items.iter().for_each(|listed| files::note(&mut made, &listed.item, folder, listed.began));
    made
}

/// The last items of a conversation, oldest first, and whether there are more before them. Or why
/// none could be read.
async fn history(
    shared: &Shared,
    thread: &str,
    folder: &str,
) -> Result<(Vec<Listed>, bool), Refused> {
    let began = Instant::now();
    let mut outputs = OUTPUTS;
    let mut items = Vec::new();
    let mut too_many = false;
    let more = back(shared, thread, |mut page| {
        too_many = page.len() > HISTORY;
        page.truncate(HISTORY);
        draw(page.iter_mut(), folder, &mut outputs);
        items.append(&mut page);
        items.len() < HISTORY && began.elapsed() <= ENOUGH
    });
    let more = more.await? || too_many;
    items.reverse();
    Ok((items, more))
}

/// All of what a row of the conversation on the screen opens to, once more from the server.
pub async fn whole(shared: &Shared, row: &str) -> Option<String> {
    let thread = shared.shown()?;
    let mut found = None;
    let look = back(shared, &thread, |page| {
        let mut rows = page.iter().flat_map(|listed| items::shown(&listed.item, true, ""));
        found = rows.find(|one| one.id == row).and_then(|one| match (one.whole, one.what) {
            (Some(whole), _) => Some(whole),
            (None, What::Ran(ran)) => Some(ran.output),
            _ => None,
        });
        found.is_none()
    });
    let _ = look.await;
    found
}

/// Gives the items of a conversation to `page`, newest first, as many at a time as the server does,
/// for as long as that wants more. Whether there are older ones, or why none could be read.
async fn back(
    shared: &Shared,
    thread: &str,
    mut page: impl FnMut(Vec<Listed>) -> bool,
) -> Result<bool, Refused> {
    let until = Instant::now() + READING;
    let read = async |method: &str, params: Value| {
        let read = timeout_at(until, shared.read(method, params)).await;
        read.unwrap_or(Err(Refused::Unheard))
    };
    let mut some = false;
    let mut cursor = Value::Null;
    let none = loop {
        let params = json!({
            "threadId": thread,
            "limit": PAGE,
            "sortDirection": "desc",
            "cursor": cursor,
        });
        let mut listed = match read("thread/items/list", params).await {
            Ok(listed) => listed,
            Err(why) => break Some(why),
        };
        let items = listed["data"].as_array_mut().into_iter().flatten();
        let items: Vec<Listed> = items.map(Listed::of).collect();
        some |= !items.is_empty();
        cursor = listed["nextCursor"].take();
        if !page(items) || cursor.is_null() {
            break None;
        }
    };
    if some {
        return Ok(!cursor.is_null());
    }
    // An older conversation keeps its items another way. Asked for that way, a newer one makes Codex
    // warn the person, so which kind this is comes first.
    let about = read("thread/read", json!({ "threadId": thread })).await;
    if about.is_ok_and(|about| about["thread"]["historyMode"] != "paginated") {
        let params = json!({ "threadId": thread, "includeTurns": true });
        match read("thread/read", params).await {
            Ok(mut read) => {
                let turns = read["thread"]["turns"].as_array_mut().map(std::mem::take);
                let mut items = of_turns(turns.unwrap_or_default());
                items.reverse();
                page(items);
                return Ok(false);
            }
            Err(Refused::Unheard) => return Err(Refused::Unheard),
            Err(_) => {}
        }
    }
    none.map_or(Ok(false), Err)
}

/// The items of a conversation that is kept turn by turn.
fn of_turns(mut turns: Vec<Value>) -> Vec<Listed> {
    // The reviewer's own turn comes before the review that it is part of.
    for next in 1..turns.len() {
        if turns[next]["items"][0]["type"] == "enteredReviewMode"
            && let Some(own) = turns[next - 1]["items"].as_array_mut()
        {
            own.retain(|item| item["type"] != "userMessage");
        }
    }
    let mut items = Vec::new();
    for turn in &mut turns {
        let id = turn["id"].as_str().unwrap_or_default().to_owned();
        let at = turn["startedAt"].as_u64().map(|seconds| seconds * 1000);
        let till = turn["completedAt"].as_u64().map(|seconds| seconds * 1000);
        let list = turn["items"].as_array_mut().into_iter().flat_map(std::mem::take);
        let listed = |item| Listed { turn: id.clone(), at, till, began: None, item, rows: vec![] };
        items.extend(list.map(listed));
    }
    items
}

/// The files that each turn of what was read back made, oldest first. One that several name is
/// that of the last.
async fn made_back(
    shared: &Shared,
    listed: &[Listed],
    folder: &str,
    going: Option<&str>,
) -> Vec<MadeBack> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for (made, until) in turns_of(listed, folder, going).into_iter().rev() {
        let (mut back, made) = made;
        back.files = shared.cx.made_before(made, until).await;
        back.files.retain(|file| seen.insert(file.clone()));
        if !back.files.is_empty() {
            found.push(back);
        }
    }
    found.reverse();
    found
}

/// The turns that can have made something, oldest first, and when each was over.
fn turns_of(listed: &[Listed], folder: &str, going: Option<&str>) -> Vec<((MadeBack, Made), u64)> {
    let mut turns = Vec::new();
    let mut end = 0;
    for run in listed.chunk_by(|one, next| one.turn == next.turn) {
        let items = end..end + run.len();
        end = items.end;
        // Without its times, a file of the turn can't be told from any other.
        let since = run.iter().filter_map(|listed| listed.at).min();
        let until = run.iter().filter_map(|listed| listed.till.or(listed.at)).max();
        let (turn, Some(since), Some(until)) = (&run[0].turn, since, until) else { continue };
        if Some(turn.as_str()) == going {
            continue;
        }
        let made = Made { since, ..made_of(run, folder) };
        if made.reply.is_empty() && made.ran.is_empty() && made.wrote.is_empty() {
            continue;
        }
        let back = MadeBack { turn: turn.clone(), items, until, files: Vec::new() };
        turns.push(((back, made), until));
    }
    turns
}

/// The last item of a history that is in the conversation already, of those that the person didn't
/// say. A message of theirs is in it from when it was queued, which can be before replies that it
/// was taken after: those must not count as older than it.
fn newest_held(items: &[Value], held: &[bool]) -> Option<usize> {
    items.iter().zip(held).rposition(|(item, held)| *held && item["type"] != "userMessage")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queued_message_taken_while_kr_was_away_hides_no_reply() {
        let item = |kind: &str| json!({ "type": kind });
        // A reply that the phone has, the one that came while kr was away, and the message that
        // waited: the phone has had it since it was queued.
        let items = [item("agentMessage"), item("agentMessage"), item("userMessage")];
        assert_eq!(newest_held(&items, &[true, false, true]), Some(0));
    }

    #[test]
    fn an_older_conversation_has_the_times_of_its_turns() {
        let items = json!([{ "type": "userMessage" }, { "type": "agentMessage" }]);
        let ended = json!({ "id": "a", "startedAt": 5, "completedAt": 9, "items": items });
        let goes_on = json!({ "id": "b", "startedAt": 10, "items": items });
        let items = of_turns(vec![ended, goes_on]);
        let over: Vec<_> = items.iter().map(|listed| listed.over().unwrap()).collect();
        assert_eq!(over, [5000, 9000, 10_000, 10_000]);
    }

    #[test]
    fn a_reviewer_is_told_what_to_do_by_nobody() {
        let said = json!({ "type": "userMessage", "id": "1" });
        let wrote = json!({ "type": "agentMessage", "id": "2" });
        let begins = json!({ "type": "enteredReviewMode", "id": "3" });
        let items = of_turns(vec![
            json!({ "id": "a", "startedAt": 5, "items": [said, wrote] }),
            json!({ "id": "b", "items": [begins] }),
        ]);
        let ids: Vec<_> = items.iter().filter_map(|listed| listed.item["id"].as_str()).collect();
        assert_eq!(ids, ["2", "3"]);
        assert_eq!(items[0].at, Some(5000));
    }
}

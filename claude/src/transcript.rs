// SPDX-License-Identifier: Apache-2.0

//! Claude Code's transcript, one JSON record a line, as items of a conversation.

use crate::text::file_name;
use crate::{limit, page, tools};
use kr_plugin::api::reply::Reply;
use kr_plugin::api::talk::{FileRef, Ran, RunState, Said, TodoEntry, TodoState, What};
use kr_plugin::path::Paths;
use kr_plugin::text::{end_of, first_of, millis, plain, short, start_of};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The end of a run's output that goes with its item, or the start of words. The rest is asked for.
const OUTPUT: usize = 4 * 1024;
/// The most of it that a phone gets then.
const WHOLE: usize = 512 * 1024;
/// So many calls with a result are remembered, and of so many what they were.
const ENDED: usize = 1000;
const COMPARED: usize = 64;

pub struct Entry {
    pub id: String,
    pub at: u64,
    pub what: What,
    /// A message that waits until Claude takes it.
    pub waits: bool,
    /// The words and files of a message of a phone's, as the phone sent them.
    pub phone: Option<(String, Vec<String>)>,
    /// Words that Claude has for the person now, wherever they are.
    pub notifies: bool,
}

impl Entry {
    /// What Claude has replied. Only that comes piece by piece too, while it is written.
    pub fn reply(&self) -> Option<&str> {
        match &self.what {
            What::Wrote { text, .. } if !self.notifies => Some(text),
            _ => None,
        }
    }
}

/// The item of a message in Claude Code's queue begins so, and then says since when it is there.
pub const QUEUED: &str = "queued:";

/// A message from a phone that was typed and that Claude Code hasn't written down yet.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Typed {
    pub serial: u64,
    /// The row that it goes back to, for a message that a stop had held.
    pub id: Option<String>,
    /// The words as they were typed.
    pub words: String,
    pub files: Vec<String>,
    pub at: u64,
    /// The conversation that it was typed into, and how often somebody had typed at the desk by then.
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub desk: u64,
    /// All of its words are in the prompt, and nobody has pressed Enter on them yet.
    #[serde(default)]
    pub whole: bool,
    /// A command that Claude Code took. It may write that down under another name, or not at all.
    #[serde(default)]
    pub taken: bool,
}

impl Typed {
    /// Whether a record with these words is this message.
    fn written(&self, text: &str, at: u64) -> bool {
        // An older record with the same words is another message, in a conversation that is read
        // again.
        if at + 2000 < self.at {
            return false;
        }
        if self.files.is_empty() {
            return text == self.words;
        }
        // A file that isn't a picture stands in the words as its path.
        let plain = text.replace('\\', "");
        let named = || self.files.iter().any(|file| plain.contains(file_name(file)));
        // A picture sent with no words leaves none.
        text.ends_with(&self.words) && (!self.words.is_empty() || text.is_empty() || named())
    }
}

/// Printed words as the terminal shows them, cut to what a phone takes.
fn readable(text: &str) -> String {
    let text = plain(text).replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    text[..text.floor_char_boundary(PRINTED)].trim().to_owned()
}

fn with_output(title: String, detail: String, text: String) -> What {
    let mut what = tools::ran("command", title, detail, RunState::Good);
    if let What::Ran(ran) = &mut what {
        ran.output = text;
    }
    what
}

/// Without what Claude Code tells Claude about the words of an agent, which stands above them.
fn without_notice(body: &str) -> &str {
    let rest = body.strip_prefix("<artifact-content-authored-by-others/>").map(str::trim_start);
    let rest = rest.map(|rest| match rest.starts_with("This agent read ") {
        true => rest.split_once('\n').map_or("", |(_, rest)| rest),
        false => rest,
    });
    rest.unwrap_or(body).trim()
}

fn finished(task: &str) -> String {
    format!("Subagent finished: {task}")
}

/// The report in a message with which a subagent ends. Claude Code tells Claude above it what to
/// make of it, and moves its lines in.
fn handed_back(body: &str) -> Option<String> {
    let framed = |at: usize| at == 0 || body[..at].ends_with('\n');
    let from = body.find("[Subagent hand-back] ").filter(|at| framed(*at))?;
    let (_, report) = body[from..].split_once("The report follows:\n")?;
    let lines = report.lines().map(|line| line.strip_prefix("  ").unwrap_or(line));
    Some(without_notice(&lines.collect::<Vec<_>>().join("\n")).to_owned())
}

struct Call {
    name: String,
    input: Value,
    at: u64,
    /// Of its work in the background.
    number: String,
}

/// A call that has its result, which came at this time. The name and the input only of the newest.
struct Ended {
    id: String,
    at: u64,
    what: Option<(String, Value)>,
}

/// The note of a turn that the person stopped.
pub const STOPPED: &str = "Stopped.";

/// What Claude Code writes under the person's name for itself.
const ITS_OWN: [&str; 3] =
    ["<local-command-stdout>", "<local-command-caveat>", "<system-reminder>"];
/// The same for what a subagent says, or another Claude Code on this computer.
pub const FROM_AGENTS: [&str; 2] = ["<agent-message ", "<cross-session-message "];

/// No person wrote it.
fn is_its_own(text: &str) -> bool {
    ITS_OWN.iter().chain(&FROM_AGENTS).any(|own| text.starts_with(own))
}

/// How a round of Stop hooks ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Round {
    /// The turn is over.
    Over,
    /// One of them sent Claude on.
    SentOn,
    /// There was no turn: a hook of the person's refused the message.
    Refused,
}

/// How Claude Code's words to Claude end once a limit is over.
const GOES_ON: &str = " Continue the task you were working on when the limit was reached; do not repeat \
                       work that is already complete.";

/// What it says of a subagent that has only ended a turn of its own: what that began still runs.
const WAITS: &str = "waiting on its own background work";

/// How Claude Code's word begins for a message that a hook refused.
const REFUSED: &str = "UserPromptSubmit operation blocked by hook";

#[derive(Default)]
pub struct Reading {
    /// Where Claude Code writes its plans. A plan shows as one, not as a change to a file.
    pub plans: Option<(Paths, String)>,
    /// The rows have all of their output, and not only a part.
    whole: bool,
    /// Tool calls that have no result yet.
    open: BTreeMap<String, Call>,
    /// Calls whose work goes on after their result: a subagent, or a command in the background.
    background: BTreeMap<String, Call>,
    /// What agents and commands in the background are for, by their number.
    tasks: BTreeMap<String, String>,
    /// The agents whose report has come as a message, and Claude Code's word that they ended hasn't.
    handed_back: BTreeSet<String>,
    /// The ask that stands for a question or a plan, by tool call.
    asks: BTreeMap<String, String>,
    todo: Vec<(String, TodoEntry)>,
    todo_id: String,
    /// Messages that wait until Claude takes them: item id, text, and since when.
    queued: Vec<(String, String, u64)>,
    /// Those of them that carry a picture, by item id.
    pictured: BTreeSet<String>,
    /// Claude Code's number for the message that the last words to Claude belong to.
    pub prompt: Option<String>,
    /// When this Claude Code started, if it did while we listened: what the transcript says was
    /// queued before went with the one before it.
    pub began: u64,
    /// One has left the queue to begin a turn, and its own record isn't there yet. Claude Code
    /// writes that before it writes down that the turn before is over.
    coming: bool,
    /// Those that have left the queue. Their own records follow, and are the same items.
    dequeued: Vec<(String, String, u64)>,
    /// How many wait there too that aren't the person's.
    others: usize,
    /// How many of those have ever had to wait for the end of a turn.
    pub waited: u64,
    /// So many have left since then without a word of which. The records that follow say it.
    unnamed: usize,
    /// Those that went back to the box, one record each: after a stop, or by Up at the desk.
    pub popped: Vec<String>,
    /// What phones have typed that isn't written down yet.
    pub typed: Vec<Typed>,
    /// What a command of Claude Code's said last of Ultracode: that it is on, or off.
    pub ultracode: Option<bool>,
    /// The items of messages that phones sent.
    pub ours: BTreeSet<String>,
    /// For a held message that was sent: its row, by the item that its record would be.
    pub rows: BTreeMap<String, String>,
    /// A turn has begun, and nothing says yet that it is over. One that was stopped before its
    /// answer has no end.
    pub turn: bool,
    /// No person asked for the newest turn: work in the background has ended, or another agent
    /// said something.
    pub news: bool,
    /// The same turn began with the words of an agent, or of another Claude Code.
    pub by_agent: bool,
    /// The person's own words are in the newest turn, from its beginning or since.
    pub asked: bool,
    /// If a word of work in the background began the newest turn, and nothing that it heard from is
    /// over: what that is. Without a subagent that waits for what it began itself.
    pub heard: Option<Vec<String>>,
    /// It heard from such a subagent.
    pub one_waits: bool,
    /// The line that is read now says only what Claude has had already: no turn begins with it.
    had_already: bool,
    /// The same line says that a person wrote it, whatever its words look like.
    by_person: bool,
    /// How many turns nobody asked for.
    pub unasked: usize,
    /// The person has said something in this conversation.
    pub talked: bool,
    /// Claude has given its answer. Hooks may still run before the turn is over.
    pub answered: bool,
    /// A Stop hook has sent Claude on, as `/goal` does: the end that is written next is none.
    sent_back: bool,
    /// What the line that was just read says of the Stop hooks that ran.
    pub round: Option<Round>,
    /// When the person's last message was written.
    pub asked_at: u64,
    /// The last message of the person, which an attached picture's record comes after.
    last: Option<(String, String, Vec<FileRef>)>,
    /// Tool calls that have begun to run, because somebody or a rule said yes.
    pub started: Vec<String>,
    /// How many messages and commands of the person's, and news for Claude, it has.
    pub said: usize,
    /// Those that have a result, the newest first, and of the last ones also what they were.
    ended: VecDeque<Ended>,
    /// The command of Claude Code's own that was typed last.
    command: String,
    /// The shell line of the person's whose output hasn't come: its item, time and words.
    bang: Option<(String, u64, String)>,
}

impl Reading {
    /// Gives rows with all that they open to.
    pub fn whole() -> Reading {
        Reading { whole: true, ..Reading::default() }
    }

    /// The items that a line makes or changes.
    pub fn line(&mut self, line: &str) -> Vec<Entry> {
        let mut out = Vec::new();
        self.round = None;
        let Ok(record) = serde_json::from_str::<Value>(line) else { return out };
        if record["isSidechain"] == true {
            return out;
        }
        let at = record["timestamp"].as_str().and_then(millis).unwrap_or(0);
        let id = record["uuid"].as_str().unwrap_or_default();
        self.had_already = record["queueTranscriptOnly"] == true;
        let origins = [&record["origin"], &record["attachment"]["origin"]];
        self.by_person = origins.iter().any(|origin| origin["kind"] == "human");
        match record["type"].as_str() {
            Some("user") if record["isMeta"] == true => {
                // "Another Claude session sent a message:", which begins a turn here.
                if record["origin"]["kind"] == "peer" {
                    self.was_next(None, at, &mut out);
                    let begins = !self.turn;
                    if begins {
                        self.begins_unasked();
                    }
                    // What a subagent of its own reports is work for the person, also in the middle
                    // of a turn that another one began.
                    self.by_agent =
                        (begins || self.by_agent) && record["origin"]["handback"] != true;
                    self.heard = None;
                    let content = &record["message"]["content"];
                    let text = content.as_str().or_else(|| content[0]["text"].as_str());
                    out.extend(self.told(text.unwrap_or_default(), id, at));
                }
                self.attached(&record, at, &mut out);
            }
            Some("user") if record["isCompactSummary"] != true => {
                self.prompt = record["promptId"].as_str().map(str::to_owned);
                self.user(&record, id, at, &mut out);
            }
            Some("assistant") => {
                // An error of the service ends it.
                self.turn = record["isApiErrorMessage"] != true;
                self.sent_back = false;
                self.answered = record["message"]["stop_reason"] == "end_turn";
                self.assistant(&record, id, at, &mut out);
            }
            Some("api-request") => (self.turn, self.answered) = (true, false),
            Some("system") if record["subtype"] == "stop_hook_summary" => {
                // A hook that says to stop wins over one that says to go on. That a hook failed,
                // which the summary also says, sends Claude nowhere.
                if std::mem::take(&mut self.sent_back) && record["preventedContinuation"] != true {
                    self.round = Some(Round::SentOn);
                } else {
                    self.turn = false;
                    self.round = Some(Round::Over);
                }
            }
            Some("system") if record["subtype"] == "turn_duration" => {
                self.turn = false;
                self.sent_back = false;
                self.round = Some(Round::Over);
            }
            Some("system") if record["subtype"] == "compact_boundary" => {
                let text = "Older messages were summarised to make room.".to_owned();
                out.push(entry(id, at, What::Note { text, bad: false }));
            }
            Some("system") if record["subtype"] == "local_command" => {
                let content = record["content"].as_str().unwrap_or_default();
                match between(content, "<command-name>", "</command-name>") {
                    Some(name) => name.clone_into(&mut self.command),
                    None => self.printed(content, id, at, &mut out),
                }
            }
            // Such as "Unknown command", which only the terminal would show, or that Claude Code
            // goes on by itself once a limit is over.
            Some("system") if record["subtype"] == "informational" => {
                if let Some(text) = record["content"].as_str()
                    && (record["level"] == "warning"
                        || ["Usage limit", "Automatic continue"]
                            .iter()
                            .any(|own| text.starts_with(own)))
                {
                    // The message is back in the prompt, and no turn began.
                    if text.starts_with(REFUSED) && !self.turn {
                        self.round = Some(Round::Refused);
                    }
                    out.push(entry(id, at, What::Note { text: plain(text), bad: false }));
                }
            }
            Some("queue-operation") => self.queue(&record, at, &mut out),
            Some("attachment") if record["attachment"]["type"] == "queued_command" => {
                if let Some(text) = record["attachment"]["prompt"].as_str() {
                    self.delivered(text.trim(), id, at, &mut out);
                }
            }
            // Again and again, so also where the beginning of the conversation isn't read.
            Some("attachment") if record["attachment"]["type"] == "task_status" => {
                let of = &record["attachment"];
                self.is_for(&of["taskId"], &of["description"]);
            }
            Some("call-started") => {
                if let Some(call) = record["toolUseId"].as_str() {
                    self.started.push(call.to_owned());
                    self.goes_on(call, at);
                }
            }
            _ => {}
        }
        out
    }

    /// A call without a result that has this name and input, and that isn't `taken`.
    pub fn open_call(
        &self,
        name: &str,
        input: &Value,
        taken: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let mut open = self.open.iter();
        let found = open.find(|(id, call)| call.name == name && call.input == *input && !taken(id));
        found.map(|(id, _)| id.clone())
    }

    pub fn has_ended(&self, call: &str) -> bool {
        self.ended.iter().any(|ended| ended.id == call)
    }

    /// The last call with this name and input that got its result after `since`, unless another one
    /// has none.
    pub fn ended_call(&self, name: &str, input: &Value, since: u64) -> Option<String> {
        if self.open_call(name, input, |_| false).is_some() {
            return None;
        }
        let same = |ended: &&Ended| {
            let is = |(of, with): &(String, Value)| of == name && with == input;
            ended.at >= since && ended.what.as_ref().is_some_and(is)
        };
        self.ended.iter().find(same).map(|ended| ended.id.clone())
    }

    /// The tool of a call without a result.
    pub fn tool_of(&self, call: &str) -> Option<&str> {
        self.open.get(call).map(|call| call.name.as_str())
    }

    /// The question of this tool call is asked under this id.
    pub fn asked(&mut self, call: &str, ask: &str) {
        self.asks.insert(call.to_owned(), ask.to_owned());
    }

    fn user(&mut self, record: &Value, id: &str, at: u64, out: &mut Vec<Entry>) {
        let content = &record["message"]["content"];
        if let Some(text) = content.as_str() {
            return self.said(text, id, at, out);
        }
        let mut texts = Vec::new();
        for block in content.as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("tool_result") => self.result(record, block, at, out),
                Some("text") => texts.push(block["text"].as_str().unwrap_or_default()),
                _ => {}
            }
        }
        if !texts.is_empty() {
            self.said(&texts.join("\n"), id, at, out);
        }
    }

    fn said(&mut self, text: &str, id: &str, at: u64, out: &mut Vec<Entry>) {
        self.said += 1;
        self.coming = false;
        let text = text.trim();
        if self.is_news(text) {
            self.was_next(None, at, out);
            if !self.had_already {
                // Several can come at once, with a message of the person's among them.
                let heard = if self.turn { self.heard.take() } else { Some(Vec::new()) };
                let one_waits = self.turn && self.one_waits;
                self.begins_unasked();
                (self.heard, self.one_waits) = (heard, one_waits);
                self.hears(text);
            }
            return self.background_ended(text, id, at, out);
        }
        if text.starts_with("<local-command-stdout>") {
            return self.printed(text, id, at, out);
        }
        if text.starts_with("<bash-stdout>") {
            return self.shell_printed(text, out);
        }
        if self.is_from_agents(text) {
            self.was_next(None, at, out);
            self.begins_unasked();
            self.by_agent = true;
            return out.extend(self.told(text, id, at));
        }
        if text.starts_with("Your claude.ai usage ") && text.ends_with(GOES_ON) {
            // Its own words to Claude, not the person's. Whoever asked for the turn that the limit
            // ended waits for this one.
            let asked = self.asked;
            self.begins_unasked();
            self.asked = asked;
            let text = "The limit is over, so Claude Code goes on.".to_owned();
            return out.push(entry(id, at, What::Note { text, bad: false }));
        }
        if text.is_empty() || !self.by_person && is_its_own(text) {
            return;
        }
        // A command is the same message as its words, which may have waited or been held.
        let command = between(text, "<command-name>", "</command-name>").map(|name| {
            name.clone_into(&mut self.command);
            let args = between(text, "<command-args>", "</command-args>").unwrap_or_default();
            format!("{name} {args}").trim_end().to_owned()
        });
        if let Some(line) = between(text, "<bash-input>", "</bash-input>") {
            self.was_next(Some(line), at, out);
            let title = format!("! {line}");
            self.bang = Some((id.to_owned(), at, title.clone()));
            return out.push(entry(
                id,
                at,
                tools::ran("command", title, String::new(), RunState::Good),
            ));
        }
        if text.starts_with("[Request interrupted") {
            self.turn = false;
            let what = What::Note { text: STOPPED.to_owned(), bad: false };
            return out.push(entry(id, at, what));
        }
        // Many a command of Claude Code's own begins no turn.
        if command.is_none() {
            self.begins();
        } else if !self.turn {
            // The person's all the same, if one begins.
            (self.news, self.by_agent, self.asked) = (false, false, true);
        }
        let text = command.unwrap_or_else(|| as_written(text));
        self.was_next(Some(&text), at, out);
        // Of two with the same words, the one that has left the queue.
        let waited = self.dequeued.iter().position(|(_, waiting, _)| *waiting == text);
        if waited.is_none() && self.queued.iter().any(|(_, waiting, _)| *waiting == text) {
            return self.delivered(&text, id, at, out);
        }
        let waited = waited.map(|at| self.dequeued.remove(at).0);
        let again = self.phone(&text, at).and_then(|typed| typed.id);
        if text == limit::OPENS && waited.is_none() && again.is_none() {
            return;
        }
        if let Some(id) = &again {
            self.ours.insert(id.clone());
        }
        let id = self.row(waited.unwrap_or_else(|| id.to_owned()), again);
        self.asked_at = at;
        self.last = Some((id.clone(), text.clone(), Vec::new()));
        out.push(said(&id, at, text, false));
    }

    /// Claude Code's word about work in the background.
    fn is_news(&self, text: &str) -> bool {
        !self.by_person && text.starts_with("<task-notification>")
    }

    fn is_from_agents(&self, text: &str) -> bool {
        !self.by_person && FROM_AGENTS.iter().any(|from| text.starts_with(from))
    }

    fn begins(&mut self) {
        self.turn = true;
        (self.answered, self.coming) = (false, false);
        (self.heard, self.one_waits) = (None, false);
        (self.news, self.by_agent, self.asked) = (false, false, true);
    }

    fn begins_unasked(&mut self) {
        if self.had_already {
            return;
        }
        let asked = self.turn && self.asked;
        self.begins();
        (self.news, self.asked) = (true, asked);
        self.unasked += 1;
    }

    /// A word of work in the background is in the newest turn.
    fn hears(&mut self, text: &str) {
        let summary = between(text, "<summary>", "</summary>").unwrap_or_default();
        if summary.starts_with("Agent \"") && summary.ends_with(WAITS) {
            self.one_waits = true;
            return;
        }
        // Only a line of what runs on says nothing of how that has ended.
        let runs = numbers(text);
        match runs.is_empty() || text.contains("<status>") {
            true => (self.heard, self.by_agent) = (None, false),
            false => self.heard.iter_mut().for_each(|heard| heard.extend(runs.iter().cloned())),
        }
    }

    /// Whether something that isn't the person's waits in Claude Code's queue.
    pub fn news_waits(&self) -> bool {
        self.others > 0
    }

    /// Whether something waits in Claude Code's queue, which begins the next turn by itself.
    pub fn has_queued(&self) -> bool {
        self.coming || !self.queued.is_empty() || self.others > 0
    }

    /// Nothing has begun for them, so they aren't there any more.
    pub fn forget_news(&mut self) {
        (self.others, self.unnamed, self.coming) = (0, 0, false);
    }

    /// Whether work goes on in the background.
    pub fn is_in_background(&self) -> bool {
        !self.background.is_empty()
    }

    /// The message of a phone's that a record with these words is.
    fn phone(&mut self, text: &str, at: u64) -> Option<Typed> {
        let found = self.typed.iter().position(|typed| typed.written(text, at))?;
        Some(self.typed.remove(found))
    }

    /// The row of the message that this item is: `again` for one that was held and sent just now.
    fn row(&mut self, item: String, again: Option<String>) -> String {
        if let Some(row) = again {
            self.rows.insert(item, row.clone());
            return row;
        }
        self.rows.get(&item).cloned().unwrap_or(item)
    }

    /// Of the messages that wait, those that phones sent.
    pub fn ours_waiting(&self) -> BTreeSet<String> {
        self.waiting_rows().filter(|id| self.is_ours(id)).map(str::to_owned).collect()
    }

    /// Whether this item is a message that a phone sent.
    pub fn is_ours(&self, id: &str) -> bool {
        self.ours.contains(id)
    }

    /// The words of the messages that wait in Claude Code's queue, oldest first.
    pub fn waiting(&self) -> Vec<String> {
        self.queued.iter().map(|(_, text, _)| text.clone()).collect()
    }

    /// The rows of what waits.
    pub fn waiting_rows(&self) -> impl Iterator<Item = &str> {
        self.queued.iter().map(|(id, ..)| id.as_str())
    }

    /// Whether this message carries a picture.
    pub fn is_pictured(&self, id: &str) -> bool {
        self.pictured.contains(id)
    }

    /// What was queued before `since` waits no more, whatever the transcript says. Gives its rows
    /// and their words.
    pub fn forget_waiting(&mut self, since: u64) -> Vec<(String, String)> {
        self.began = since;
        (self.others, self.unnamed) = (0, 0);
        self.dequeued.retain(|(.., queued)| *queued >= since);
        let left = self.queued.extract_if(.., |(.., queued)| *queued < since);
        left.map(|(id, text, _)| (id, text)).collect()
    }

    /// What a command of Claude Code's own printed under the prompt, such as /context: a phone
    /// reads it here, as the person at the desk reads it there.
    fn printed(&mut self, content: &str, id: &str, at: u64, out: &mut Vec<Entry>) {
        /// What says that nothing happened, or what a note or a button says already.
        const QUIET: [&str; 8] = [
            "dismissed",
            "ancelled",
            "(no content)",
            "No changes",
            "Kept model as",
            "Set model to",
            "Set effort level to",
            "Compacted",
        ];
        let Some(text) = between(content, "<local-command-stdout>", "</local-command-stdout>")
        else {
            return;
        };
        let text = readable(text);
        // "Ultracode off. Effort stays low.", "Set effort level to medium … · Ultracode on"
        let last = text.rsplit(" · ").next().unwrap_or_default();
        for (words, on) in [("Ultracode on", true), ("Ultracode off", false)] {
            if last.starts_with(words) {
                self.ultracode = Some(on);
            }
        }
        let one = !text.contains('\n');
        if text.is_empty() || one && QUIET.iter().any(|quiet| text.contains(quiet)) {
            return;
        }
        let what = if one {
            What::Note { text, bad: false }
        } else {
            let (detail, text) = page::context(&text).unwrap_or((String::new(), text));
            with_output(self.command.clone(), detail, text)
        };
        out.push(entry(id, at, what));
    }

    /// What a shell line of the person's printed, which goes under that line.
    fn shell_printed(&mut self, content: &str, out: &mut Vec<Entry>) {
        let Some((id, at, title)) = self.bang.take() else { return };
        let stdout = between(content, "<bash-stdout>", "</bash-stdout>").unwrap_or_default();
        let stderr = between(content, "<bash-stderr>", "</bash-stderr>").unwrap_or_default();
        let text = readable(&[stdout, stderr].join("\n"));
        if !text.is_empty() {
            out.push(entry(&id, at, with_output(title, String::new(), text)));
        }
    }

    /// Claude Code names the file of an attached picture in a record of its own.
    fn attached(&mut self, record: &Value, at: u64, out: &mut Vec<Entry>) {
        let content = &record["message"]["content"];
        let words = content.as_str().or_else(|| content[0]["text"].as_str());
        if words.is_some_and(|words| words.starts_with("Stop hook feedback:")) {
            self.sent_back = true;
        }
        let Some((id, text, files)) = &mut self.last else { return };
        let blocks = record["message"]["content"].as_array().into_iter().flatten();
        let mut found = false;
        for block in blocks.filter_map(|block| block["text"].as_str()) {
            let path = block.strip_prefix("[Image: source: ").and_then(|it| it.strip_suffix(']'));
            if let Some(path) = path {
                files.push(tools::file(path));
                found = true;
            }
        }
        if found {
            let what = What::Said(Said { text: text.clone(), files: files.clone() });
            out.push(entry(id, at, what));
        }
    }

    fn assistant(&mut self, record: &Value, id: &str, at: u64, out: &mut Vec<Entry>) {
        let blocks = record["message"]["content"].as_array();
        for (number, block) in blocks.into_iter().flatten().enumerate() {
            let id = if number == 0 { id.to_owned() } else { format!("{id}/{number}") };
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().trim().to_owned();
                    if record["isApiErrorMessage"] == true {
                        out.push(entry(&id, at, What::Note { text, bad: true }));
                    } else if !text.is_empty() && text != "No response requested." {
                        out.push(entry(&id, at, What::Wrote { text, writing: false }));
                    }
                }
                Some("thinking") => {
                    let text = block["thinking"].as_str().unwrap_or_default().trim().to_owned();
                    if !text.is_empty() {
                        out.push(entry(&id, at, What::Thought { text }));
                    }
                }
                Some("tool_use") => self.call(block, at, out),
                _ => {}
            }
        }
    }

    fn call(&mut self, block: &Value, at: u64, out: &mut Vec<Entry>) {
        let id = block["id"].as_str().unwrap_or_default();
        let name = block["name"].as_str().unwrap_or_default();
        let input = &block["input"];
        let call = Call { name: name.to_owned(), input: input.clone(), at, number: String::new() };
        match name {
            "TodoWrite" => {
                let todos = input["todos"].as_array().into_iter().flatten().enumerate();
                self.todo = todos
                    .map(|(number, todo)| {
                        let text = todo["content"].as_str().unwrap_or_default().to_owned();
                        let entry = TodoEntry { text, state: todo_state(&todo["status"]) };
                        (number.to_string(), entry)
                    })
                    .collect();
                if self.todo_id.is_empty() {
                    id.clone_into(&mut self.todo_id);
                }
                self.put_todo(at, out);
            }
            "TaskUpdate" => {
                let task = input["taskId"].as_str().unwrap_or_default();
                if input["status"] == "deleted" {
                    self.todo.retain(|(id, _)| id != task);
                } else if let Some((_, entry)) = self.todo.iter_mut().find(|(id, _)| id == task)
                    && !input["status"].is_null()
                {
                    entry.state = todo_state(&input["status"]);
                }
                self.put_todo(at, out);
            }
            "AskUserQuestion" => {
                let first = input["questions"][0]["question"].as_str().unwrap_or_default();
                out.push(entry(id, at, self.question(id, first, None)));
            }
            "ExitPlanMode" => {
                let text = input["plan"].as_str().unwrap_or_default().to_owned();
                out.push(entry(id, at, What::Plan { text }));
            }
            _ if tools::hidden(name) || self.writes_a_plan(input) => {}
            tools::NOTIFIES => {
                let what = What::Wrote { text: tools::notifies(input), writing: false };
                out.push(Entry { notifies: true, ..entry(id, at, what) });
            }
            _ => {
                let title = self.title(name, input);
                out.push(self.goes(id, at, &call, title, RunState::Running));
            }
        }
        self.open.insert(id.to_owned(), call);
    }

    fn result(&mut self, record: &Value, block: &Value, at: u64, out: &mut Vec<Entry>) {
        let id = block["tool_use_id"].as_str().unwrap_or_default();
        let call = self.open.remove(id);
        let what = call.as_ref().map(|call| (call.name.clone(), call.input.clone()));
        self.ended.push_front(Ended { id: id.to_owned(), at, what });
        if let Some(ended) = self.ended.get_mut(COMPARED) {
            ended.what = None;
        }
        self.ended.truncate(ENDED);
        let Some(call) = call else { return };
        let tool = &record["toolUseResult"];
        let failed = block["is_error"] == true;
        // Below the report of an agent stands what Claude Code tells Claude about it.
        let agent = matches!(call.name.as_str(), "Agent" | "Task");
        let reported = agent && tool["status"] == "completed" && tool["content"].is_array();
        let content = if reported { &tool["content"] } else { &block["content"] };
        let mut text = tools::result_text(content);
        if reported {
            text = without_notice(&text).to_owned();
        }
        // What Claude Code tells the model about a run that was stopped or not allowed.
        let boilerplate = text.starts_with("The user doesn't want to proceed")
            || text.starts_with("[Request interrupted");
        let stopped = failed && (boilerplate || record["toolDenialKind"].is_string());
        match call.name.as_str() {
            "TaskCreate" if !failed => {
                let task = tool["task"]["id"].as_str().unwrap_or_default().to_owned();
                let subject = call.input["subject"].as_str().unwrap_or_default().to_owned();
                if self.todo.iter().all(|(_, entry)| entry.state == TodoState::Done) {
                    // The last list is finished, so this begins a new one.
                    self.todo.clear();
                    id.clone_into(&mut self.todo_id);
                }
                self.todo.push((task, TodoEntry { text: subject, state: TodoState::Open }));
                self.put_todo(at, out);
            }
            "AskUserQuestion" => {
                // Each has a row of its own, with its answer below it.
                for (n, (question, said)) in
                    tools::answers(&call.input, tool).into_iter().enumerate()
                {
                    let row = if n == 0 { id.to_owned() } else { format!("{id}:{n}") };
                    let reply = Some(said.unwrap_or("Not answered").to_owned());
                    out.push(entry(&row, at, self.question(&row, question, reply)));
                }
            }
            // The plan that was approved, which the call's own line may not have.
            "ExitPlanMode" => {
                if let Some(text) = tool["plan"].as_str().filter(|text| !text.is_empty()) {
                    out.push(entry(id, at, What::Plan { text: text.to_owned() }));
                }
            }
            "TodoWrite" | "TaskUpdate" | tools::NOTIFIES => {}
            name if tools::hidden(name) || self.writes_a_plan(&call.input) => {}
            name => {
                if !failed && let Some(edited) = tools::edited(name, tool) {
                    return out.push(entry(id, at, edited));
                }
                // What such a result says is meant for Claude Code. The end comes later.
                if !failed
                    && (tool["status"] == "async_launched" || tool["backgroundTaskId"].is_string())
                {
                    let number = [&tool["agentId"], &tool["backgroundTaskId"]];
                    let number = number.into_iter().find(|number| number.is_string());
                    let number = number.unwrap_or(&Value::Null);
                    self.is_for(number, &call.input["description"]);
                    let number = number.as_str().unwrap_or_default().to_owned();
                    let (title, detail) = tools::title(name, &call.input);
                    let detail = match detail.as_str() {
                        "" => "Runs in the background".to_owned(),
                        command => format!("Runs in the background: {command}"),
                    };
                    let running = RunState::Running;
                    out.push(self.goes(id, at, &call, (title, detail), running));
                    self.background.insert(id.to_owned(), Call { number, ..call });
                    return;
                }
                // Claude Code says no more of a command that Claude stopped.
                if name == "TaskStop" && !failed {
                    let is_it = |(_, call): &(&String, &Call)| tool["task_id"] == call.number[..];
                    let which = self.background.iter().find(is_it).map(|(id, _)| id.clone());
                    out.extend(which.and_then(|id| self.over(&id, at, RunState::Stopped, None)));
                }
                let state = match (stopped, failed) {
                    (true, _) => RunState::Stopped,
                    (false, true) => RunState::Failed,
                    (false, false) => RunState::Good,
                };
                let (title, detail) = self.title(name, &call.input);
                let printed = text.strip_prefix("Error: ").filter(|_| failed).unwrap_or(&text);
                // What was stopped or not allowed goes on saying what it was to do.
                let told = tools::tells(name, &call.input).filter(|_| stopped && boilerplate);
                let words = told.is_some() || tools::is_read(name, failed);
                let behind = tools::behind(name, &call.input, printed);
                let (output, more) = match &behind {
                    _ if stopped && boilerplate => first_of(told.unwrap_or_default(), self.most()),
                    Some(behind) if words => first_of(behind, self.most()),
                    None if words => first_of(printed, self.most()),
                    // Read from the top. All that there is more of is Claude Code's own record.
                    Some(behind) => (start_of(behind, OUTPUT), false),
                    None => end_of(printed, self.most(), usize::MAX),
                };
                let exit = text.strip_prefix("Exit code ").and_then(|rest| {
                    rest.split_once('\n').map_or(rest, |(code, _)| code).trim().parse().ok()
                });
                let what = What::Ran(Ran {
                    title,
                    detail,
                    state,
                    output: output.to_owned(),
                    more,
                    exit,
                    took: Some(at.saturating_sub(call.at)),
                    folder: None,
                    icon: tools::icon(name).to_owned(),
                    words,
                });
                out.push(entry(id, at, what));
            }
        }
    }

    /// A tool that was asked about begins to run: the wait before it was the person's, not the
    /// step's. Claude Code writes that down only for tools that change something.
    pub fn goes_on(&mut self, call: &str, at: u64) {
        if let Some(open) = self.open.get_mut(call) {
            open.at = open.at.max(at);
        }
    }

    /// What goes on in the background, and what phones have sent, outlast their conversation.
    pub fn carry(&mut self, before: Reading) {
        self.background = before.background;
        self.tasks = before.tasks;
        self.typed = before.typed;
        self.ours = before.ours;
        self.rows = before.rows;
        self.began = before.began;
    }

    /// Claude Code is gone, and its background work with it.
    pub fn stop_background(&mut self, at: u64) -> Vec<Entry> {
        let stopped = std::mem::take(&mut self.background).into_iter();
        stopped
            .map(|(id, call)| {
                let title = tools::title(&call.name, &call.input);
                self.goes(&id, at, &call, title, RunState::Stopped)
            })
            .collect()
    }

    /// How much of what a row opens to goes with it.
    fn most(&self) -> usize {
        if self.whole { WHOLE } else { OUTPUT }
    }

    /// Fills in what a row opens to: words, which are read from the top.
    fn reads(&self, entry: Entry, words: &str) -> Entry {
        let Entry { what: What::Ran(ran), .. } = entry else { return entry };
        let (start, more) = first_of(words, self.most());
        let ran = Ran { output: start.to_owned(), more, words: true, ..ran };
        Entry { what: What::Ran(ran), ..entry }
    }

    /// The row of a call without what came of it. That of an agent opens to what the agent is told.
    fn goes(
        &self,
        id: &str,
        at: u64,
        call: &Call,
        (title, detail): (String, String),
        state: RunState,
    ) -> Entry {
        let entry = entry(id, at, tools::ran(tools::icon(&call.name), title, detail, state));
        match tools::tells(&call.name, &call.input) {
            Some(order) => self.reads(entry, order),
            None => entry,
        }
    }

    /// What a tool does, with what an agent or a command is for in place of its number.
    pub fn title(&self, name: &str, input: &Value) -> (String, String) {
        let key = match name {
            "SendMessage" => "to",
            "TaskStop" => "task_id",
            _ => return tools::title(name, input),
        };
        let Some(task) = input[key].as_str().and_then(|number| self.tasks.get(number)) else {
            return tools::title(name, input);
        };
        let (title, detail) = tools::title(name, input);
        match name {
            "TaskStop" => (format!("Stop: {task}"), detail),
            _ => (title.replacen("an agent", task, 1), detail),
        }
    }

    fn is_for(&mut self, number: &Value, task: &Value) {
        if let (Some(number), Some(task)) = (number.as_str(), task.as_str())
            && !task.is_empty()
        {
            self.tasks.insert(number.to_owned(), short(task, 80));
        }
    }

    /// The row of a message that an agent wrote to Claude, or another Claude Code on this computer.
    fn told(&mut self, text: &str, id: &str, at: u64) -> Option<Entry> {
        let (tag, from) = FROM_AGENTS.iter().find_map(|tag| Some((*tag, text.find(tag)?)))?;
        let (head, body) = text[from..].split_once('>')?;
        let end = body.rfind(&tag.trim_end().replacen('<', "</", 1)).unwrap_or(body.len());
        let named = |name: &str| between(head, &format!(" {name}=\""), "\"");
        let number = named("from").unwrap_or_default();
        let task = self.tasks.get(number);
        let body = body[..end].trim();
        if let Some(report) = handed_back(body) {
            let title = task.map_or("Subagent finished".to_owned(), |task| finished(task));
            self.handed_back.insert(number.to_owned());
            return Some(self.said_by_an_agent(id, at, title, &report));
        }
        let who = match task {
            Some(task) => task.clone(),
            None if tag == FROM_AGENTS[0] => "an agent".to_owned(),
            None => match named("from-name") {
                Some(name) => format!("another Claude Code ({name})"),
                None => "another Claude Code".to_owned(),
            },
        };
        let body = without_notice(body);
        let first = Reply::read(body).first_words();
        Some(self.said_by_an_agent(id, at, format!("Message from {who}: {first}"), body))
    }

    fn said_by_an_agent(&self, id: &str, at: u64, title: String, words: &str) -> Entry {
        let row = entry(id, at, tools::ran("", title, String::new(), RunState::Good));
        self.reads(row, words)
    }

    /// Claude Code's word that work in the background ended: its row says so. An agent gives a report
    /// then, and may do so again each time that it was told to go on: that is a row where it comes.
    fn background_ended(&mut self, text: &str, id: &str, at: u64, out: &mut Vec<Entry>) {
        let summary = between(text, "<summary>", "</summary>").unwrap_or_default();
        let number = between(text, "<task-id>", "</task-id>").unwrap_or_default();
        let agent = summary.strip_prefix("Agent \"").and_then(|rest| rest.rsplit_once('"'));
        if let Some((task, _)) = agent {
            self.is_for(&number.into(), &task.into());
        }
        // It has only ended a turn of its own, and what it began still runs.
        if agent.is_some_and(|(_, how)| how.contains(WAITS)) {
            return;
        }
        // The Claude Code before this one ended with it. It didn't fail, and nobody knows when that
        // was. There is one word for several of them, which has only their numbers.
        let left = summary.contains("didn't finish before the previous session ended");
        let (state, how) = match between(text, "<status>", "</status>") {
            Some(_) if left => (RunState::Stopped, "stopped"),
            Some("completed") => (RunState::Good, "finished"),
            Some("failed") => (RunState::Failed, "failed"),
            Some("killed" | "stopped") => (RunState::Stopped, "stopped"),
            _ => return,
        };
        // Its report may have come as a message just before.
        let handed_back = self.handed_back.remove(number);
        let told = left || handed_back && state == RunState::Good;
        if let Some((task, _)) = agent.filter(|_| !told) {
            let result = text.split_once("<result>").and_then(|(_, rest)| {
                rest.rsplit_once("</result>").map(|(result, _)| without_notice(result.trim()))
            });
            let title = match state {
                RunState::Good => finished(task),
                _ => format!("Subagent {how}: {task}"),
            };
            let mut row = self.said_by_an_agent(id, at, title, result.unwrap_or_default());
            if let What::Ran(ran) = &mut row.what {
                ran.state = state;
            }
            out.push(row);
        }
        let calls: Vec<String> = match between(text, "<tool-use-id>", "</tool-use-id>") {
            Some(id) => vec![id.to_owned()],
            None => {
                let has = |number: &String| {
                    let is_it = |(_, call): &(&String, &Call)| call.number == *number;
                    self.background.iter().find(is_it).map(|(id, _)| id.clone())
                };
                numbers(text).iter().filter_map(has).collect()
            }
        };
        let code = summary.rsplit_once("(exit code ").and_then(|(_, rest)| rest.split_once(')'));
        let exit = code.and_then(|(code, _)| code.parse().ok());
        for id in calls {
            let mut row = self.over(&id, at, state, exit);
            if let Some(Entry { what: What::Ran(ran), .. }) = row.as_mut().filter(|_| left) {
                ran.took = None;
            }
            out.extend(row);
        }
    }

    /// The row of a call whose work in the background has come to its end.
    fn over(&mut self, id: &str, at: u64, state: RunState, exit: Option<i32>) -> Option<Entry> {
        let call = self.background.remove(id)?;
        let title = tools::title(&call.name, &call.input);
        let mut row = self.goes(id, at, &call, title, state);
        if let What::Ran(ran) = &mut row.what {
            ran.exit = exit;
            ran.took = Some(at.saturating_sub(call.at));
        }
        Some(row)
    }

    fn writes_a_plan(&self, input: &Value) -> bool {
        let file = input["file_path"].as_str();
        let below = |(paths, plans): &(Paths, String)| paths.below(file?, plans);
        self.plans.as_ref().and_then(below).is_some()
    }

    /// `row`: the call itself for its first question, which the card belongs to.
    fn question(&self, row: &str, question: &str, reply: Option<String>) -> What {
        What::Asked {
            ask: self.asks.get(row).cloned().unwrap_or_default(),
            title: short(question, 120),
            detail: String::new(),
            reply,
        }
    }

    fn put_todo(&self, at: u64, out: &mut Vec<Entry>) {
        if self.todo.is_empty() {
            return;
        }
        let entries = self.todo.iter().map(|(_, entry)| entry.clone()).collect();
        out.push(entry(&format!("todo:{}", self.todo_id), at, What::Todo { entries }));
    }

    /// Messages that the person sent while Claude worked.
    fn queue(&mut self, record: &Value, at: u64, out: &mut Vec<Entry>) {
        self.coming |= record["operation"] == "dequeue";
        let text = record["content"].as_str().unwrap_or_default().trim();
        // Claude Code queues what it tells itself too.
        let own = text.starts_with("<task-notification>") || is_its_own(text);
        match record["operation"].as_str() {
            Some("enqueue") if own && at >= self.began => {
                self.others += 1;
                self.waited += u64::from(self.turn);
            }
            Some("enqueue") if own => {}
            Some(_) if own => self.others = self.others.saturating_sub(1),
            // Between the person's and others it names none, and they need not leave in the order in
            // which they came.
            Some("dequeue") if text.is_empty() && self.others > 0 => match self.queued.is_empty() {
                true => self.others -= 1,
                false => self.unnamed += 1,
            },
            Some("enqueue") if !text.is_empty() && at >= self.began => {
                let pictured = text.contains("[Image #");
                let text = as_written(text);
                let time = record["timestamp"].as_str().unwrap_or_default();
                let typed = self.phone(&text, at);
                let again = typed.as_ref().and_then(|typed| typed.id.clone());
                let id = self.row(format!("{QUEUED}{time}"), again);
                if typed.is_some() {
                    self.ours.insert(id.clone());
                }
                let phone = typed.map(|typed| (typed.words, typed.files));
                out.push(Entry { phone, ..said(&id, at, text.clone(), true) });
                if pictured {
                    self.pictured.insert(id.clone());
                }
                self.queued.push((id, text, at));
            }
            Some(operation @ ("dequeue" | "remove")) => {
                let Some(which) = self.leaves(text) else { return };
                if operation == "dequeue" {
                    return self.left(which, at, out);
                }
                let (id, text, _) = self.queued.remove(which);
                out.push(said(&id, at, text, false));
            }
            Some("popAll") => {
                let Some(which) = self.leaves(text) else { return };
                self.popped.push(self.queued.remove(which).0);
            }
            _ => {}
        }
    }

    /// This one has left the queue, and its own record follows.
    fn left(&mut self, which: usize, at: u64, out: &mut Vec<Entry>) {
        let gone = self.queued.remove(which);
        out.push(said(&gone.0, at, gone.1.clone(), false));
        self.dequeued.push(gone);
    }

    /// Claude has got a message with these words of the person's, or one that isn't the person's. If
    /// one has left the queue without a word of which, it was this.
    fn was_next(&mut self, words: Option<&str>, at: u64, out: &mut Vec<Entry>) {
        if self.unnamed == 0 {
            return;
        }
        self.unnamed -= 1;
        let Some(words) = words else {
            self.others = self.others.saturating_sub(1);
            return;
        };
        // The queue may have written it otherwise, and then it is the oldest.
        let same = self.queued.iter().position(|(_, waiting, _)| waiting == words);
        if !self.queued.is_empty() {
            self.left(same.unwrap_or(0), at, out);
        }
    }

    /// Which message leaves the queue. A record without words means the oldest. One that names
    /// what isn't here is about something that Claude Code told itself.
    fn leaves(&self, named: &str) -> Option<usize> {
        if named.is_empty() {
            return (!self.queued.is_empty()).then_some(0);
        }
        let named = as_written(named);
        self.queued.iter().position(|(_, waiting, _)| *waiting == named)
    }

    fn delivered(&mut self, text: &str, id: &str, at: u64, out: &mut Vec<Entry>) {
        if self.is_news(text) {
            self.hears(text);
            return self.background_ended(text, id, at, out);
        }
        if self.is_from_agents(text) {
            self.heard = None;
            return out.extend(self.told(text, id, at));
        }
        let which = self.queued.iter().position(|(_, waiting, _)| waiting == text);
        if let Some(which) = which {
            let (id, text, _) = self.queued.remove(which);
            out.push(said(&id, at, text, false));
        }
        // In the middle of a turn it has left the queue already.
        self.asked |= self.by_person || !is_its_own(text);
    }
}

fn entry(id: &str, at: u64, what: What) -> Entry {
    let id = id.to_owned();
    Entry { id, at, what, waits: false, phone: None, notifies: false }
}

fn said(id: &str, at: u64, text: String, waits: bool) -> Entry {
    Entry { waits, ..entry(id, at, What::Said(Said { text, files: Vec::new() })) }
}

fn todo_state(status: &Value) -> TodoState {
    match status.as_str() {
        Some("in_progress") => TodoState::Doing,
        Some("completed") => TodoState::Done,
        _ => TodoState::Open,
    }
}

/// What Claude Code's word about work in the background is about. Most often it is one thing.
fn numbers(text: &str) -> Vec<String> {
    let head = text.split("<summary>").next().unwrap_or_default();
    let numbers = head.split("<task-id>").skip(1);
    numbers.filter_map(|rest| rest.split("</task-id>").next()).map(str::to_owned).collect()
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let after = &text[text.find(open)? + open.len()..];
    Some(&after[..after.find(close)?])
}

/// A message without what Claude Code put into it: the tags around a long paste and the marks
/// of attached pictures.
fn as_written(text: &str) -> String {
    let lines = text.lines().filter(|line| {
        !line.starts_with("<pasted_content ") && !line.starts_with("</pasted_content")
    });
    let mut text = lines.collect::<Vec<_>>().join("\n");
    let mut from = 0;
    while let Some(start) = text[from..].find("[Image #").map(|found| from + found) {
        let number = &text[start + "[Image #".len()..];
        let digits = number.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && number[digits..].starts_with(']') {
            let mut end = start + "[Image #".len() + digits + 1;
            end += usize::from(text[end..].starts_with(' '));
            text.replace_range(start..end, "");
            from = start;
        } else {
            from = start + 1;
        }
    }
    text.trim().to_owned()
}

/// The most of what a command printed that a phone gets.
const PRINTED: usize = 8000;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The records of Claude Code 2.1.358 for commands of its own.
    #[test]
    fn what_a_command_printed_is_in_the_conversation() {
        let at = "2026-12-29T18:45:00.000Z";
        let printed = |uuid: &str, content: &str| {
            json!({ "type": "system", "subtype": "local_command", "content": content,
                    "uuid": uuid, "timestamp": at })
            .to_string()
        };
        let out = "<local-command-stdout>";
        let end = "</local-command-stdout>";
        let records = [
            printed("a", "<command-name>/context</command-name>"),
            printed("b", &format!("{out} \u{1b}[1mContext usage\u{1b}[22m\n21.8k tokens{end}")),
            printed("c", &format!("{out}Settings dialog dismissed{end}")),
            printed("d", &format!("{out}Usage: /btw &lt;your question&gt;{end}")),
            json!({ "type": "system", "subtype": "informational", "level": "notice",
                    "content": "Usage limit reached · set to continue automatically at 9:30pm",
                    "uuid": "e", "timestamp": at })
            .to_string(),
        ];
        let mut reading = Reading::default();
        let entries: Vec<Entry> = records.iter().flat_map(|record| reading.line(record)).collect();
        assert_eq!(entries.len(), 3);
        assert!(matches!(&entries[2].what, What::Note { text, .. }
            if text.ends_with("at 9:30pm")));
        assert!(matches!(&entries[0].what, What::Ran(Ran { title, output, .. })
            if title == "/context" && output == "Context usage\n21.8k tokens"));
        assert!(matches!(&entries[1].what, What::Note { text, .. }
            if text == "Usage: /btw <your question>"));
    }

    /// The records of Claude Code 2.1.358 for a message that waited for the end of the answer.
    #[test]
    fn a_shell_line_of_the_person_has_what_it_printed_under_it() {
        let at = "2026-12-29T19:52:00.000Z";
        let record = |uuid: &str, content: &str| {
            json!({ "type": "user", "uuid": uuid, "timestamp": at,
                    "message": { "role": "user", "content": content } })
            .to_string()
        };
        let mut reading = Reading::default();
        let entries: Vec<Entry> = [
            record("a", "<bash-input>echo <a>; false</bash-input>"),
            record("b", "<bash-stdout>\u{1b}[31mred\u{1b}[0m &lt;a&gt;</bash-stdout><bash-stderr>no</bash-stderr>"),
        ]
        .iter()
        .flat_map(|line| reading.line(line))
        .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, entries[1].id, "one row");
        assert!(matches!(&entries[1].what, What::Ran(Ran { title, output, .. })
            if title == "! echo <a>; false" && output == "red <a>\nno"));
    }

    /// What agents say to each other is read from its top, and all of it can be asked for.
    #[test]
    fn words_of_agents_begin_at_their_top_and_go_to_their_end() {
        let long = |first: &str| format!("{first}\n\n{}The end.", "- A point.\n\n".repeat(900));
        let (order, report) = (long("Check **the shop**."), long("All is well."));
        let call = |name: &str, input: Value| {
            json!({ "type": "assistant", "uuid": "a", "message": { "content": [
                { "type": "tool_use", "id": "t", "name": name, "input": input }] } })
        };
        let result = |tool: Value, content: Value| {
            json!({ "type": "user", "uuid": "r", "toolUseResult": tool, "message": { "content": [
                { "type": "tool_result", "tool_use_id": "t", "content": content }] } })
        };
        let words = |text: &str| json!([{ "type": "text", "text": text }]);
        let agent = || call("Agent", json!({ "description": "Look", "prompt": order }));
        let number = "agentId: a1b2 (use SendMessage to go on)";
        let both = json!([{ "type": "text", "text": report }, { "type": "text", "text": number }]);
        let ended = json!({ "type": "user", "uuid": "n", "message": { "content": format!(
            "<task-notification>\n<status>completed</status>\n<summary>Agent \"Look\" \
             finished</summary>\n<result>{report}</result>\n</task-notification>") } });
        let sent = json!({ "to": "reviewer", "message": order });
        let web = json!({ "url": "https://example.com", "prompt": "Is all well?" });
        // Which lines there are, which row, and what that opens to.
        let rows = [
            (vec![agent()], "t", &order),
            (
                vec![agent(), result(json!({ "status": "async_launched" }), words(number))],
                "t",
                &order,
            ),
            (
                vec![
                    agent(),
                    result(json!({ "status": "completed", "content": words(&report) }), both),
                ],
                "t",
                &report,
            ),
            (vec![ended], "n", &report),
            (
                vec![call("SendMessage", sent), result(Value::Null, "{\"success\":true}".into())],
                "t",
                &order,
            ),
            (vec![call("WebFetch", web), result(Value::Null, words(&report))], "t", &report),
        ];
        for (records, row, all) in rows {
            let lines: Vec<String> = records.iter().map(Value::to_string).collect();
            let mut reading = Reading::default();
            let entries = lines.iter().flat_map(|line| reading.line(line));
            let Some(Entry { id, what: What::Ran(ran), .. }) = entries.last() else {
                panic!("{records:?}")
            };
            assert_eq!((id.as_str(), ran.words, ran.more), (row, true, true));
            assert!(ran.output.len() <= OUTPUT && ran.output.ends_with("- A point."));
            assert!(all.starts_with(&ran.output));
            let lines: Vec<_> = lines.into_iter().map(String::into_bytes).collect();
            assert_eq!(crate::whole::of(row, &lines).as_ref(), Some(all));
        }
        // What a command printed is read from its end, as before, and an error is no words.
        let mut reading = Reading::default();
        let mut shown = |record: Value| match reading.line(&record.to_string()).pop() {
            Some(Entry { what: What::Ran(ran), .. }) => ran,
            _ => panic!("no row"),
        };
        shown(call("Bash", json!({ "command": "cat notes" })));
        let ran = shown(result(Value::Null, words(&report)));
        assert!(ran.output.ends_with("The end.") && ran.more && !ran.words);
        // A report can look like a tool's own record, and still it is a report.
        for report in ["[]", "{\"till\":\"right\"}", "Error: none of the codes ends."] {
            shown(agent());
            assert_eq!(shown(result(Value::Null, words(report))).output, report);
        }
        shown(agent());
        let mut refused = result(Value::Null, "The user doesn't want to proceed with this.".into());
        refused["message"]["content"][0]["is_error"] = json!(true);
        let ran = shown(refused);
        assert!(ran.words && order.starts_with(&ran.output) && ran.more, "{ran:?}");
        shown(agent());
        let mut failed =
            result(Value::Null, "<tool_use_error>No such agent</tool_use_error>".into());
        failed["message"]["content"][0]["is_error"] = true.into();
        assert!(!shown(failed).words);
    }

    /// The records of Claude Code 2.1.358 for a subagent that runs in the background.
    #[test]
    fn background_work_runs_until_its_end_is_told() {
        let records = [
            json!({ "type": "assistant", "uuid": "a", "message": { "content": [{ "type": "tool_use",
                "id": "t1", "name": "Agent", "input": { "description": "Count lines" } }] } }),
            json!({ "type": "user", "uuid": "b",
                "toolUseResult": { "status": "async_launched", "isAsync": true },
                "message": { "content": [{ "type": "tool_result", "tool_use_id": "t1",
                    "content": "Async agent launched successfully. (internal)" }] } }),
            json!({ "type": "user", "uuid": "c", "message": { "content":
                "<task-notification>\n<tool-use-id>t1</tool-use-id>\n<status>completed</status>" } }),
        ];
        let mut reading = Reading::default();
        let entries: Vec<Entry> =
            records.iter().flat_map(|record| reading.line(&record.to_string())).collect();
        let states: Vec<_> = entries
            .iter()
            .map(|entry| match &entry.what {
                What::Ran(Ran { state, output, .. }) => {
                    (entry.id.as_str(), *state, output.as_str())
                }
                other => panic!("{other:?}"),
            })
            .collect();
        use RunState::{Good, Running, Stopped};
        assert_eq!(states, [("t1", Running, ""), ("t1", Running, ""), ("t1", Good, "")]);
        // Claude Code that goes takes with it what has not ended.
        reading.line(&records[0].to_string());
        reading.line(&records[1].to_string());
        let left = reading.stop_background(0);
        assert!(matches!(&left[..], [Entry { what: What::Ran(Ran { state: Stopped, .. }), .. }]));
    }

    /// As 2.1.358 writes it, which says nothing more of a command that Claude has stopped.
    #[test]
    fn a_command_that_claude_stops_in_the_background_is_over() {
        let mut reading = Reading::default();
        let mut shown = |record: Value| {
            let entries = reading.line(&record.to_string());
            let rows = entries.into_iter().map(|entry| match entry.what {
                What::Ran(ran) => (entry.id, ran.title, ran.state),
                other => panic!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        let call = |id: &str, name: &str, input: Value| {
            json!({ "type": "assistant", "uuid": "c", "message": { "content": [
                { "type": "tool_use", "id": id, "name": name, "input": input }] } })
        };
        let result = |id: &str, told: Value| {
            json!({ "type": "user", "uuid": "r", "toolUseResult": told, "message": { "content": [
                { "type": "tool_result", "tool_use_id": id, "content": "Told." }] } })
        };
        let row = |id: &str, title: &str, state| (id.to_owned(), title.to_owned(), state);
        use RunState::{Good, Running, Stopped};
        for (id, number, title) in [("t1", "b1", "Wait for the tea"), ("t2", "b2", "Serve")] {
            let input = json!({ "command": "sleep 300", "description": title });
            shown(call(id, "Bash", input));
            let began = shown(result(id, json!({ "stdout": "", "backgroundTaskId": number })));
            assert_eq!(began, [row(id, title, Running)]);
        }
        let title = "Stop: Wait for the tea";
        assert_eq!(
            shown(call("t3", "TaskStop", json!({ "task_id": "b1" }))),
            [row("t3", title, Running)]
        );
        let told = json!({ "message": "Successfully stopped task: b1 (sleep 300)",
            "task_id": "b1", "task_type": "local_bash", "command": "sleep 300" });
        let over = [row("t1", "Wait for the tea", Stopped), row("t3", title, Good)];
        assert_eq!(shown(result("t3", told)), over);
        // The other one runs on.
        assert!(reading.is_in_background());
    }

    /// As 2.1.358 writes it: the queue has the bare message, and the turn begins with more words.
    #[test]
    fn a_message_of_another_claude_code_is_not_the_persons() {
        let message = "<cross-session-message from=\"uds:/tmp/a.sock\" from-name=\"shop\">\nThe tests \
                       pass.\n</cross-session-message>";
        let queue = |operation: &str, content: Option<&str>| {
            let mut record = json!({"type": "queue-operation", "operation": operation,
                                    "timestamp": "2026-12-31T05:02:01.869Z"});
            if let Some(content) = content {
                record["content"] = content.into();
            }
            record
        };
        let mut reading = Reading::default();
        for record in [queue("enqueue", Some(message)), queue("dequeue", None)] {
            assert!(reading.line(&record.to_string()).is_empty());
        }
        let begins = json!({"type": "user", "uuid": "u", "isMeta": true, "origin": {"kind": "peer"},
            "message": {"content": format!("Another Claude session sent a message:\n{message}\n\nThis \
                                            came from another Claude session")}});
        let row = |entries: Vec<Entry>| match &entries[..] {
            [Entry { what: What::Ran(ran), .. }] => (ran.title.clone(), ran.output.clone()),
            other => panic!("{} rows", other.len()),
        };
        let title = "Message from another Claude Code (shop): The tests pass.";
        let shown = (title.to_owned(), "The tests pass.".to_owned());
        assert_eq!(row(reading.line(&begins.to_string())), shown);
        assert!(reading.turn && reading.news && reading.unasked == 1);
        // One that comes while Claude works begins nothing.
        let given = json!({"type": "attachment", "attachment": {"type": "queued_command",
            "prompt": message, "commandMode": "prompt", "origin": {"kind": "peer"}}});
        let removed = queue("remove", Some(message));
        for record in [queue("enqueue", Some(message)), removed] {
            assert!(reading.line(&record.to_string()).is_empty());
        }
        assert_eq!(row(reading.line(&given.to_string())), shown);
        assert_eq!((reading.unasked, reading.waiting().len()), (1, 0));
    }

    /// As 2.1.358 writes what its agents say and do.
    #[test]
    fn agents_are_called_by_what_they_are_for() {
        let (number, mut reading) = ("a1b2c3d4e5f60718a", Reading::default());
        let mut shown = |record: Value| {
            let entries = reading.line(&record.to_string());
            let rows = entries.into_iter().map(|entry| match entry.what {
                What::Ran(ran) => (ran.title, ran.state, ran.output),
                other => panic!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        let given = |prompt: String| {
            json!({ "type": "attachment", "uuid": "g",
                "attachment": { "type": "queued_command", "prompt": prompt } })
        };
        let writes = |words: &str| {
            given(format!("<agent-message from=\"{number}\">\n{words}\n</agent-message>"))
        };
        let row = |title: &str, state: RunState, output: &str| {
            vec![(title.to_owned(), state, output.to_owned())]
        };
        use RunState::{Good, Running, Stopped};
        assert_eq!(shown(writes("Hi.")), row("Message from an agent: Hi.", Good, "Hi."));
        let known = json!({ "type": "attachment", "attachment": { "type": "task_status",
            "taskId": number, "taskType": "local_agent", "description": "Review the shop" } });
        assert!(shown(known).is_empty());
        let words = "**Two** faults, see `a.py`.\n\n- One.</p>\n- Two.";
        let notice = "<artifact-content-authored-by-others/>\nThis agent read Artifact content.\n";
        let title = "Message from Review the shop: Two faults, see a.py.";
        assert_eq!(shown(writes(words)), row(title, Good, words));
        assert_eq!(shown(writes(&format!("{notice}{words}"))), row(title, Good, words));
        let call = |id: &str, name: &str, input: Value| {
            json!({ "type": "assistant", "uuid": "c", "message": { "content": [
                { "type": "tool_use", "id": id, "name": name, "input": input }] } })
        };
        let result = |id: &str, printed: &str| {
            json!({ "type": "user", "uuid": "r", "message": { "content": [
                { "type": "tool_result", "tool_use_id": id, "content": printed }] } })
        };
        let title = "Message to Review the shop: Go on";
        let input = json!({ "to": number, "summary": "Go on", "message": "Go on.\nThen stop." });
        let message = "Go on.\nThen stop.";
        assert_eq!(shown(call("s", "SendMessage", input)), row(title, Running, message));
        let printed = "{\"success\":true,\"message\":\"Message queued\"}";
        assert_eq!(shown(result("s", printed)), row(title, Good, message));
        let stops = call("t", "TaskStop", json!({ "task_id": number }));
        assert_eq!(shown(stops), row("Stop: Review the shop", Running, ""));
        // Its reports. Each may come with the number of the call that began it, or without.
        let told = |status: &str, how: &str| {
            given(format!(
                "<task-notification>\n<task-id>{number}</task-id>\n<status>{status}</status>\n\
                 <summary>Agent \"Review the shop\" {how}</summary>\n<result>Two \
                 faults.\nBoth repaired.</result>\n</task-notification>"
            ))
        };
        let report = "Two faults.\nBoth repaired.";
        let title = "Subagent finished: Review the shop";
        assert_eq!(shown(told("completed", "finished")), row(title, Good, report));
        let title = "Subagent stopped: Review the shop";
        assert_eq!(shown(told("killed", "was stopped by Claude")), row(title, Stopped, report));
        assert!(shown(told("completed", "is waiting on its own background work")).is_empty());
        let again = "<task-notification>\n<summary>Agent \"Review the shop\" is working again: \
                     another agent sent it a message</summary>\n</task-notification>";
        assert!(shown(given(again.to_owned())).is_empty());
    }

    /// Somebody ends Claude Code and all that works in it, and comes back to the conversation.
    #[test]
    fn what_worked_when_claude_code_ended_does_not_run_on_after_a_resume() {
        let mut reading = Reading::default();
        let mut shown = |record: Value| {
            let entries = reading.line(&record.to_string());
            let rows = entries.into_iter().map(|entry| match entry.what {
                What::Ran(ran) => (entry.id, ran.title, ran.state, ran.took),
                other => panic!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        let mut begins = |id: &str, number: &str, name: &str, input: Value| {
            let uses = json!({ "type": "tool_use", "id": id, "name": name, "input": input });
            shown(json!({ "type": "assistant", "uuid": "c", "message": { "content": [uses] } }));
            let given = json!({ "type": "tool_result", "tool_use_id": id, "content": "Started." });
            let key = if name == "Agent" { "agentId" } else { "backgroundTaskId" };
            let mut started = json!({ "type": "user", "uuid": "r",
                "message": { "content": [given] }, "toolUseResult": { "stdout": "" } });
            if name == "Agent" {
                started["toolUseResult"]["status"] = "async_launched".into();
            }
            started["toolUseResult"][key] = number.into();
            shown(started)
        };
        let agent = |task: &str| json!({ "description": task, "prompt": task });
        for (id, number, task) in [
            ("t1", "a1", "Pine"),
            ("t2", "a2", "Larch"),
            ("t3", "a3", "Cedar"),
            ("t5", "a5", "Oak"),
        ] {
            let row = begins(id, number, "Agent", agent(task));
            assert_eq!(row[0].2, RunState::Running, "{row:?}");
        }
        let watches = json!({ "command": "tail -f log", "description": "Watch the log" });
        assert_eq!(begins("t4", "b1", "Bash", watches)[0].2, RunState::Running);
        let note = |ids: &[&str], status: &str, call: &str, summary: &str| {
            let ids: String = ids.iter().map(|id| format!("<task-id>{id}</task-id>\n")).collect();
            json!({ "type": "user", "uuid": "n", "queueTranscriptOnly": true,
                "origin": { "kind": "task-notification" }, "message": { "content": format!(
                    "<task-notification>\n{ids}{call}<status>{status}</status>\n\
                     <summary>{summary}</summary>\n</task-notification>") } })
        };
        let mut ends = |ids: &[&str], status: &str, call: &str, summary: &str| {
            let rows = shown(note(ids, status, call, summary)).into_iter();
            rows.map(|(id, _, state, took)| (id, state, took.is_some())).collect::<Vec<_>>()
        };
        let row = |id: &str, state: RunState, took: bool| (id.to_owned(), state, took);
        // Two have ended before, and one of them told nobody.
        let (good, stopped) = (RunState::Good, RunState::Stopped);
        let call = "<tool-use-id>t2</tool-use-id>\n";
        let done = ends(&["a2"], "completed", call, "Agent \"Larch\" finished");
        assert_eq!(done, [row("n", good, false), row("t2", good, true)]);
        let late = "Agent \"Oak\" finished before the previous session ended, but its result was \
                    never reported";
        let done = ends(&["a5"], "completed", "", late);
        assert_eq!(done, [row("n", good, false), row("t5", good, true)]);
        // One word for several, and one for each of the others.
        let summary = "3 tasks didn't finish before the previous session ended: \"Pine\" (a1), \
                       \"Larch\" (a2), \"Watch the log\" (b1).";
        let all = [row("t1", stopped, false), row("t4", stopped, false)];
        assert_eq!(ends(&["a1", "a2", "b1", "a9"], "failed", "", summary), all);
        assert_eq!(ends(&["a1", "a2", "b1", "a9"], "stopped", "", summary), []);
        let summary = "Agent \"Cedar\" didn't finish before the previous session ended";
        assert_eq!(ends(&["a3"], "failed", "", summary), [row("t3", stopped, false)]);
    }

    #[test]
    fn a_stop_hook_that_sends_claude_on_leaves_the_turn_open() {
        let mut reading = Reading::default();
        let mut open = |record: Value| {
            reading.line(&record.to_string());
            (reading.turn, reading.round)
        };
        let asked = json!({"type": "user", "message": {"content": "Do it"}});
        let feedback = json!({"type": "user", "isMeta": true, "message":
            {"content": "Stop hook feedback:\nnot yet"}});
        let summary = |refused: bool| {
            json!({"type": "system", "subtype": "stop_hook_summary",
                "preventedContinuation": refused, "hookErrors": []})
        };
        // As `/goal` writes it, round after round.
        assert_eq!(open(asked.clone()), (true, None));
        assert_eq!(open(feedback.clone()), (true, None));
        assert_eq!(open(summary(false)), (true, Some(Round::SentOn)));
        let answer = json!({"type": "assistant", "message": {"content": []}});
        assert_eq!(open(answer), (true, None));
        assert_eq!(open(summary(false)), (false, Some(Round::Over)));
        // Another hook says to stop, which wins.
        assert_eq!(open(asked.clone()), (true, None));
        assert_eq!(open(feedback), (true, None));
        assert_eq!(open(summary(true)), (false, Some(Round::Over)));
        // A hook that only fails sends Claude nowhere.
        assert_eq!(open(asked), (true, None));
        let failed = json!({"type": "system", "subtype": "stop_hook_summary",
            "hookErrors": ["Failed with non-blocking status code"]});
        assert_eq!(open(failed), (false, Some(Round::Over)));
    }

    #[test]
    fn a_turn_is_open_until_something_says_that_it_is_over() {
        let user = |text: &str| json!({"type": "user", "message": {"content": text}});
        let mut reading = Reading::default();
        let mut open = |record: Value| {
            reading.line(&record.to_string());
            reading.turn
        };
        assert!(!open(user("<command-name>/model</command-name>")));
        assert!(open(user("Do it")));
        assert!(!open(user("[Request interrupted by user]")));
        // A command of the person's own, once Claude reads it.
        assert!(!open(user("<command-name>/hello</command-name>")));
        assert!(open(json!({"type": "api-request"})));
        assert!(open(json!({"type": "assistant", "message": {"content": []}})));
        assert!(!open(json!({"type": "system", "subtype": "stop_hook_summary"})));
        assert!(!open(json!({"type": "system", "subtype": "turn_duration"})));
        assert!(open(user("<task-notification>done</task-notification>")));
        assert!(!open(json!({"type": "assistant", "isApiErrorMessage": true,
                             "message": {"content": []}})));
        for own in ["agent-message", "cross-session-message"] {
            assert!(open(user(&format!("<{own} from=\"a\">\nDone\n</{own}>"))));
            assert!(!open(json!({"type": "system", "subtype": "turn_duration"})));
        }
        let resets = "Your claude.ai usage limit has reset. Continue the task you were working on \
                      when the limit was reached; do not repeat work that is already complete.";
        assert!(open(user(resets)));
        // Nobody asked for that one, and somebody for the next.
        assert!(reading.news);
        reading.line(&user("Go on").to_string());
        assert!(reading.turn && !reading.news);
        // The person's own.
        let asks = "Your claude.ai usage limit was reached. Why?";
        let said = reading.line(&user(asks).to_string());
        assert!(matches!(&said[0].what, What::Said(said) if said.text == asks));
    }

    #[test]
    fn a_queued_message_is_one_item() {
        let at = "2026-12-29T13:53:54.417Z";
        let text = "Also say the word banana";
        let records = [
            json!({"type": "queue-operation", "operation": "enqueue", "content": text, "timestamp": at}),
            json!({"type": "queue-operation", "operation": "dequeue", "timestamp": at}),
            json!({"type": "user", "uuid": "u1", "promptSource": "queued", "message": {"content": text}}),
        ];
        let mut reading = Reading::default();
        let entries: Vec<Entry> =
            records.iter().flat_map(|record| reading.line(&record.to_string())).collect();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.id == entries[0].id), "one id for all of them");
        assert!(!entries[2].waits);
        let two = ["six", "seven"];
        let mut records = Vec::new();
        for (text, at) in two.iter().zip([at, "2026-12-29T13:53:55.000Z"]) {
            records.push(json!({"type": "queue-operation", "operation": "enqueue",
                                "content": text, "timestamp": at}));
        }
        let left = json!({"type": "queue-operation", "operation": "dequeue"});
        records.extend([left.clone(), left]);
        for text in two {
            records.push(json!({"type": "user", "uuid": text, "message": {"content": text}}));
        }
        let mut reading = Reading::default();
        let mut ids: Vec<String> = records
            .iter()
            .flat_map(|record| reading.line(&record.to_string()))
            .map(|entry| entry.id)
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 2, "{ids:?}");
    }

    /// With a message of another session, or news of Claude Code's own, in the same queue. A row that
    /// says too early that Claude has it would be wrong for as long as the other one's turn takes.
    #[test]
    fn what_leaves_the_queue_without_a_word_is_what_claude_gets_next() {
        let peer = "<cross-session-message from=\"a\">\nhello\n</cross-session-message>";
        let news = "<task-notification>\n<status>completed</status>\n</task-notification>";
        let queue = |operation: &str, content: Option<&str>| {
            let mut record = json!({"type": "queue-operation", "operation": operation,
                                    "timestamp": "2026-12-31T05:23:47.331Z"});
            if let Some(content) = content {
                record["content"] = content.into();
            }
            record.to_string()
        };
        let got = |text: &str| match text == peer {
            true => json!({"type": "user", "uuid": "p", "isMeta": true, "origin": {"kind": "peer"},
                "message": {"content": format!("Another Claude session sent a message:\n{peer}")}}),
            false => json!({"type": "user", "uuid": text, "message": {"content": text}}),
        };
        for other in [peer, news] {
            // As they came, and then with the person's first although it came last.
            for order in [[other, "go on"], ["go on", other]] {
                let mut reading = Reading::default();
                reading.line(&queue("enqueue", Some(other)));
                let row = reading.line(&queue("enqueue", Some("go on"))).remove(0).id;
                for text in order {
                    let mut entries = reading.line(&queue("dequeue", None));
                    // With both of them in there, nobody can know which it is.
                    assert!(entries.is_empty() || text == order[1], "{order:?}");
                    entries.extend(reading.line(&got(text).to_string()));
                    let taken = entries.iter().any(|entry| entry.id == row && !entry.waits);
                    assert_eq!(taken, text == "go on", "{order:?}");
                    assert!(entries.iter().all(|entry| entry.id != "go on"), "no second row");
                }
                assert!(reading.waiting().is_empty());
                // Nothing is left over, and the next one is known at once again.
                reading.line(&queue("enqueue", Some("and then")));
                assert_eq!(reading.line(&queue("dequeue", None)).len(), 1);
            }
        }
    }

    /// Claude Code queues what it tells itself too, and a person may say the same twice.
    #[test]
    fn what_leaves_the_queue_is_what_was_named() {
        let mut reading = Reading::default();
        let mut queue = |operation: &str, text: &str, second: u8| {
            let at = format!("2026-12-30T07:00:0{second}.000Z");
            let record = json!({"type": "queue-operation", "operation": operation,
                                "content": text, "timestamp": at});
            let entries = reading.line(&record.to_string());
            (entries.into_iter().map(|entry| entry.id).collect::<Vec<_>>(), reading.waiting().len())
        };
        let (first, second) =
            ("queued:2026-12-30T07:00:01.000Z", "queued:2026-12-30T07:00:02.000Z");
        assert_eq!(queue("enqueue", "go on", 1), (vec![first.to_owned()], 1));
        assert_eq!(queue("enqueue", "go on", 2), (vec![second.to_owned()], 2));
        let others = [
            "<agent-message from=\"a\">go on</agent-message>",
            "<cross-session-message from=\"a\" from-name=\"b\">\ngo on\n</cross-session-message>",
            "<task-notification>x",
        ];
        for own in others {
            assert_eq!(queue("enqueue", own, 3), (vec![], 2));
            assert_eq!(queue("remove", own, 4), (vec![], 2));
        }
        assert_eq!(queue("dequeue", "", 5), (vec![first.to_owned()], 1));
        let user = json!({"type": "user", "uuid": "u", "message": {"content": "go on"}});
        assert_eq!(reading.line(&user.to_string())[0].id, first);
        assert_eq!(reading.waiting().len(), 1);
    }

    /// A message of a phone's is known when it is written down, and one with the same words
    /// later, or from before, is another.
    #[test]
    fn what_a_phone_typed_is_known_once() {
        let at = "2026-12-29T23:42:42.000Z";
        let time = millis(at).unwrap();
        let user = |uuid: &str, text: &str| {
            json!({"type": "user", "uuid": uuid, "timestamp": at, "message": {"content": text}})
                .to_string()
        };
        let operation = |operation: &str, text: &str| {
            json!({"type": "queue-operation", "operation": operation, "content": text,
                   "timestamp": at})
            .to_string()
        };
        let typed = |id: Option<&str>, words: &str, files: &[&str], at| Typed {
            serial: 0,
            id: id.map(str::to_owned),
            words: words.to_owned(),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            at,
            ..Typed::default()
        };
        let mut reading = Reading::default();
        // One that was written before it was typed is not it.
        reading.typed.push(typed(Some("queued:held"), "go on", &[], time + 60_000));
        assert_eq!(reading.line(&user("old", "go on"))[0].id, "old");
        reading.typed[0].at = time;
        assert_eq!(reading.line(&user("new", "go on"))[0].id, "queued:held");
        assert!(reading.is_ours("queued:held") && reading.typed.is_empty());
        assert_eq!(reading.line(&user("later", "go on"))[0].id, "later");
        // Also when the transcript is read again, by the next main process too.
        let mut again = Reading { rows: reading.rows.clone(), ..Reading::default() };
        assert_eq!(again.line(&user("new", "go on"))[0].id, "queued:held");

        // Its files go with it into the queue, also where one stands in the words as its path.
        reading.typed.push(typed(None, "review", &["/tmp/a/notes.txt"], time));
        let waits = reading.line(&operation("enqueue", "/tmp/a/notes.txt review")).remove(0);
        let phone = ("review".to_owned(), vec!["/tmp/a/notes.txt".to_owned()]);
        assert_eq!(waits.phone, Some(phone));
        // What goes back to the box leaves the queue without a word of where it went.
        assert!(reading.line(&operation("popAll", "/tmp/a/notes.txt review")).is_empty());
        assert_eq!(std::mem::take(&mut reading.popped), [waits.id]);
        assert!(reading.waiting().is_empty());

        // Words that start like a tag are the person's, unless Claude Code writes them itself.
        assert_eq!(reading.line(&operation("enqueue", "<div> is broken")).len(), 1);
        assert!(reading.line(&operation("enqueue", "<task-notification>x")).is_empty());

        // A picture with no words is known too, and its row says that it carries one.
        let mut reading = Reading::default();
        reading.typed.push(typed(None, "", &["/tmp/a/red.png"], time));
        let waits = reading.line(&operation("enqueue", "[Image #1]")).remove(0);
        assert_eq!(waits.phone, Some((String::new(), vec!["/tmp/a/red.png".to_owned()])));
        assert_eq!(reading.waiting_rows().collect::<Vec<_>>(), [&waits.id]);
        assert!(reading.is_pictured(&waits.id));

        // What is taken from the queue is the oldest, never a later picture that had no words.
        let mut reading = Reading::default();
        for words in ["words first", "[Image #2]"] {
            reading.line(&operation("enqueue", words));
        }
        reading.line(r#"{"type":"queue-operation","operation":"dequeue"}"#);
        assert_eq!(reading.waiting(), [""]);

        // A command is the row of the message that it was, held or waiting.
        let command =
            "<command-message>hello</command-message>\n<command-name>/hello</command-name>";
        reading.typed.push(typed(Some("queued:command"), "/hello", &[], time));
        assert_eq!(reading.line(&user("run", command))[0].id, "queued:command");
        reading.line(&operation("enqueue", "/hello"));
        let taken = reading.line(&operation("dequeue", ""));
        assert_eq!(reading.line(&user("run2", command))[0].id, taken[0].id);

        // What waited for a Claude Code that is gone doesn't wait for the next one, also when the
        // transcript is read again.
        let mut reading = Reading::default();
        let old = reading.line(&operation("enqueue", "old")).remove(0);
        let forgotten = reading.forget_waiting(time + 1);
        assert_eq!(forgotten.iter().map(|(id, _)| id).collect::<Vec<_>>(), [&old.id]);
        assert!(reading.line(&operation("enqueue", "old")).is_empty());
        assert!(reading.waiting().is_empty());
    }
}

// SPDX-License-Identifier: Apache-2.0

//! The task that follows one Claude Code process for as long as it runs: its hooks and its
//! transcript, and from them the conversation and the state.

use crate::asking::{Asks, Open, Row};
use crate::catalog::{self, Catalog};
use crate::dialog::Dialog;
use crate::held::{self, By};
use crate::live::{self, Live};
use crate::moved::Moved;
use crate::say::{How, UNTAKEN};
use crate::shown::{Screen, Wished};
use crate::transcript::{Entry, FROM_AGENTS, QUEUED, Reading, Round, STOPPED, Typed};
use crate::{limit, past, say, screen, sessions, tools, whole};
use kr_plugin::api::reply::Reply;
use kr_plugin::api::talk::{Choice, FileRef, Said, SessionState, What, Why};
use kr_plugin::api::{Command, Did, Host, Made, Message, Process, Shown, Stands, Wish, Written};
use kr_plugin::fs::{self, Batch, Lines};
use kr_plugin::sync::{mpsc, oneshot};
use kr_plugin::task::JoinHandle;
use kr_plugin::text::{closing_line, millis};
use kr_plugin::time::{Duration, Instant, now, sleep, sleep_until, timeout};
use kr_plugin::{Cx, Event, Events, Hook, file_ref, no, path, select, spawn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::pin::pin;

/// The one of the two modes that asks more. An empty one is not known.
fn stricter<'a>(one: &'a str, other: &'a str) -> &'a str {
    let loose = |mode: &str| match mode {
        "bypassPermissions" => 3,
        "auto" => 2,
        "acceptEdits" => 1,
        _ => 0,
    };
    if one.is_empty() || loose(other) < loose(one) { other } else { one }
}

/// How often it looks for new lines in the transcript, and every how many of those looks at all the
/// rest.
const LOOK: Duration = Duration::from_millis(150);
const WATCH: u32 = 4;
/// How long Claude Code may take to write down a command that a button typed, in milliseconds. It
/// writes /compact only once it has summarised.
const WRITES: u64 = 600_000;
/// It looks that often for this long after anything came: another picture, a hook or a phone. Then it
/// rests, so that a laptop on battery doesn't notice a Claude Code that waits.
const BUSY: Duration = Duration::from_secs(3);
const REST: Duration = Duration::from_secs(30);
/// How long the buttons wait for the lists of models and commands. A phone leaves each one where it
/// is and puts what comes later behind them, so the model would stand last.
const LISTS: Duration = Duration::from_secs(4);
/// A Claude Code that has just started is timed: it may wait for a key, or never say anything.
const SETTLING: Duration = Duration::from_secs(20);
/// A mode that stayed this long was chosen. Shift+Tab goes through others on its way round.
const CHOSEN: Duration = Duration::from_secs(2);
/// How long the transcript may take to have a message that Claude Code has.
const SAID: Duration = Duration::from_secs(3);
/// Two Esc within this time at rest open a list or empty the prompt.
const AGAIN: Duration = Duration::from_secs(2);
/// How long after a Stop a report that had waited for the end of that turn may take to begin one of
/// its own.
const WAITED: Duration = Duration::from_secs(5);
/// How long the next rows wait for the cards of the turn before.
const CARDS: Duration = Duration::from_secs(1);
/// Some disks keep a file's time only to two seconds.
const COARSE: u64 = 2000;
/// A string in the transcript that is longer is a picture, and nothing here needs all of it.
const CUT: u32 = 512 * 1024;
/// How long after its end the last lines of a Claude Code can come.
const LAST: Duration = Duration::from_millis(300);
/// So many transcripts from before this one are remembered.
const EARLIER: usize = 20;
/// How much of the end of a long transcript is read when it is opened.
pub const TAIL: u64 = 4 * 1024 * 1024;
/// How far back a conversation that is opened anew is read, at most. While that goes on, this hears
/// nothing else, and Claude Code may ask something at once.
const FURTHEST: u64 = 4 * TAIL;
/// The same for what was written while no instance was there: only that says which messages Claude
/// Code has taken.
const AWAY: u64 = 16 * TAIL;
/// How many items of an earlier conversation are shown.
const HISTORY: usize = 1000;
/// So many lines have them, as a rule: a tool call has two lines, and some lines show nothing.
const LINES: u32 = 3 * HISTORY as u32;
/// As [`CUT`], for an earlier conversation. Its pictures aren't shown, and the whole output of a run
/// is read again from the file.
const CUT_EARLIER: u32 = 128 * 1024;
/// How long a message waits for Claude Code to connect before it fails.
const NOT_READY: Duration = Duration::from_secs(20);
/// How long nothing may be asked before what waited for an answer is typed: the next question often
/// follows at once.
const CALM: Duration = Duration::from_millis(600);
/// Milliseconds. What `kr` takes for a short turn, and for somebody at the desk (`LONG_TURN` and
/// `WATCHING` in its `push`). It looks at that for an end, and not for a notification.
const SHORT: u64 = 30_000;
const THERE: u64 = 120_000;
/// The rows of what waits for that begin like this. The rows of Claude Code's own queue don't.
const LATER: &str = "later-";

/// What a turn begins with that no person asked for: work in the background has ended, or another
/// agent says something.
const NEWS: [&str; 3] = ["<task-notification>", FROM_AGENTS[0], FROM_AGENTS[1]];

fn is_news(submitted: &Value) -> bool {
    let prompt = submitted["prompt"].as_str().unwrap_or_default();
    NEWS.iter().any(|news| prompt.starts_with(news))
}

/// What the tasks of the follower tell it.
pub enum Msg {
    /// A picker was used, and it worked.
    Changed(Changed),
    /// A question that the desk did not take, or whose dialog has been read by now.
    Ask(Box<Asks>),
    /// The question of this hook doesn't come any more, unless it is there.
    NotAsked(String),
    /// What a phone sends now, told before it is typed.
    Typing(Typed, oneshot::Sender<()>),
    /// Whether all words of what a phone sends are in the prompt and wait for Enter, told before that
    /// is pressed.
    Whole { serial: u64, whole: bool, heard: oneshot::Sender<()> },
    /// Claude Code didn't take it. A held message is held again, unless its words may still be in
    /// the box at the desk.
    Unsent {
        serial: u64,
        in_box: bool,
        /// Nothing of it was typed, because the next question came just before it. So it waits on.
        again: bool,
    },
    /// Whatever became of a message that waited for an answer, the next one may follow.
    LaterSent,
    /// What waits in Claude Code's queue, as far as the transcript says by now.
    Queue(oneshot::Sender<Waiting>),
    /// Claude Code took the held command that was sent. It writes some down under another name,
    /// such as /review as /code-review, so its row may hear nothing else.
    Sent { serial: u64, command: bool },
    /// Stop is under way from now on. `halts`: a person stopped work, so nothing begins by itself.
    Taking { halts: bool },
    /// Stop is done, with what became of the messages that waited. `rests`: nothing runs.
    Took { back: Back, rests: bool },
    /// The person's Stop of this number is over. If nothing rests, it has changed nothing.
    Stopped { number: u64, rests: bool },
    /// How things are, for whoever has the keyboard in hand and types next.
    Now(oneshot::Sender<Now>),
    /// The next instance has to know how things are now.
    Keep(oneshot::Sender<()>),
    /// An ask is over, with what it came to if that is known.
    /// `phone`: a phone answered it, and Claude Code has that.
    AskOver { ask: String, reply: Option<String>, phone: bool },
    /// What a yes was for reads differently now: `card` takes the place of `old`.
    AskAgain { old: String, asks: Box<Asks> },
    /// No hook came, and this is why.
    TooOld(String),
    /// The lists of models and commands. None: they can't be had, or not soon.
    Catalog(Option<Catalog>),
    /// The earlier conversations in the same folder.
    Past(Vec<Choice>),
}

pub enum Changed {
    /// A phone picked `to` while `from` was on.
    Mode {
        from: &'static str,
        to: String,
    },
    Model {
        full: String,
        name: String,
    },
    Effort(String),
    Ultracode(bool),
    /// A button's command is in: what the conversation says of it.
    Pressed(String),
    /// A button's command did not go in.
    NotTyped(String),
}

#[derive(Default)]
pub struct Waiting {
    /// The words of the messages in the queue, oldest first.
    pub queued: Vec<String>,
    /// A phone's message was typed just now and isn't written down yet.
    pub coming: bool,
    /// Every one of them can be held with all that it says and carries.
    pub keeps: bool,
    /// The words of the last message that left the queue since Stop, while nothing says that its
    /// turn is over. Claude Code has begun it, or put it back into the box.
    pub begun: Option<String>,
    /// How many have left the queue since Stop.
    pub left: usize,
    /// It is busy, maybe only with work in the background, and with words in its prompt it doesn't
    /// say there whether this turn goes on.
    pub unsure: bool,
    /// How many turns have begun that nobody asked for.
    pub unasked: usize,
    /// Claude Code works, as far as it writes that down.
    pub works: bool,
    /// Nothing at all says that it works. Neither is so while that isn't sure.
    pub rests: bool,
    /// A Stop has left it at rest just now.
    pub just: bool,
    /// The person stopped Claude Code and has said nothing since.
    pub halted: bool,
    /// It waits for the end of a limit, as far as it has said, and no turn runs.
    pub limited: bool,
}

/// What may have changed while a message waited for its turn at the keyboard.
pub struct Now {
    /// The conversation that Claude Code is in, if that is sure.
    pub conversation: Option<String>,
    /// Why what is typed wouldn't reach it.
    pub elsewhere: Option<&'static str>,
    /// Somebody typed at the desk since the last message.
    pub draft: bool,
    /// No turn runs.
    pub idle: bool,
    /// How often a person has stopped Claude Code.
    pub stops: u64,
}

/// What a stop did with the messages that waited.
#[derive(Clone, Copy)]
pub enum Back {
    /// They are out of Claude Code again, and kr has them.
    Held,
    /// They stand in the box at the desk.
    InBox,
    /// Claude Code began them before it was stopped.
    Begun,
}

/// What left Claude Code's queue while Stop is under way.
#[derive(Default)]
struct Taking {
    /// The items that went into the box by Up.
    popped: Vec<String>,
    /// The messages that Claude Code took, and whether their own record is there.
    begun: Vec<(Entry, bool)>,
    left: usize,
    halts: bool,
}

/// Since when a message waits, by the id of its row.
fn waits_since(id: &str) -> Option<u64> {
    match id.strip_prefix(LATER) {
        Some(rest) => rest.split('-').next()?.parse().ok(),
        None => millis(id.strip_prefix(QUEUED)?),
    }
}

/// A message that waited comes again where it was taken, behind what was written meanwhile: it
/// stands there alone, and `kr` moves its row.
fn taken_after_waiting(before: &Entry, now: &Entry) -> bool {
    before.waits && !now.waits && matches!(now.what, What::Said(_))
}

/// What works in the background.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    id: String,
    /// A subagent, and not a command.
    pub agent: bool,
    /// What it is for. An update from before this was kept has none.
    #[serde(default)]
    task: String,
}

/// What the end of a turn leaves at work.
fn in_background(event: &Value) -> Vec<Task> {
    let tasks = event["background_tasks"].as_array().into_iter().flatten();
    let runs = tasks.filter(|task| task["status"] == "running").filter_map(|task| {
        let agent = match task["type"].as_str()? {
            "subagent" | "teammate" | "workflow" => true,
            "shell" | "monitor" => false,
            _ => return None,
        };
        let text = |name: &str| task[name].as_str().map(str::to_owned);
        Some(Task { id: text("id")?, agent, task: text("description").unwrap_or_default() })
    });
    runs.collect()
}

/// What a phone reads while only subagents work. A command in the background doesn't count: it may be
/// a server that runs all day.
fn at_work(background: &[Task]) -> String {
    let agents: Vec<&Task> = background.iter().filter(|task| task.agent).collect();
    match agents[..] {
        [] => String::new(),
        [one] if one.task.is_empty() => "One agent still works".to_owned(),
        [one] => format!("An agent still works: {}", one.task),
        _ => format!("{} agents still work", agents.len()),
    }
}

/// The number of [`Kept`]'s shape.
pub const KEPT: u32 = 1;
/// The shape from before this was a plugin, which has the same fields and two more. Remove it once no
/// version up to 0.1.1923 is updated any more.
pub const KEPT_BEFORE: u32 = 0;

/// What the next instance for the same process needs.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    transcript: Option<String>,
    earlier: Vec<String>,
    /// Everything in the transcript before this has its items.
    read: u64,
    folder: Option<String>,
    /// When a message was last submitted.
    submitted: u64,
    owner: Option<u32>,
    /// With `config`, what tells a conversation that moved into the background.
    viewer: Option<u32>,
    config: String,
    model: String,
    effort: String,
    mode: String,
    bypass: bool,
    vim: bool,
    /// Since when a turn runs: it may be over by the time that the next instance looks.
    working: Option<u64>,
    /// Messages that were shown while they were written and aren't in the transcript yet.
    unwritten: Vec<live::Message>,
    /// Those that the transcript had before they were shown.
    told: Vec<live::Told>,
    /// When this Claude Code started, for what the transcript says waited before.
    began: u64,
    /// The messages that were typed and aren't written down, and the rows of held ones that were
    /// sent: without these a message would wait for ever beside its own record.
    typed: Vec<Typed>,
    rows: BTreeMap<String, String>,
    /// Of those that wait, the ones that phones sent: their rows keep their files.
    ours: BTreeSet<String>,
    halted: bool,
    /// The card of a plan says what follows it, so it has to read the same after a restart.
    before_plan: String,
    /// What waits for an answer without a hook: under the same id after a restart, so that no
    /// phone rings twice for it.
    yes_no: Option<(String, String)>,
    /// The same for what to do at a limit, by its title.
    limit: Option<(String, String)>,
    limit_desk: Option<u64>,
    limited_at: Option<u64>,
    /// A turn had ended at a limit, and its menu may still come.
    limit_due: Option<u64>,
    /// The menu while a key of ours in it doesn't show.
    lost: Option<limit::Menu>,
    /// The calls of the questions that are open, by the hooks that ask them.
    asked: BTreeMap<String, String>,
    asked_rows: Vec<Row>,
    /// Its Stop hooks were running.
    stopping: bool,
    background: Vec<Task>,
    helped: Option<u64>,
    /// None in what a version kept that waited only for subagents.
    had_agents: Option<bool>,
    owes: bool,
    /// It ran in a terminal of its own, see `behind.rs`.
    behind: Option<String>,
    /// The messages that wait behind a question. A version from before plugins knows only by these
    /// that it is to type them, and we know them by their rows. Remove it with `KEPT_BEFORE`.
    later: Vec<Typed>,
}

impl Kept {
    /// Versions from before plugins wrote `null` where they knew nothing yet.
    fn read(blob: &[u8]) -> serde_json::Result<Kept> {
        let mut fields = serde_json::from_slice::<serde_json::Map<String, Value>>(blob)?;
        fields.retain(|_, field| !field.is_null());
        serde_json::from_value(fields.into())
    }
}

/// The reply to a message that the transcript doesn't have yet: it waits, so that it stands below.
struct Early {
    since: Instant,
    /// How many the transcript had.
    said: usize,
    pieces: Vec<(String, What)>,
}

/// A message that waits until Claude Code can take it.
struct Pending {
    wish: Wished,
    text: String,
    files: Vec<String>,
    now: bool,
    since: Instant,
}

pub struct Follow {
    pub cx: Cx,
    pub me: mpsc::WeakUnboundedSender<Msg>,
    pub screen: Screen,
    /// The process that this follows.
    pub process: Process,
    /// The person's own folder.
    pub home: String,
    /// Where files from phones land.
    uploads: String,
    /// What was kept last.
    kept: Vec<u8>,
    pub born: Instant,
    /// Since when no screen that we know has waited for an answer.
    pub quiet_since: Instant,
    /// Set while Claude Code waits for a sign-in code, to the address of its page or to nothing.
    pub sign_in: Option<String>,
    /// The process whose hooks count. A Claude Code that runs below this one is another matter.
    pub owner: Option<u32>,
    pub moved: Moved,
    /// What Claude Code writes down about the process whose hooks count, as it was read last.
    pub about: Option<sessions::Process>,
    pub path: Option<String>,
    /// The transcript as it grows.
    pub lines: Option<Lines>,
    /// Where it was started, which is where it finds the conversation again.
    folder: Option<String>,
    pub read: u64,
    /// When this transcript was opened. An older record that is written later is a copy.
    opened: u64,
    pub reading: Reading,
    /// The transcripts of this session before this one, whose rows are still there.
    earlier: Vec<String>,
    /// Tool calls of hooks, for the ones that aren't in this transcript: subagent, name, input, id.
    pub calls: Vec<(Option<String>, String, Value, String)>,
    /// The calls that were allowed or are over, the newest last. No question about them is open.
    pub decided: VecDeque<String>,
    live: Live,
    early: Option<Early>,
    pub asks: BTreeMap<String, Open>,
    /// The calls of hooks whose question isn't on the phones yet: a new one, or one that the main
    /// process before this one had asked and that asks again.
    pub asking: BTreeMap<String, String>,
    /// The rows of the questions that the last instance asked and nobody has asked again.
    pub rows: Vec<Row>,
    /// Says to an open question with a yes and a no that it was answered at the terminal.
    pub yes_no: Option<(&'static screen::YesNo, oneshot::Sender<()>)>,
    /// Its yes and its id, also after a restart, until it is answered.
    pub yes_no_id: Option<(String, String)>,
    /// The menu at a limit, while a phone has it.
    pub limit: Option<limit::Open>,
    /// Its title and its id.
    pub limit_id: Option<(String, String)>,
    /// How often somebody had typed at the desk before that menu came up.
    pub limit_desk: Option<u64>,
    /// The same as of the last look that saw the prompt.
    pub prompt_desk: Option<u64>,
    /// When the turn ended at that limit, until the menu has closed and no wait goes on.
    pub limited_at: Option<u64>,
    /// When a turn ended at a limit, and until when its menu may still come.
    pub limit_due: Option<(u64, Instant)>,
    /// What Claude Code says while it waits to go on by itself.
    pub goes_on: Option<String>,
    /// Since when it hasn't said that any more.
    pub wait_gone: Option<Instant>,
    /// Whatever else waits for a key and that nothing tells.
    pub card: Dialog,
    /// Since when a dialog of a subagent's stands at the desk.
    pub helper_asks: Option<Instant>,
    /// Conversation has said that no hook came.
    pub silent: bool,
    /// Which version it is was asked for, because no hook came.
    pub version_asked: bool,
    /// At the last look it asked something that comes before the first hook.
    pub asks_first: bool,
    /// Since when a hook has arrived, so that this Claude Code is connected.
    pub connected: Option<Instant>,
    waiting: Vec<Pending>,
    /// Since when nothing has been asked, while messages wait for that.
    calm: Option<Instant>,
    /// One of those is on its way.
    pub sending_later: bool,
    /// The numbers of what the last instance typed and what nobody has written down.
    pub left: Vec<u64>,
    pub working: Option<u64>,
    /// The instance before this one knew of a turn that ran, and nobody has said yet that it is
    /// over.
    pub left_working: bool,
    /// The person stopped this turn. A Claude Code from before the `Interrupt` hook says so only
    /// in its transcript.
    pub stopped: bool,
    /// Claude has stopped and its Stop hooks run. One of the person's own may send it on.
    stopping: bool,
    /// What the last turn left at work in the background.
    pub background: Vec<Task>,
    /// The person has said nothing in this conversation yet, so nothing is lost with it.
    pub empty: bool,
    /// Since when it works, once a turn has ended and left subagents at work, or something in Claude
    /// Code's queue. It begins another turn for each, and only the last of those is the end for a
    /// person.
    pub helped: Option<u64>,
    /// Such a turn has left subagents at work, or was worth a ring itself.
    had_agents: bool,
    /// The person has said something, and no phone has heard of its end yet.
    owes: bool,
    /// The last turn has ended silently only because another one was to follow.
    follows: bool,
    /// Phones have heard of its reply already, and Claude has begun nothing since.
    heard: bool,
    /// The last turn has ended while no instance was there, and nobody has said so yet.
    pub missed: bool,
    /// `kr` has heard from this instance that Claude Code works.
    said_it_works: bool,
    /// What the turn had read whose end phones have heard of last.
    pub rang: Option<(usize, usize)>,
    /// What the turn has written and run so far, for the files that it made.
    made: Option<Made>,
    /// Done when the cards for the files of the last turn are there. What comes after that turn in the
    /// transcript, such as a message that waited, stands below them.
    cards: Option<JoinHandle<()>>,
    /// While a hook that ends the turn is looked at: when it began to run.
    ends: Option<u64>,
    /// When each tool call of the turn began, by its id.
    began: HashMap<String, u64>,
    /// Whether a turn was seen to begin, or taken up. Until then what comes in may belong to one
    /// that began before this instance did.
    turned: bool,
    /// When the turn before was over: what was written by then is not this turn's.
    over: u64,
    /// The last thing that Claude Code wrote in this turn.
    pub said: String,
    /// The commands that buttons typed of late, and when.
    pressed: Vec<(String, u64)>,
    pub submitted: u64,
    /// Since when what Claude Code writes about itself, that it works or doesn't, isn't what we
    /// take it for.
    pub differs_since: Option<Instant>,
    pub model: String,
    /// The models before each change, until the next turn begins.
    models_before: Vec<String>,
    pub effort: String,
    /// Whether Ultracode is on, once that is known, and when it last changed.
    pub ultracode: Option<bool>,
    pub ultracode_changed: Option<Instant>,
    pub mode: String,
    /// The mode that the last plan was made from, which a plain yes to it goes back to.
    pub before_plan: String,
    /// The last mode other than plan that was chosen, and since when `mode` is on.
    chosen_mode: String,
    mode_since: Instant,
    /// The screen alone says that Claude Code works: it summarises the conversation at rest.
    pub summarising: bool,
    /// What keeps Claude Code from its server just now.
    pub trouble: Option<String>,
    /// While Stop is under way.
    taking: Option<Taking>,
    /// When the last Stop left Claude Code at rest.
    rested: Option<Instant>,
    /// The person stopped Claude Code and has said nothing since. See [`Follow::holds_news`].
    halted: bool,
    /// So long. None: that Stop isn't over yet.
    halted_until: Option<Instant>,
    /// Reports waited in Claude Code's queue when that Stop came.
    halted_news: bool,
    /// The count of [`Reading::waited`] when that Stop came.
    halted_at: u64,
    /// What the next instance would know of it now.
    halted_kept: bool,
    /// The same of its Vim keys.
    vim_kept: bool,
    /// The same as it was before a Stop that isn't over yet.
    halted_before: Option<bool>,
    pub stops: u64,
    pub bypass: bool,
    pub catalog: Catalog,
    asked_catalog: bool,
    /// The lists have come, or take too long for the buttons to wait for them.
    pub listed: bool,
    /// The last picture of the screen that it was told of.
    pictured: u64,
    pub past: Vec<Choice>,
    /// The name of its folder, if it has a terminal of its own: see [`super::behind`].
    pub behind: Option<String>,
}

/// The person said something. A conversation that `/clear` began has only that at first.
fn is_message(entry: &Entry) -> bool {
    !entry.waits && matches!(&entry.what, What::Said(said) if said.text != "/clear")
}

/// Stands where rows are missing that the terminal still has.
fn older_elsewhere() -> What {
    What::Note { text: "Older messages are only in Terminal.".to_owned(), bad: false }
}

impl Follow {
    pub fn new(cx: Cx, me: mpsc::WeakUnboundedSender<Msg>, host: &Host) -> Follow {
        Follow {
            screen: Screen::new(cx.clone()),
            process: cx.process(),
            cx,
            me,
            home: host.home.clone(),
            uploads: host.uploads.clone(),
            kept: Vec::new(),
            born: Instant::now(),
            quiet_since: Instant::now(),
            sign_in: None,
            owner: None,
            moved: Moved::default(),
            about: None,
            path: None,
            lines: None,
            folder: None,
            read: 0,
            opened: 0,
            reading: Reading::default(),
            earlier: Vec::new(),
            calls: Vec::new(),
            decided: VecDeque::new(),
            live: Live::default(),
            early: None,
            asks: BTreeMap::new(),
            asking: BTreeMap::new(),
            rows: Vec::new(),
            yes_no: None,
            yes_no_id: None,
            limit: None,
            limit_id: None,
            limit_desk: None,
            prompt_desk: None,
            limited_at: None,
            limit_due: None,
            goes_on: None,
            wait_gone: None,
            card: Dialog::default(),
            helper_asks: None,
            silent: false,
            version_asked: false,
            asks_first: false,
            connected: None,
            waiting: Vec::new(),
            calm: None,
            sending_later: false,
            left: Vec::new(),
            working: None,
            left_working: false,
            stopped: false,
            stopping: false,
            background: Vec::new(),
            empty: false,
            helped: None,
            had_agents: false,
            owes: false,
            follows: false,
            heard: false,
            missed: false,
            said_it_works: false,
            rang: None,
            made: None,
            cards: None,
            ends: None,
            began: HashMap::new(),
            turned: false,
            over: 0,
            said: String::new(),
            pressed: Vec::new(),
            submitted: 0,
            differs_since: None,
            model: String::new(),
            models_before: Vec::new(),
            effort: String::new(),
            ultracode: None,
            ultracode_changed: None,
            mode: String::new(),
            before_plan: String::new(),
            chosen_mode: String::new(),
            mode_since: Instant::now(),
            summarising: false,
            trouble: None,
            taking: None,
            rested: None,
            halted: false,
            halted_until: None,
            halted_news: false,
            halted_at: 0,
            halted_kept: false,
            vim_kept: false,
            halted_before: None,
            stops: 0,
            bypass: false,
            catalog: Catalog::default(),
            asked_catalog: false,
            listed: false,
            pictured: 0,
            past: Vec::new(),
            behind: None,
        }
    }

    /// Claude Code's own folder, for the one that this hook came from.
    pub fn config_of(&self, hook: &Hook) -> String {
        let named = hook.about.env.get("CLAUDE_CONFIG_DIR").cloned();
        named.unwrap_or_else(|| path::here().join(&self.home, ".claude"))
    }

    /// Nothing that it times is under way.
    fn can_rest(&self) -> bool {
        self.waiting.is_empty()
            // Nothing is typed while something else is in front, and that this changes is an event.
            && (self.left.is_empty() || self.cx.front().is_none())
            && self.calm.is_none()
            && self.born.elapsed() > SETTLING
            // Until it has connected, or it was said that it won't.
            && (self.connected.is_some() || self.silent || self.asks_first)
            && self.differs_since.is_none()
            // The end of its hooks is in the transcript, which nothing need stir for.
            && !self.stopping
            && !self.card.coming()
    }

    /// Goes on until Claude Code has ended.
    pub async fn run(
        mut self,
        first: Option<Hook>,
        mut mail: mpsc::UnboundedReceiver<Msg>,
        mut events: Events,
    ) {
        self.cx.takes_files(true);
        if self.cx.front().is_some() {
            self.happened(Event::Front).await;
        }
        if let Some(first) = first {
            self.hook(first).await;
        }
        let mut busy_until = Instant::now() + BUSY;
        let mut next = Instant::now();
        let mut looks = 0_u32;
        loop {
            let busy = Instant::now() < busy_until;
            let rests = !busy && self.can_rest();
            let stirred = select! {
                // What a hook told comes before the lines that were written after it.
                biased;
                event = events.next() => match event {
                    Some(Event::Ended) | None => break,
                    Some(event) => self.happened(event).await,
                },
                message = mail.recv() => match message {
                    Some(message) => {
                        // What it sends itself is no reason to look often.
                        let own = matches!(message, Msg::Catalog(_) | Msg::Past(_));
                        self.message(message).await;
                        !own
                    }
                    None => break,
                },
                () = sleep_until(next) => {
                    self.look(busy, looks.wrapping_add(1).is_multiple_of(WATCH)).await;
                    looks = looks.wrapping_add(1);
                    next = Instant::now() + if !busy && self.can_rest() { REST } else { LOOK };
                    false
                }
                // While this waits, `kr` looks at the file again and again. At rest a hook or a
                // picture comes with whatever is written.
                written = written(&mut self.lines), if !rests => {
                    if let Some(batch) = written {
                        self.take(&batch).await;
                    } else {
                        self.lines = None;
                    }
                    true
                }
            };
            if stirred {
                busy_until = Instant::now() + BUSY;
                next = next.min(Instant::now() + LOOK);
            }
        }
        self.screen.ended.set(true);
        self.follow().await;
        // Its last lines can come a moment after it.
        sleep(LAST).await;
        self.follow().await;
        self.is_over().await;
    }

    /// One look at everything that nothing tells of. `watches`: also at what changes slowly.
    async fn look(&mut self, busy: bool, watches: bool) {
        let before = self.untold();
        self.follow().await;
        if self.limit_due.is_some() {
            self.watch_end(&self.screen.rows());
        }
        self.look_for_said();
        self.look_for_rows();
        self.look_for_dialog();
        self.finish_left();
        self.deliver().await;
        // At rest every look counts.
        if watches || !busy && self.can_rest() {
            self.watch().await;
        }
        // No hook says so: this has to be kept when it changes.
        let kept = (self.halted_kept, self.vim_kept);
        if self.untold() != before || (self.is_halted(), self.screen.has_vim.get()) != kept {
            self.keep();
        }
    }

    /// What is kept and what no hook tells of.
    fn untold(&self) -> impl PartialEq + use<> {
        let asked = (self.yes_no_id.clone(), self.limit_id.clone());
        let limit = (self.limited_at, self.limit_desk);
        let turn = (self.working, self.helped, self.stopping, self.halted, self.owes);
        (asked, limit, turn, self.screen.lost.borrow().clone())
    }

    /// True for what is a reason to look often for a while.
    async fn happened(&mut self, event: Event) -> bool {
        match event {
            Event::Front => {
                self.cx.shows(Shown::Messages);
                self.palette();
            }
            // What waits for a key there is another program's.
            Event::Behind => self.card.close(&self.cx),
            Event::Person { id, by, wish, done } => {
                self.wished(wish, Wished::new(id, by, done)).await;
            }
            Event::Hook(hook) => self.hook(hook).await,
            // A program may draw the very same again and again.
            Event::Screen => {
                let picture = self.screen.picture();
                return std::mem::replace(&mut self.pictured, picture) != picture;
            }
            Event::Desk => {
                self.screen.is_still();
                return false;
            }
            Event::Phones | Event::Waits => return false,
            Event::Ended | Event::StandIn(..) => {}
        }
        true
    }

    async fn wished(&mut self, what: Wish, wish: Wished) {
        match what {
            Wish::Say { text, files, now } => {
                let files: Vec<String> = files.into_iter().map(|file| file.path).collect();
                if screen::asks_code(&self.screen.rows()) {
                    return self.send_code(&text, &files, wish);
                }
                let since = Instant::now();
                self.waiting.push(Pending { wish, text, files, now, since });
                self.deliver().await;
            }
            Wish::Run { button, value } => {
                self.command(&button, value.as_deref(), wish).await;
            }
            Wish::Stop => {
                if self.cx.on_it(wish.person).await {
                    self.command("stop", None, wish).await;
                } else {
                    self.stop(By::Host, Some(wish)).await;
                }
            }
            // It is also a key, such as the one that leaves a list.
            Wish::Keys { keys } if keys == ["esc"] => {
                self.stop(By::Key, Some(wish)).await;
            }
            Wish::Output { item } => {
                // It can be far up in a long file, and nothing else waits for that.
                let transcripts = self.earlier.iter().chain(&self.path).cloned().collect();
                spawn(async move { wish.say(whole::output(transcripts, item).await) });
            }
            Wish::SendHeld { item, .. } => self.send_held(item, wish).await,
            _ => wish.say(Did::Plain),
        }
    }

    pub async fn message(&mut self, message: Msg) {
        match message {
            Msg::Changed(changed) => self.changed(changed),
            Msg::Ask(asks) => self.ask_phones(*asks),
            Msg::NotAsked(from) => {
                self.asking.remove(&from);
                self.keep();
            }
            Msg::AskOver { ask, reply, phone } => self.ask_over(ask, reply, phone),
            Msg::AskAgain { old, asks } => self.ask_again(&old, *asks),
            Msg::Typing(typed, heard) => {
                let (conversation, desk) = (self.conversation_now(), self.cx.desk().keys);
                let typed = Typed { conversation, desk, ..typed };
                // A message that was never written down is forgotten in time.
                let old = now().saturating_sub(WRITES);
                let waits = |typed: &Typed| typed.id.is_some() && !typed.taken;
                self.reading.typed.retain(|typed| waits(typed) || typed.at > old);
                self.reading.typed.push(typed);
                self.submitted = now();
                self.keep();
                let _ = heard.send(());
            }
            Msg::Whole { serial, whole, heard } => {
                let mut typed = self.reading.typed.iter_mut();
                if let Some(typed) = typed.find(|typed| typed.serial == serial) {
                    typed.whole = whole;
                }
                self.keep();
                let _ = heard.send(());
            }
            Msg::Unsent { serial, in_box, again } => self.unsent(serial, in_box, again).await,
            Msg::LaterSent => (self.sending_later, self.calm) = (false, None),
            Msg::Queue(reply) => {
                self.follow().await;
                self.read_about().await;
                let _ = reply.send(self.what_waits());
            }
            Msg::Keep(kept) => {
                self.keep();
                let _ = kept.send(());
            }
            Msg::Now(reply) => {
                self.read_about().await;
                let now = Now {
                    conversation: self.conversation_now(),
                    elsewhere: self.elsewhere().await,
                    draft: self.draft(),
                    idle: self.working.is_none(),
                    stops: self.stops,
                };
                let _ = reply.send(now);
            }
            Msg::Sent { serial, command } => {
                self.goes_on_alone();
                self.follow().await;
                let typed = self.reading.typed.iter_mut().find(|typed| typed.serial == serial);
                if command
                    && let Some(typed) = typed
                    && let Some(id) = &typed.id
                {
                    typed.taken = true;
                    self.cx.took(id);
                }
                self.keep();
            }
            Msg::Taking { halts } => {
                // A message that was being typed when Stop came has ended that.
                if halts {
                    self.halts();
                }
                self.taking = Some(Taking { halts, ..Taking::default() });
            }
            Msg::Took { back, rests } => {
                self.follow().await;
                self.took(back, rests);
                self.keep();
            }
            Msg::Stopped { number, rests } => {
                self.follow().await;
                if rests {
                    self.halted_before = None;
                } else if number == self.stops
                    && let Some(before) = self.halted_before.take()
                {
                    self.halted = before;
                }
                // One at rest had nothing to hold back.
                if number == self.stops && self.halted_until.is_none() {
                    // What came to wait before its Esc went in counts too.
                    self.halts_until(self.halted_news || self.reading.waited > self.halted_at);
                }
                self.keep();
            }
            Msg::TooOld(why) => self.is_silent(&why),
            Msg::Catalog(catalog) => {
                if let Some(catalog) = catalog {
                    self.catalog = catalog;
                }
                self.listed = true;
                self.palette();
            }
            Msg::Past(past) => {
                if past != self.past {
                    self.past = past;
                    self.palette();
                }
            }
        }
    }

    async fn hook(&mut self, hook: Hook) {
        let event = hook.json();
        let name = hook.about.name.clone();
        let tool = event["tool_name"].as_str().unwrap_or_default().to_owned();
        // `kr hook` has refused that call already.
        if name == "PreToolUse" && refused(&tool) {
            return;
        }
        let config = self.config_of(&hook);
        // Before ours has said anything, one in a pane would be taken for it.
        let pid = hook.about.pid;
        if self.in_a_pane(pid, &config).await || !self.takes(pid, config).await {
            return hook.pass_on();
        }
        let agent = event["agent_id"].as_str().map(str::to_owned);
        if self.connected.is_none() {
            self.connected = Some(Instant::now());
            if self.silent {
                let text = "Claude Code is connected.".to_owned();
                self.cx.put("claude:connected", What::Note { text, bad: false });
            }
            self.palette();
        }
        if name == "SessionStart"
            && agent.is_none()
            && matches!(event["source"].as_str(), Some("startup" | "resume"))
        {
            self.folder = event["cwd"].as_str().map(str::to_owned);
        }
        if !self.asked_catalog {
            self.asked_catalog = true;
            self.ask_catalog();
        }
        if agent.is_none() {
            if let Some(path) = event["transcript_path"].as_str() {
                self.open_transcript(path, event["source"].as_str()).await;
            }
            self.settings(&event);
        }
        // What the transcript says up to now comes before what this hook says, but for a message that
        // waited: it goes in right after the hook.
        self.ends = matches!(name.as_str(), "Stop" | "StopFailure").then_some(hook.about.since);
        self.follow().await;
        self.ends = None;
        let inside =
            matches!(name.as_str(), "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "Stop");
        if !self.turned && agent.is_none() && inside && self.reading.asked_at > 0 {
            // The turn began with the person's last message, before this instance did.
            self.turned = true;
            self.made = Some(files_of_turn(&event, self.reading.asked_at));
        }
        match name.as_str() {
            "SessionStart" => {
                // A Claude Code that starts, also on an old conversation, has nothing waiting.
                // What the one before it didn't take is held, so that the person can send it.
                if matches!(event["source"].as_str(), Some("startup" | "resume")) {
                    self.hold_waiting(hook.about.since);
                    self.keep();
                }
                if event["source"] != "compact" {
                    self.goes_on_alone();
                    self.forget_limit();
                    self.rests(SessionState::Idle);
                }
            }
            // A command or a subagent in the background had ended when Stop came, and Claude Code
            // begins a turn for that. Claude reads of it with the next message.
            "UserPromptSubmit" if self.holds_news() && is_news(&event) => {
                self.stop(By::Itself, None).await;
            }
            // Also for a message that waits its turn, so an open ask stays.
            "UserPromptSubmit" => {
                self.ends_without_menu();
                self.turned = true;
                self.goes_on_alone();
                // A turn of its own, which its end ends.
                self.summarising = false;
                // However soon this turn began after that one.
                let since = now().max(self.over + COARSE);
                self.made.get_or_insert_with(|| files_of_turn(&event, since));
                // What somebody has half typed at the desk stays there meanwhile.
                if !is_news(&event) {
                    self.submitted = now();
                    self.owes = true;
                    self.counts_from_here();
                }
                self.screen.submits(event["prompt"].as_str().unwrap_or_default());
                self.said.clear();
                self.live.new_turn(hook.about.since);
                let (since, said) = (Instant::now(), self.reading.said);
                self.early = Some(Early { since, said, pieces: Vec::new() });
                self.work();
            }
            "MessageDisplay" if agent.is_none() => {
                if let Some(piece) = self.live.piece(&event, hook.about.since) {
                    self.writes(piece);
                }
            }
            "PreToolUse" => {
                // A subagent may go on in the background after Claude Code has finished.
                if agent.is_some() && tool == tools::NOTIFIES {
                    // What a subagent does isn't in the transcript that we read.
                    let call = event["tool_use_id"].as_str().unwrap_or_default();
                    self.cx.notify(call, tools::notifies(&event["tool_input"]), Some(now()));
                }
                if agent.is_none() {
                    self.work();
                    if !tools::hidden(&tool) {
                        self.cx.line(self.reading.title(&tool, &event["tool_input"]).0);
                    }
                }
                self.called(agent, &tool, &event);
                if let Some(call) = event["tool_use_id"].as_str() {
                    // Not now: on a busy computer the call may have run by the time that this comes.
                    self.began.insert(call.to_owned(), hook.about.since);
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                self.note_for_files(&tool, &event, name == "PostToolUse");
                let how = how_it_ended(&tool, &event);
                let call = event["tool_use_id"].as_str().unwrap_or_default();
                self.settle_call(call, &agent, &tool, &event["tool_input"], &how);
            }
            "PermissionRequest" => self.ask(Asks::new(hook, event)),
            "Stop" => {
                // The transcript may not have it yet.
                self.wrote(event["last_assistant_message"].as_str().unwrap_or_default());
                // A Stop hook of the person's own may send Claude on, round after round, and each
                // "finished" rings the phones. So it has finished only once Claude Code writes down
                // that the turn ended. Where it says nothing about itself, nothing else would tell
                // if that line stayed away.
                // What this round asked about and what it was writing is over either way.
                self.settle_of(&None);
                for piece in self.live.stop() {
                    self.writes(piece);
                }
                self.read_about().await;
                self.background = in_background(&event);
                self.stopping = self.reading.turn && (self.status().is_some() || self.runs());
                if !self.stopping {
                    self.finished();
                }
            }
            "StopFailure" => {
                let message = event["last_assistant_message"].as_str().unwrap_or_default();
                message.clone_into(&mut self.said);
                let at = now();
                if event["error"] == "rate_limit" {
                    self.ends_at_limit(at);
                } else {
                    self.turn_over(SessionState::Finished { at, failed: true });
                }
            }
            "Interrupt" => {
                // A no at the desk. It can be here some milliseconds before the hook that asked ends.
                if event["source"] == "user" && event["reason"] == "permission_denied" {
                    self.denied_here();
                }
                // Where Claude hasn't answered yet, the transcript says nothing of it. A message that
                // waited can have begun the next turn by now.
                let ended = event["prompt_id"].as_str();
                let next = self.reading.prompt.as_deref().filter(|_| ended.is_some());
                if next.is_none() || next == ended {
                    self.reading.turn = false;
                }
                self.turn_over(SessionState::Idle);
            }
            "SubagentStop" => {
                self.background.retain(|task| Some(&task.id) != agent.as_ref());
                if self.helped.is_some() && self.working.is_none() {
                    self.cx.line(at_work(&self.background));
                }
                self.settle_of(&agent);
            }
            "SessionEnd" => {
                self.settle_all();
                self.turn_over(SessionState::Idle);
                // Left by the person, and not ended by a computer that goes down.
                if event["reason"] == "prompt_input_exit" {
                    self.cx.nothing_to_open();
                }
            }
            _ => {}
        }
        self.keep();
    }

    /// Notes a tool call, which a question may be about.
    pub fn called(&mut self, agent: Option<String>, tool: &str, event: &Value) {
        let call = event["tool_use_id"].as_str().unwrap_or_default().to_owned();
        self.calls.push((agent, tool.to_owned(), event["tool_input"].clone(), call));
        if self.calls.len() > 64 {
            self.calls.remove(0);
        }
    }

    /// The model, effort and permission mode, which hooks carry.
    pub fn settings(&mut self, event: &Value) {
        let mut changed = false;
        // `PostModelSwitch` names two of them, also when somebody changes it at the desk. What a
        // turn that runs then tells still has one from before.
        if event["to_model"].is_string() {
            self.models_before.extend(event["from_model"].as_str().map(str::to_owned));
        } else if matches!(
            event["hook_event_name"].as_str(),
            Some("UserPromptSubmit" | "SessionStart")
        ) {
            self.models_before.clear();
        }
        let before = |model: &&str| self.models_before.iter().any(|before| before == model);
        let still = event["model"].as_str().filter(|model| !before(model));
        let model = event["to_model"].as_str().or(still);
        let news =
            [(model, &mut self.model), (event["effort"]["level"].as_str(), &mut self.effort)];
        for (new, old) in news {
            if let Some(new) = new.filter(|new| !new.is_empty() && new != old) {
                new.clone_into(old);
                changed = true;
            }
        }
        if let Some(mode) = event["permission_mode"].as_str().filter(|mode| !mode.is_empty()) {
            changed |= self.set_mode(mode);
        }
        if changed {
            self.palette();
        }
    }

    /// Notes the permission mode. True if it is another one now.
    pub fn set_mode(&mut self, mode: &str) -> bool {
        if mode == self.mode {
            return false;
        }
        if self.mode != "plan" && self.mode_since.elapsed() >= CHOSEN {
            self.chosen_mode.clone_from(&self.mode);
        }
        // Where two could be the mode that was on, a plan goes back to the one that asks more.
        if mode == "plan" {
            self.before_plan = stricter(&self.chosen_mode, &self.mode).to_owned();
        }
        mode.clone_into(&mut self.mode);
        self.mode_since = Instant::now();
        self.bypass |= mode == "bypassPermissions";
        true
    }

    /// A picker of the phone left `from` for `to`. What the footer showed on the way counts for
    /// nothing, and nor does what the hooks and the screen said of `to` before this.
    pub fn picked_mode(&mut self, from: &str, to: String) {
        if from != "plan" {
            let chosen = if to == "plan" { from } else { &to };
            chosen.clone_into(&mut self.chosen_mode);
            if to == "plan" {
                from.clone_into(&mut self.before_plan);
            }
        }
        self.bypass |= to == "bypassPermissions";
        self.mode = to;
        self.mode_since = Instant::now();
    }

    /// The folder that Claude Code was started in. The person has trusted that one. Where it works
    /// just now, which every hook says, can be one that it has fetched itself.
    pub fn started_in(&self) -> String {
        self.folder.clone().unwrap_or_else(|| self.cx.folder())
    }

    /// Only for the folder that it was started in: a program that the settings of a project name,
    /// its `apiKeyHelper`, runs for these lists too.
    fn ask_catalog(&self) {
        let (me, home, folder) = (self.me.clone(), self.home.clone(), self.started_in());
        let mut config = self.moved.config.clone();
        if config.is_empty() {
            config = path::here().join(&home, ".claude");
        }
        spawn(async move {
            let tell = |catalog| {
                if let Some(me) = me.upgrade() {
                    let _ = me.send(Msg::Catalog(catalog));
                }
            };
            let mut fetched = pin!(catalog::fetch(&folder, &config));
            let soon = timeout(LISTS, fetched.as_mut()).await;
            let late = soon.is_err();
            tell(soon.unwrap_or_default());
            if late && let Some(catalog) = fetched.await {
                tell(Some(catalog));
            }
        });
    }

    /// The earlier conversations in the same folder, for the next time that nothing runs.
    fn look_for_past(&self) {
        let (Some(path), me) = (self.path.clone(), self.me.clone()) else { return };
        spawn(async move {
            let past = past::conversations(&path).await;
            if let Some(me) = me.upgrade() {
                let _ = me.send(Msg::Past(past));
            }
        });
    }

    pub fn work(&mut self) {
        self.stopped = false;
        (self.left_working, self.missed) = (false, false);
        (self.limit_due, self.limited_at) = (None, None);
        if self.working.is_none() {
            let since = now();
            self.working = Some(since);
            self.cx.state(SessionState::Working { since: self.helped.unwrap_or(since) });
            self.said_it_works = true;
            self.cx.line("");
            self.cx.can_queue(true);
            self.palette();
        }
    }

    /// Phones don't ring for a short turn of somebody who sits at the desk. So the time that only
    /// subagents have worked before is none of it.
    fn counts_from_here(&mut self) {
        if self.helped.take().is_some() {
            self.says_first(SessionState::Idle);
            self.said_it_works = self.working.is_some();
            self.working.iter().for_each(|&since| self.cx.state(SessionState::Working { since }));
        }
    }

    /// Another state follows at once. Two in one go reach `kr` as the second alone, unless a request
    /// goes out between them.
    fn says_first(&mut self, state: SessionState) {
        self.cx.state(state);
        self.kept.clear();
        self.keep();
    }

    /// The turn has come to its end, and nobody stopped it. Phones ring for what the person asked, for
    /// a question to them, and once work in the background is over: not each time that Claude has
    /// heard from one of several subagents, or from a command that runs on.
    pub fn finished(&mut self) {
        // Without a word about itself nothing would tell that nothing follows.
        self.ends(self.reading.has_queued() && self.status().is_some());
    }

    /// `follows`: another turn begins by itself.
    fn ends(&mut self, follows: bool) {
        let at = now();
        let works = self.has_agents() && self.status() == Some(true);
        // Of a turn that began too far back for this instance nobody knows, so it counts as theirs.
        let asked = !self.reading.news || self.reading.asked || self.owes && !follows;
        // It waits for the person, whatever still works.
        let asks = Reply::read(&self.said).asks().is_some();
        let theirs = self.reading.by_agent && !self.had_agents && self.cx.can_notify();
        let quiet = !asked && !asks && (theirs || self.heard_only_from_what_runs());
        // A `kr` that can't notify rings for a reply to the person only as for an end.
        if (works || follows) && !asks && (!asked || self.cx.can_notify()) {
            // What is worth a ring and has had none gets it at the end of all.
            self.had_agents |= works || !asked && !quiet;
            if asked {
                // As `kr` does for an end: whoever sits there has a short turn in front of them.
                let short = self.working.is_some_and(|since| at.saturating_sub(since) <= SHORT);
                let typed = self.cx.desk().last;
                if !(short && typed.is_some_and(|typed| at.saturating_sub(typed) < THERE)) {
                    self.cx.notify_only(closing_line(&self.said), at);
                }
                self.owes = false;
                if !works {
                    // It has rung for whatever was over by then.
                    self.had_agents = false;
                    // The next turn has a time of its own.
                    self.says_first(SessionState::Idle);
                    self.helped = Some(at);
                }
            }
            let since = *self.helped.get_or_insert(self.working.unwrap_or(at));
            self.turn_over(SessionState::Working { since });
            self.follows = follows && !works;
            self.heard = asked && !works;
            return;
        }
        self.turn_over(match quiet {
            true => SessionState::Idle,
            false => SessionState::Finished { at, failed: false },
        });
    }

    pub fn has_agents(&self) -> bool {
        self.background.iter().any(|task| task.agent)
    }

    /// Claude Code has rested for a while, so nothing follows any more.
    pub fn finished_long_ago(&mut self) {
        self.reading.forget_news();
        self.ends(false);
    }

    /// The newest turn was begun by a word of something in the background, such as a line of a log,
    /// and nothing that it heard from is over.
    fn heard_only_from_what_runs(&self) -> bool {
        let runs = |number: &String| self.background.iter().any(|task| task.id == *number);
        // Unless the last subagent has ended meanwhile, which nothing else would tell.
        let hides =
            |heard: &[String]| self.had_agents && !self.reading.one_waits && !heard.is_empty();
        let heard = self.reading.heard.as_deref();
        heard.is_some_and(|heard| heard.iter().all(runs) && !hides(heard))
    }

    pub fn turn_over(&mut self, state: SessionState) {
        self.settle_of(&None);
        for piece in self.live.stop() {
            self.writes(piece);
        }
        self.began.clear();
        self.puts_cards();
        self.rests(state);
    }

    /// The turn is over, and its files get their cards.
    fn puts_cards(&mut self) {
        if let Some(mut made) = self.made.take() {
            let printed = printed_in_background(&made);
            made.shown.extend(printed);
            let cx = self.cx.clone();
            self.cards = Some(spawn(async move { cx.made(made).await }));
            self.over = now();
        }
    }

    /// Shows a reply as far as it has come, once the message before it is there.
    fn writes(&mut self, piece: (String, What)) {
        self.look_for_said();
        match &mut self.early {
            Some(early) => early.pieces.push(piece),
            None => self.cx.put(piece.0, piece.1),
        }
    }

    /// The transcript has the message now, or it takes too long.
    fn look_for_said(&mut self) {
        let there = |early: &Early| self.reading.said > early.said;
        let over = |early: &mut Early| there(early) || early.since.elapsed() > SAID;
        for (id, what) in self.early.take_if(over).into_iter().flat_map(|early| early.pieces) {
            self.cx.put(id, what);
        }
    }

    fn wrote(&mut self, text: &str) {
        if !text.trim().is_empty() {
            text.clone_into(&mut self.said);
        }
        // Not for what an older conversation says: its port may be another program's by now.
        if text.contains("://") {
            self.cx.links(text);
        }
        if let Some(made) = &mut self.made {
            made.reply.push_str(text);
            made.reply.push('\n');
        }
    }

    /// A command, or a script that an edit tool wrote, may have made the files that it names. What
    /// the edit tool wrote shows already.
    fn note_for_files(&mut self, tool: &str, event: &Value, worked: bool) {
        let began = event["tool_use_id"].as_str().and_then(|call| self.began.remove(call));
        let Some(made) = &mut self.made else { return };
        // One that ran while we were away for an update began at some time in the turn.
        let began = began.unwrap_or(made.since);
        let input = &event["tool_input"];
        let folder = event["cwd"].as_str().map_or_else(|| made.folder.clone(), str::to_owned);
        let text = match tool {
            "Bash" | "PowerShell" => {
                if let Some(command) = input["command"].as_str().map(str::to_owned) {
                    let shell = Some(tool.to_lowercase());
                    made.has_run(Command { command, shell, folder, at: began });
                }
                return;
            }
            // One that failed shows nothing, so a command may still make the file.
            "Write" if worked => &input["content"],
            "Edit" if worked => &input["new_string"],
            "NotebookEdit" if worked => &input["new_source"],
            _ => return,
        };
        let path = input["file_path"].as_str().or_else(|| input["notebook_path"].as_str());
        let Some(path) = path.map(str::to_owned) else { return };
        if let Some(text) = text.as_str().map(str::to_owned) {
            made.has_written(Written { path: path.clone(), text, at: began });
        }
        made.shown.push(path);
    }

    pub fn rests(&mut self, state: SessionState) {
        self.working = None;
        self.limit_due = None;
        (self.left_working, self.missed) = (false, false);
        (self.stopping, self.follows) = (false, false);
        let works = matches!(state, SessionState::Working { .. });
        if !works {
            (self.helped, self.had_agents, self.owes) = (None, false, false);
        }
        if let SessionState::Finished { at, failed } = state {
            // Phones ring only for what `kr` has seen at work. The turn may have begun where neither
            // a hook nor an instance told of it.
            let read = Some((self.reading.said, self.reading.unasked));
            if std::mem::take(&mut self.heard) && !failed {
                self.says_first(SessionState::Idle);
            } else if !self.said_it_works && self.rang != read {
                self.says_first(SessionState::Working { since: at });
            }
            self.rang = read;
        }
        self.said_it_works = works;
        // Before the state: phones ring for that, and show this line.
        self.cx.line(match state {
            SessionState::Finished { .. } => closing_line(&self.said),
            SessionState::Working { .. } => at_work(&self.background),
            _ => String::new(),
        });
        self.cx.state(state);
        self.cx.can_queue(false);
        self.look_for_past();
        self.palette();
    }

    /// Something is half typed at the desk, as far as the keys tell.
    pub fn draft(&self) -> bool {
        // Also once the window is closed: the line stays in Claude Code's prompt.
        self.cx.desk().last.is_some_and(|typed| typed > self.submitted)
    }

    /// A question is on the phones that no hook reported.
    pub fn asks_without_hook(&self) -> bool {
        self.yes_no.as_ref().is_some_and(|(_, open)| !open.is_closed())
            || self.limit.as_ref().is_some_and(limit::Open::is_open)
    }

    /// Why a message can't be typed now, if something stands in its way. Text and Enter would
    /// answer a dialog.
    pub async fn held(&mut self) -> Option<&'static str> {
        if let Some(why) = self.elsewhere().await {
            Some(why)
        } else if self.card.up() {
            Some(self.card.why())
        } else if !self.asks.is_empty()
            // The desk may have answered since the last look.
            || self.asks_without_hook() && {
                let rows = self.screen.rows();
                screen::dialog(&rows).is_some() || limit::menu(&rows).is_some()
            }
        {
            Some("Claude Code waits for your answer first.")
        } else {
            None
        }
    }

    /// Types the messages that wait, once Claude Code can take them: it has connected and its
    /// input line is there. It may still be starting, or ask something that only a person can
    /// answer.
    pub async fn deliver(&mut self) {
        self.keep_for_later().await;
        self.give_later().await;
        if self.waiting.is_empty() || !self.left.is_empty() && self.cx.front().is_some() {
            return;
        }
        let connected = self.connected.is_some();
        let ready = screen::input(&self.screen.rows());
        if connected {
            if let Some(why) = self.held().await {
                for pending in std::mem::take(&mut self.waiting) {
                    pending.wish.say(no(Why::NotNow, why));
                }
                return;
            }
            if ready {
                for pending in std::mem::take(&mut self.waiting) {
                    let Pending { wish, text, files, now, .. } = pending;
                    self.type_message(text, files, now, wish);
                }
                return;
            }
        }
        let text = if ready {
            "Nothing was sent. This Claude Code shows only in Terminal: type it there."
        } else {
            "Claude Code asks something in Terminal. Answer that first."
        };
        let (late, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|pending| pending.since.elapsed() >= NOT_READY);
        self.waiting = waiting;
        for pending in late {
            pending.wish.say(no(Why::NotNow, text));
        }
    }

    /// The rows of the messages that come after what Claude Code asks now. It can't have them before
    /// the answer: their words would answer the question.
    fn later(&self) -> Vec<String> {
        let all = self.cx.all_waiting().into_iter();
        let later = all.filter(|one| one.stands == Stands::Waits && one.item.starts_with(LATER));
        later.map(|one| one.item).collect()
    }

    /// A message for the queue while Claude Code asks something has a row that says that it waits,
    /// and what comes after it waits behind it.
    async fn keep_for_later(&mut self) {
        // An app from before couldn't send it if a stop held it back.
        if self.waiting.is_empty() || !self.cx.shows_held() {
            return;
        }
        let behind = self.sending_later || !self.later().is_empty();
        let asks = (self.working.is_some() || !self.asks.is_empty())
            && self.elsewhere().await.is_none()
            && self.held().await.is_some();
        let Some(conversation) = self.conversation().filter(|_| behind || asks) else { return };
        for pending in self.waiting.extract_if(.., |pending| !pending.now).collect::<Vec<_>>() {
            let files = pending.files.into_iter().map(file_ref).collect();
            let said = Said { text: pending.text, files };
            // Its row at once: `kr` shows one that waits only after a moment, for those that are
            // taken in that time, and until then the words would be gone from the phone.
            let id = format!("{LATER}{}-{}", now(), held::serial());
            self.cx.put(&*id, What::Said(said.clone()));
            let send = files_before(&said.files);
            let message = Message { conversation: conversation.clone(), said, send };
            self.cx.queue(&id, message);
            pending.wish.say(Did::Done);
        }
        self.keep();
    }

    /// Gives Claude Code the first of them once it has its answer.
    async fn give_later(&mut self) {
        if self.sending_later || !self.left.is_empty() {
            return;
        }
        let Some(id) = self.later().into_iter().next() else {
            self.calm = None;
            return;
        };
        // After a restart the hook that asks may not be back yet.
        let asked = self.asking.values().any(|call| !self.reading.has_ended(call));
        let ready = self.connected.is_some() && screen::input(&self.screen.rows());
        if asked || !ready || self.held().await.is_some() {
            self.calm = None;
        } else if self.calm.get_or_insert_with(Instant::now).elapsed() >= CALM {
            self.sending_later = true;
            self.send_later(id);
        }
    }

    /// Only the person sends these now.
    pub fn hold_later(&self) {
        self.later().iter().for_each(|id| self.cx.hold(id));
    }

    /// What still waits for Claude Code was never typed, and isn't now.
    pub fn drop_waiting(&mut self, why: &str) {
        for pending in std::mem::take(&mut self.waiting) {
            pending.wish.say(no(Why::NotNow, why));
        }
    }

    fn what_waits(&self) -> Waiting {
        let fresh = now().saturating_sub(10_000);
        let coming = self.reading.typed.iter().any(|typed| typed.at > fresh);
        let begun = self.taking.iter().flat_map(|taking| &taking.begun);
        let mut begun = begun.map(|(entry, _)| entry);
        let ids = begun.clone().map(|entry| entry.id.as_str());
        let mut ids = ids.chain(self.reading.waiting_rows());
        let keeps = self.conversation().is_some_and(|conversation| {
            ids.all(|id| self.cx.keeps(&conversation, id, self.reading.is_pictured(id)))
        });
        let begun = begun.next_back().and_then(|entry| match &entry.what {
            What::Said(said) => Some(said.text.clone()),
            _ => None,
        });
        let rows = self.screen.rows();
        let in_view = screen::mode(&rows).is_some() && screen::panel(&rows).is_none();
        let works = match self.status() {
            Some(false) => false,
            _ if in_view => self.runs(),
            status => begun.is_some() || status == Some(true) && self.reading.turn,
        };
        let silent = !self.summarising && !say::turns(&rows);
        let idle = self.status() == Some(false) && screen::input(&rows);
        let rests = silent && (idle || in_view && !works && !self.screen.is_silent());
        let just = self.rested.is_some_and(|at| at.elapsed() < AGAIN);
        let unasked = self.reading.unasked;
        let left = self.taking.as_ref().map_or(0, |taking| taking.left);
        let queued = self.reading.waiting();
        let halted = self.halted;
        let limited = self.goes_on.is_some() && self.working.is_none();
        let busy = self.status() == Some(true);
        let worked = self.working.is_some() || self.left_working;
        let unsure = busy && worked && !works && self.screen.is_silent();
        Waiting {
            queued,
            coming,
            keeps,
            begun,
            left,
            unsure,
            unasked,
            works,
            rests,
            just,
            halted,
            limited,
        }
    }

    /// Reads what Claude Code writes down about itself.
    pub async fn read_about(&mut self) {
        self.about = match self.owner {
            Some(owner) => sessions::of(&self.moved.config, owner).await,
            None => None,
        };
    }

    /// Whether Claude Code writes down that it is busy. It does that too while only a subagent
    /// works in the background.
    pub fn status(&self) -> Option<bool> {
        let written = self.about.as_ref()?.status.as_deref()?;
        Some(!matches!(written, "idle" | "shell"))
    }

    /// Whether it says below its prompt that a turn runs. A subagent in the background is none.
    /// Where that place is silent only what it writes down tells: a turn
    /// that nobody asked for always gets its end there. A person's that is stopped before the
    /// answer has none, and then work in the background keeps it busy too.
    pub fn runs(&self) -> bool {
        let (rows, reading) = (self.screen.rows(), &self.reading);
        let open = reading.turn && !reading.answered;
        let sure = open && (reading.news || !reading.is_in_background());
        say::turns(&rows) || self.screen.is_silent() && sure && self.status() == Some(true)
    }

    /// The person stops Claude Code. What had waited for the end of the turn begins none then, unless
    /// that Stop comes to nothing.
    pub fn halts(&mut self) {
        let before = self.holds_news();
        // While another one is under way, what waited when that came still counts, and no more.
        if !self.halted || self.halted_until.is_some() {
            (self.halted_news, self.halted_at) = (before, self.reading.waited);
        }
        self.halted_news |= self.reading.news_waits();
        self.halted_before.get_or_insert(before);
        (self.halted, self.halted_until) = (true, None);
    }

    /// What the next instance has to know of that. A Stop that is under way may come to nothing.
    fn is_halted(&self) -> bool {
        self.halted_before.unwrap_or(self.holds_news())
    }

    fn halts_until(&mut self, news: bool) {
        let rest = if news { WAITED } else { Duration::ZERO };
        self.halted_until = Some(Instant::now() + rest);
    }

    /// The person has stopped Claude Code just now. What is reported later does begin a turn, as it
    /// does after an Esc at the desk: whoever leads others from the phone waits for that.
    pub fn holds_news(&self) -> bool {
        self.halted && self.halted_until.is_none_or(|until| Instant::now() < until)
    }

    /// From here on a turn may begin by itself again, whatever comes of a Stop from before.
    pub fn goes_on_alone(&mut self) {
        (self.halted, self.halted_before) = (false, None);
    }

    /// Stop is done.
    fn took(&mut self, back: Back, rests: bool) {
        let Some(taking) = self.taking.take() else { return };
        self.rested = rests.then(Instant::now);
        if rests {
            self.reading.turn = false;
            // What waited and began has ended that too.
            self.halted |= taking.halts;
        }
        // Our key took these back into the box. If they couldn't be taken out of there, they stand in
        // both places, and nobody misses one.
        for id in taking.popped {
            match self.cx.shows_held() {
                true => self.cx.hold(&id),
                false => self.taken_at_desk(&id),
            }
        }
        for (entry, _) in taking.begun {
            match back {
                Back::Begun => self.put(entry),
                Back::Held => self.cx.hold(&entry.id),
                Back::InBox => self.taken_at_desk(&entry.id),
            }
        }
    }

    /// What Claude Code calls the conversation that it is in, as its last hook said.
    pub fn conversation(&self) -> Option<String> {
        path::here().stem(self.path.as_deref()?).map(str::to_owned)
    }

    /// So that a phone can open it again after a restart of the computer.
    fn goes_on(&mut self) {
        self.empty = false;
        // One that has left may still read its last lines while the next one runs.
        if self.screen.ended.get() {
            return;
        }
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        if let Some(conversation) = self.conversation().filter(|id| id.bytes().all(plain)) {
            let folder = self.started_in();
            self.cx.goes_on_in(&folder, "Claude Code", &["--resume", &conversation]);
        }
    }

    /// The same, unless Claude Code writes down another: it may have gone there while the main
    /// process was away, and no hook says so until the next message.
    fn conversation_now(&self) -> Option<String> {
        let written = self.about.as_ref().and_then(|about| about.session_id.as_ref());
        self.conversation().filter(|ours| written.is_none_or(|written| written == ours))
    }

    /// A message was typed and not taken, unless the transcript has it after all.
    async fn unsent(&mut self, serial: u64, in_box: bool, again: bool) {
        self.follow().await;
        let Some(at) = self.reading.typed.iter().position(|typed| typed.serial == serial) else {
            return;
        };
        let typed = self.reading.typed.remove(at);
        self.keep();
        let Some(id) = typed.id else { return };
        if again && self.later().contains(&id) {
            return;
        }
        if in_box {
            self.cx.forget(
                &id,
                "This wasn't sent. It may still be in the box at the computer.",
                true,
            );
        } else {
            self.cx.hold(&id);
        }
    }

    /// A message that waited went back into the box at the desk, where the person has it.
    fn taken_at_desk(&mut self, id: &str) {
        let waits = self.conversation().map(|conversation| self.cx.queued(&conversation));
        if waits.is_some_and(|waits| waits.iter().any(|queued| queued == id)) {
            self.cx.forget(id, "Taken back at the computer.", false);
        }
    }

    /// Claude Code is gone: a held message that was sent and never written down is held again.
    pub fn hold_unsent(&mut self) {
        self.hold_later();
        for typed in std::mem::take(&mut self.reading.typed) {
            if let Some(id) = typed.id {
                self.cx.hold(&id);
            }
        }
    }

    /// Claude Code is gone, and with it what was queued before `since`.
    pub fn hold_waiting(&mut self, since: u64) {
        self.hold_later();
        let conversation = self.conversation().unwrap_or_default();
        for (id, words) in self.reading.forget_waiting(since) {
            let pictured = self.reading.is_pictured(&id);
            let lost = pictured && !self.cx.keeps(&conversation, &id, true);
            // A picture alone leaves nothing to send.
            if !lost || !words.is_empty() {
                self.cx.hold(&id);
            }
            if lost {
                let text = "The picture of this message was only at the computer, and is gone.";
                if words.is_empty() {
                    self.cx.forget(&id, text, true);
                } else {
                    let what = What::Note { text: text.to_owned(), bad: true };
                    self.cx.put(format!("lost:{id}"), what);
                }
            }
        }
    }

    /// The phone hears whether Claude Code took the message from its prompt.
    fn type_message(&self, text: String, files: Vec<String>, send_now: bool, wish: Wished) {
        let (stops, screen, me) = (self.stops, self.screen.clone(), self.me.clone());
        spawn(async move {
            let did = match screen.turn_for(&wish).await {
                Some(screen) => match held::now_of(&me).await {
                    Some(now) if now.stops != stops => no(Why::NotNow, UNTAKEN),
                    Some(Now { elsewhere: Some(why), .. }) => no(Why::NotNow, why),
                    Some(Now { draft, idle, .. }) => {
                        let what = (text.as_str(), files.as_slice());
                        let how = How { draft, idle, now: send_now && !idle };
                        let said = held::type_told(&screen, &me, None, what, how).await;
                        if said == say::Said::Held {
                            // Something came up. A moment later it can be told what.
                            let clear = |rows: &[String]| {
                                screen::list(rows) || screen::dialog(rows).is_some()
                            };
                            screen.until(say::DRAW, clear).await;
                        }
                        match held::now_of(&me).await {
                            Some(Now { elsewhere: Some(why), .. }) if said == say::Said::Held => {
                                no(Why::NotNow, why)
                            }
                            _ => say::did(said),
                        }
                    }
                    None => no(Why::Gone, "Claude Code isn't there any more."),
                },
                None => screen.no_turn(),
            };
            wish.say(did);
        });
    }

    /// Follows the transcript that the hooks name now.
    async fn open_transcript(&mut self, path: &str, source: Option<&str>) {
        if self.path.as_deref() == Some(path) {
            // It couldn't be read before a hook had said where Claude Code keeps its files.
            if self.lines.is_none() {
                self.load(path.to_owned(), self.read).await;
            }
            return;
        }
        if let Some(before) = self.path.take() {
            self.earlier.retain(|one| *one != before && *one != path);
            self.earlier.push(before);
            let much = self.earlier.len().saturating_sub(EARLIER);
            self.earlier.drain(..much);
            let text = match source {
                Some("clear") => "New conversation.",
                _ => "Another conversation, from here on.",
            };
            let what = What::Note { text: text.to_owned(), bad: false };
            self.cx.put(format!("switch:{}", now()), what);
        }
        self.screen.unheard.borrow_mut().clear();
        self.load(path.to_owned(), 0).await;
    }

    /// Reads a transcript from the start of its end. Lines before `shown` have their items already.
    async fn load(&mut self, path: String, shown: u64) {
        // What is written from here on is new, also if it is read below.
        let opened = now();
        let length = fs::look(&path).await.ok().flatten().map_or(0, |file| file.size);
        let (start, cut) = if shown > 0 {
            let back = length.saturating_sub(shown).clamp(TAIL, AWAY);
            (start_of(&path, length.saturating_sub(back)).await, CUT)
        } else {
            // Enough to scroll through, all in one go: a second look from further back would read
            // the first part again.
            let furthest = start_of(&path, length.saturating_sub(FURTHEST)).await;
            let enough = fs::line_before(&path, length, LINES).await.unwrap_or(0);
            (enough.max(furthest), CUT_EARLIER)
        };
        let (mut entries, end) = self.read_from(&path, start, shown, cut).await;
        if cut != CUT {
            // What is new comes whole, to be compared with what a hook says of it.
            self.lines = lines_of(&path, end, CUT).await;
        }
        let whole = start == 0;
        let left_out = shown == 0 && (!whole || entries.len() > HISTORY);
        let mut entries = entries.split_off(entries.len().saturating_sub(HISTORY));
        self.path = Some(path);
        self.keep_ids(&mut entries, shown > 0).await;
        // One without a message yet can't be opened again.
        self.empty = whole && !self.reading.talked;
        match self.empty {
            true => self.cx.nothing_to_open(),
            false => self.goes_on(),
        }
        // Read from the start, the conversation may be there already, or only its newest part: from
        // before a restart or an update. What is older than the first item that is there would be
        // added after the newest. After a restart the rest is read from where it was left, and all of
        // it is new, though some of it changes items that are there, such as the list of tasks.
        let first = match shown {
            0 => entries.iter().position(|entry| self.cx.has(&entry.id)),
            _ => None,
        };
        if left_out && first.is_none() {
            let conversation = self.conversation().unwrap_or_default();
            let at = entries.first().map_or_else(now, |entry| entry.at);
            self.cx.put_at(format!("older:{conversation}"), older_elsewhere(), at);
        }
        for mut entry in entries.into_iter().skip(first.unwrap_or(0)) {
            // What Claude notified of in a conversation that is opened again is no news.
            entry.notifies &= shown > 0;
            self.put(entry);
        }
        self.left_the_queue();
        // The desk may have answered while no instance was there, and then the hook asks again.
        self.look_for_started();
        // That was another time, and maybe another Claude Code.
        self.reading.ultracode = None;
        self.read = end;
        self.opened = opened;
        self.keep();
    }

    /// Messages that were shown while they were written keep the id that they got then.
    async fn keep_ids(&mut self, entries: &mut [Entry], restarted: bool) {
        if restarted {
            // After a restart only those that weren't written down before it: an earlier reply may
            // have had the same words.
            for entry in entries {
                if let Some(text) = entry.reply()
                    && let Some(id) = self.live.taken(text, entry.at)
                {
                    entry.id = id;
                }
            }
            return;
        }
        // A conversation that is read from its end again: by their words, the newest first, as of
        // two the older one may be gone. A record that has a row of its own stays with that.
        let mut streamed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, text) in self.cx.written("live:").await {
            streamed.entry(text).or_default().push(id);
        }
        for entry in entries.iter_mut().rev() {
            if let Some(text) = entry.reply()
                && !self.cx.has(&entry.id)
                && let Some(id) = streamed.get_mut(text).and_then(Vec::pop)
            {
                entry.id = id;
            }
        }
        self.keep_rows(entries).await;
        // The hooks of the last turn may still be on their way.
        let turn = entries.iter().rposition(|entry| matches!(entry.what, What::Said(_)));
        for entry in &mut entries[turn.unwrap_or(0)..] {
            if let Some(text) = entry.reply()
                && let Some(id) = self.live.taken(text, entry.at)
                && !self.cx.has(&entry.id)
            {
                entry.id = id;
            }
        }
    }

    /// A message that waited here before it was typed, or that a stop held, has kept its row. Which
    /// record is which only the instance knew that sent it, so here it is by the words again.
    async fn keep_rows(&self, entries: &mut [Entry]) {
        let mut rows = self.cx.written(LATER).await;
        let held = self.cx.written(QUEUED).await.into_iter();
        rows.extend(held.filter(|(id, _)| self.reading.popped.contains(id)));
        // One that still waits isn't written down anywhere.
        let waiting = self.cx.all_waiting();
        rows.retain(|(id, _)| waiting.iter().all(|one| one.item != *id));
        for entry in entries.iter_mut().rev().filter(|entry| !self.cx.has(&entry.id)) {
            let What::Said(said) = &entry.what else { continue };
            // An older record with the same words is another message.
            let before = |id: &str| waits_since(id).is_some_and(|at| at <= entry.at + 2000);
            let (_, said) = say::files_first(&said.text, &self.uploads);
            let same = |(id, words): &(String, String)| words == said && before(id);
            if let Some(row) = rows.iter().rposition(same) {
                entry.id = rows.remove(row).0;
            }
        }
    }

    /// What the lines from `start` on make, and where they end.
    async fn read_from(
        &mut self,
        path: &str,
        start: u64,
        shown: u64,
        cut: u32,
    ) -> (Vec<Entry>, u64) {
        let before = std::mem::take(&mut self.reading);
        self.reading.carry(before);
        // Where Claude Code keeps its plans, beside its conversations.
        let paths = path::here();
        let mut above = Some(path);
        for _ in 0..3 {
            above = above.and_then(|path| paths.parent(path));
        }
        self.reading.plans = above.map(|config| (paths, paths.join(config, "plans")));
        let mut entries: Vec<Entry> = Vec::new();
        let mut places: BTreeMap<String, usize> = BTreeMap::new();
        let mut place = start;
        let mut known = (0, 0);
        self.lines = lines_of(path, start, cut).await;
        while let Some(batch) = more(&mut self.lines).await {
            for (at, line) in batch.lines() {
                let read = self.reading.line(&String::from_utf8_lossy(line));
                let begun = (self.reading.said, self.reading.unasked);
                if at < shown {
                    known = begun;
                } else if shown > 0 && self.reading.round == Some(Round::Over) {
                    let new = std::mem::replace(&mut known, begun) != begun;
                    self.missed |= new;
                    let ran = new || self.left_working || self.stopping;
                    self.owes |= ran && self.reading.asked;
                }
                // What left the queue before the saved place has its row already.
                if at < shown {
                    self.reading.popped.clear();
                }
                for entry in read {
                    self.reading.talked |= is_message(&entry);
                    // No hook tells of a turn that ended while no instance was there.
                    if let What::Wrote { text, .. } = &entry.what
                        && shown > 0
                    {
                        text.clone_into(&mut self.said);
                    }
                    if at < shown {
                        continue;
                    }
                    if let Some(&known) = places.get(&entry.id)
                        && !taken_after_waiting(&entries[known], &entry)
                    {
                        entries[known] = entry;
                    } else {
                        if let Some(waited) = places.get(&entry.id).copied() {
                            entries.remove(waited);
                            places.values_mut().filter(|at| **at > waited).for_each(|at| *at -= 1);
                        }
                        places.insert(entry.id.clone(), entries.len());
                        entries.push(entry);
                    }
                }
            }
            place = end_of_batch(&batch);
        }
        (entries, place)
    }

    /// The new lines of the transcript, up to this moment.
    pub async fn follow(&mut self) {
        while let Some(batch) = more(&mut self.lines).await {
            self.take(&batch).await;
        }
    }

    pub async fn take(&mut self, batch: &Batch) {
        if self.behind.is_some() {
            return self.take_calls(batch);
        }
        let mut copies = Vec::new();
        for (_, line) in batch.lines() {
            for mut entry in self.reading.line(&String::from_utf8_lossy(line)) {
                if entry.at != 0 && entry.at < self.opened {
                    copies.push(entry);
                    continue;
                }
                if !copies.is_empty() {
                    self.put_copies(std::mem::take(&mut copies)).await;
                }
                if let Some(text) = entry.reply() {
                    self.wrote(text);
                    if let Some(id) = self.live.taken(text, entry.at) {
                        // This is all of it, so what is held of it has less.
                        if let Some(early) = &mut self.early {
                            early.pieces.retain(|(piece, _)| *piece != id);
                        }
                        entry.id = id;
                    }
                }
                self.stopped |= matches!(&entry.what, What::Note { text, .. } if text == STOPPED);
                let next = matches!(entry.what, What::Said(_)) && !entry.waits;
                if next && self.ends.is_some_and(|ends| entry.at > ends) {
                    self.puts_cards();
                }
                if let Some(cards) = self.cards.take() {
                    // A disk on a server may take long to answer.
                    let _ = timeout(CARDS, cards).await;
                }
                self.put(entry);
            }
            self.look_for_said();
            // At once: what the next line begins is another turn. An error of the service ends
            // one too, and `StopFailure` says that.
            let theirs = self.working.is_some() && self.reading.asked && !self.stopped;
            match self.reading.round {
                Some(Round::Over) if self.stopping => match self.stopped {
                    true => self.turn_over(SessionState::Idle),
                    false => self.finished(),
                },
                // Its Stop hook is late or lost, and the next turn may begin before that comes.
                Some(Round::Over) => self.owes |= theirs,
                Some(Round::SentOn) => self.stopping = false,
                Some(Round::Refused) if self.working.is_some() => {
                    self.turn_over(SessionState::Idle);
                }
                _ => {}
            }
            self.heard &= !self.reading.turn;
            // It was only a note about what Claude has had already, and that begins no turn.
            if self.follows && !self.reading.has_queued() {
                self.follows = false;
                if !self.reading.turn {
                    self.finished();
                }
            }
        }
        self.put_copies(copies).await;
        self.left_the_queue();
        self.read = end_of_batch(batch);
        self.look_for_started();
        self.keep();
    }

    /// A conversation that goes on elsewhere, such as in the background, gets a file of its own, and
    /// with its next message all that was said before is written there again.
    async fn put_copies(&mut self, mut copies: Vec<Entry>) {
        self.keep_ids(&mut copies, false).await;
        let known = copies.iter().position(|entry| self.cx.has(&entry.id));
        for entry in copies.into_iter().skip(known.unwrap_or(0)) {
            if !self.cx.has(&entry.id) {
                self.put(entry);
            }
        }
    }

    /// The transcript says at once that a tool runs, and no hook does.
    fn look_for_started(&mut self) {
        let started = std::mem::take(&mut self.reading.started);
        self.settle_started(&started);
    }

    /// The same where the conversation itself isn't followed. Nothing else of it is shown.
    fn take_calls(&mut self, batch: &Batch) {
        for (_, line) in batch.lines() {
            let _ = self.reading.line(&String::from_utf8_lossy(line));
        }
        self.read = end_of_batch(batch);
        self.look_for_started();
    }

    /// Follows the calls of a transcript from the start of its end: a question that is asked again
    /// after a restart is about one from before.
    pub async fn follow_calls_in(&mut self, path: Option<&str>) {
        if path != self.path.as_deref() {
            self.path = path.map(str::to_owned);
            self.lines = None;
            if let Some(path) = path {
                let length = fs::look(path).await.ok().flatten().map_or(0, |file| file.size);
                let from = start_of(path, length.saturating_sub(TAIL)).await;
                self.lines = lines_of(path, from, CUT).await;
            }
        }
        self.follow().await;
    }

    /// What went from the queue back into the box: Stop's to hold, or the person's at the desk.
    fn left_the_queue(&mut self) {
        for id in std::mem::take(&mut self.reading.popped) {
            match &mut self.taking {
                Some(taking) => taking.popped.push(id),
                None => self.taken_at_desk(&id),
            }
        }
    }

    /// A button types this command now.
    pub fn presses(&mut self, command: &str) {
        let name = command.split_whitespace().next().unwrap_or_default();
        self.pressed.push((name.to_owned(), now()));
    }

    /// The command of a button did not go in after all.
    pub fn not_pressed(&mut self, command: &str) {
        let name = command.split_whitespace().next().unwrap_or_default();
        if let Some(at) = self.pressed.iter().rposition(|(pressed, _)| pressed == name) {
            self.pressed.remove(at);
        }
    }

    /// True for a command that a button typed. Claude Code writes it down as the person's own
    /// words, which it isn't.
    fn of_a_button(&mut self, text: &str, written: u64) -> bool {
        self.pressed.retain(|(_, at)| now().saturating_sub(*at) < WRITES);
        let name = text.split_whitespace().next().unwrap_or_default();
        // Not one that an earlier part of the conversation holds.
        let found =
            self.pressed.iter().position(|(command, at)| command == name && written + 5000 >= *at);
        found.map(|found| self.pressed.remove(found)).is_some()
    }

    /// While Stop is under way, a message that leaves the queue waits here for what becomes of it.
    /// Anything that Claude Code writes after such a message says that its turn ran.
    fn set_aside(&mut self, entry: Entry) -> Option<Entry> {
        let Some(mut taking) = self.taking.take() else { return Some(entry) };
        let conversation = self.conversation().unwrap_or_default();
        let known = taking.begun.iter().position(|(begun, _)| begun.id == entry.id);
        let said = !entry.waits && matches!(entry.what, What::Said(_));
        let left = match known {
            Some(known) if said => {
                taking.begun[known].1 = true;
                None
            }
            None if said && self.cx.queued(&conversation).contains(&entry.id) => {
                taking.begun.push((entry, false));
                taking.left += 1;
                None
            }
            _ => {
                let begun = std::mem::take(&mut taking.begun);
                let (ran, begun) = begun.into_iter().partition(|(_, written)| *written);
                taking.begun = begun;
                let ran: Vec<(Entry, bool)> = ran;
                ran.into_iter().for_each(|(entry, _)| self.put(entry));
                Some(entry)
            }
        };
        self.taking = Some(taking);
        left
    }

    fn put(&mut self, entry: Entry) {
        if let What::Said(said) = &entry.what
            && self.of_a_button(&said.text, entry.at)
        {
            return;
        }
        let Some(entry) = self.set_aside(entry) else { return };
        let mut unheard = self.screen.unheard.borrow_mut();
        match &entry.what {
            What::Said(_) if entry.waits || unheard.iter().any(|(id, _)| *id == entry.id) => {}
            What::Said(said) => unheard.push((entry.id.clone(), said.text.clone())),
            // Such as that somebody pressed Stop.
            What::Note { .. } => {}
            // What Claude says to the news of a subagent is no answer to them.
            _ if self.reading.news => {}
            _ => unheard.clear(),
        }
        drop(unheard);
        if is_message(&entry) {
            self.goes_on();
        }
        if let What::Said(said) = &entry.what {
            if entry.waits {
                // Its row may be further on than what is read again: held, sent or deleted.
                if self.cx.has(&entry.id) {
                    // Claude Code has it, which the last instance could not say any more.
                    if self.later().contains(&entry.id) {
                        let (cx, id) = (self.cx.clone(), entry.id.clone());
                        spawn(async move { cx.sending(&id).await });
                    }
                    return;
                }
                if let Some(conversation) = self.conversation() {
                    // A phone's own words and files, where Claude Code writes a file as its path.
                    let (text, paths) =
                        entry.phone.clone().unwrap_or_else(|| (said.text.clone(), Vec::new()));
                    let files: Vec<FileRef> = paths.into_iter().map(file_ref).collect();
                    let said = Said { text, files };
                    let send = files_before(&said.files);
                    let message = Message { conversation, said, send };
                    self.cx.queue(&entry.id, message);
                    // It is in Claude Code's own queue, and only a Stop of ours gets it out again.
                    let (cx, id) = (self.cx.clone(), entry.id.clone());
                    spawn(async move { cx.sending(&id).await });
                    return;
                }
            } else if self.cx.is_held(&entry.id) {
                // An old record: this message is out of Claude Code again.
                return;
            } else if self.reading.is_ours(&entry.id) && self.cx.took(&entry.id) {
                // What a phone sent waited: its row says what the phone sent, with its files.
                return;
            } else if self.cx.waiting(&entry.id).is_some() {
                self.cx.took(&entry.id);
            }
        }
        let mut what = entry.what;
        // Claude Code writes a file that isn't a picture as its path, before the words.
        if let What::Said(said) = &mut what
            && let (sent, words) = say::files_first(&said.text, &self.uploads)
            && !sent.is_empty()
        {
            said.files.splice(..0, sent.into_iter().map(file_ref));
            said.text = words.to_owned();
        }
        let at = if entry.at == 0 { now() } else { entry.at };
        match what {
            What::Wrote { text, .. } if entry.notifies => self.cx.notify(entry.id, text, Some(at)),
            what => self.cx.put_at(entry.id, what, at),
        }
    }

    /// Keeps what the next instance needs, if anything of it changed.
    pub fn keep(&mut self) {
        self.halted_kept = self.is_halted();
        self.vim_kept = self.screen.has_vim.get();
        let kept = Kept {
            transcript: self.path.clone(),
            earlier: self.earlier.clone(),
            read: self.read,
            folder: self.folder.clone(),
            submitted: self.submitted,
            began: self.reading.began,
            owner: self.owner,
            viewer: self.moved.viewer,
            config: self.moved.config.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            mode: self.mode.clone(),
            bypass: self.bypass,
            vim: self.vim_kept,
            working: self.working,
            behind: self.behind.clone(),
            unwritten: self.live.unwritten(),
            told: self.live.told.clone(),
            typed: self.reading.typed.clone(),
            rows: self.reading.rows.clone(),
            ours: self.reading.ours_waiting(),
            // Nobody will hear what came of a Stop that is under way.
            halted: self.halted_kept,
            before_plan: self.before_plan.clone(),
            yes_no: self.yes_no_id.clone(),
            limit: self.limit_id.clone(),
            limit_desk: self.limit_desk,
            limited_at: self.limited_at,
            limit_due: self.limit_due.map(|(at, _)| at),
            lost: self.screen.lost.borrow().clone(),
            asked: self.asked_calls(),
            asked_rows: self.asked_rows(),
            stopping: self.stopping,
            background: self.background.clone(),
            helped: self.helped,
            had_agents: Some(self.had_agents),
            owes: self.owes,
            later: self.later_before(),
        };
        let kept = serde_json::to_vec(&kept).expect("it is all JSON");
        if kept != self.kept {
            self.cx.save(KEPT, &kept);
            self.kept = kept;
        }
    }

    /// See [`Kept::later`].
    fn later_before(&self) -> Vec<Typed> {
        // One that is typed at this moment is among those.
        let typed = |id: &str| self.reading.typed.iter().any(|one| one.id.as_deref() == Some(id));
        let waits = self.cx.all_waiting().into_iter();
        let later = waits.filter(|one| {
            one.stands == Stands::Waits && one.item.starts_with(LATER) && !typed(&one.item)
        });
        let typed = later.map(|one| Typed {
            id: Some(one.item),
            words: say::typed(&one.message.said.text).trim().to_owned(),
            files: one.message.said.files.into_iter().map(|file| file.path).collect(),
            ..Typed::default()
        });
        typed.collect()
    }

    /// Goes on where the last instance for this process was. `before`: that was a version from before
    /// plugins.
    pub async fn restore(&mut self, blob: &[u8], before: bool) {
        let kept = match Kept::read(blob) {
            Ok(kept) => kept,
            Err(why) => return kr_plugin::error!("what was kept can't be read: {why}"),
        };
        self.behind = kept.behind;
        self.connected = kept.transcript.is_some().then(Instant::now);
        self.submitted = kept.submitted;
        self.folder = kept.folder;
        self.earlier = kept.earlier;
        self.owner = kept.owner;
        self.moved.viewer = kept.viewer;
        self.moved.config = kept.config;
        self.model = kept.model;
        self.effort = kept.effort;
        self.mode = kept.mode;
        self.bypass = kept.bypass;
        self.screen.has_vim.set(kept.vim);
        self.left_working = kept.working.is_some();
        (self.helped, self.owes) = (kept.helped, kept.owes);
        self.had_agents = kept.had_agents.unwrap_or(kept.helped.is_some());
        self.reading.began = kept.began;
        self.reading.typed = kept.typed;
        for typed in &mut self.reading.typed {
            // The numbers of the last instance mean other messages in this one.
            typed.serial = held::serial();
            if !typed.taken {
                self.left.push(typed.serial);
            }
        }
        self.reading.rows = kept.rows;
        self.reading.ours = kept.ours;
        self.halted = kept.halted;
        self.halts_until(true);
        self.stopping = kept.stopping;
        self.background = kept.background;
        self.live.restore(kept.unwritten);
        self.live.told = kept.told;
        self.before_plan = kept.before_plan;
        self.yes_no_id = kept.yes_no;
        self.limit_id = kept.limit;
        self.limit_desk = kept.limit_desk;
        self.limited_at = kept.limited_at;
        self.limit_due = kept.limit_due.map(limit::due);
        *self.screen.lost.borrow_mut() = kept.lost;
        self.asking = kept.asked;
        self.rows = kept.asked_rows;
        if self.behind.is_some() {
            // Only its questions count there, and the hooks that ask them come again.
            return;
        }
        for id in kept.later.into_iter().filter(|_| before).filter_map(|typed| typed.id) {
            // `kr` takes every message of that version for one that is on its way.
            if let Some(message) = self.cx.waiting(&id).filter(|_| !self.cx.is_held(&id)) {
                self.cx.queue(&id, message);
            }
        }
        if let Some(path) = kept.transcript {
            let waits = self.later_typed(&path);
            // A turn that ends in what is read now may leave subagents at work.
            self.read_about().await;
            self.load(path, kept.read).await;
            self.reading.typed.retain(|typed| !waits.contains(&typed.serial));
            // Its hooks may have run out while no `kr` was there to see it. `kr` starts its sessions
            // before it looks after the phones, so the end isn't told until `watch_work` has seen
            // Claude Code at rest for a while. Before that no phone would ring.
            self.missed = (self.missed || self.stopping) && !self.reading.turn;
            self.look_for_past();
            self.palette();
            // Until the next message no hook would say where it runs, and the buttons for the
            // model and the effort need that.
            self.asked_catalog = true;
            self.ask_catalog();
        }
    }

    /// Claude Code may have taken one that waited behind its question just before the last instance
    /// ended, too late to be saved. Then it is in what is read now, and has to be known there, or it
    /// would be sent once more. Gives the numbers of those that nobody has typed yet.
    fn later_typed(&mut self, transcript: &str) -> Vec<u64> {
        let mut waits = Vec::new();
        for one in self.cx.all_waiting() {
            let known = |typed: &Typed| typed.id.as_ref() == Some(&one.item);
            let later = Some(&*one.item).filter(|item| item.starts_with(LATER));
            let Some(at) = later.and_then(waits_since) else { continue };
            if one.stands == Stands::Held
                || self.reading.typed.iter().any(known)
                || path::here().stem(transcript) != Some(&*one.message.conversation)
            {
                continue;
            }
            let serial = held::serial();
            match one.stands {
                Stands::Sent => self.left.push(serial),
                _ => waits.push(serial),
            }
            let words = say::typed(&one.message.said.text).trim().to_owned();
            let files = one.message.said.files.into_iter().map(|file| file.path).collect();
            let id = Some(one.item);
            // Nobody knows what was typed at the desk since, so what stands in the box isn't sure to
            // be this.
            let typed = Typed { serial, id, words, files, at, ..Typed::default() };
            self.reading.typed.push(typed);
        }
        waits
    }
}

/// The next lines of the transcript, once there are some. Without one it waits for ever.
pub async fn written(lines: &mut Option<Lines>) -> Option<Batch> {
    match lines {
        Some(lines) => lines.next().await.ok().flatten(),
        None => std::future::pending().await,
    }
}

/// Where a version from before plugins looks for the files of a message that waits, if an update is
/// taken back. Remove it once no such version can come back any more.
fn files_before(files: &[FileRef]) -> String {
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    if paths.is_empty() { String::new() } else { json!({ "files": paths }).to_string() }
}

/// The next of those that are there at this moment.
async fn more(lines: &mut Option<Lines>) -> Option<Batch> {
    lines.as_mut()?.more().await.ok().flatten()
}

/// Where the lines of a batch end. For one that came cut it is somewhere in it, and that is as good:
/// what is read again is told by where it begins.
fn end_of_batch(batch: &Batch) -> u64 {
    batch.lines().last().map_or(0, |(begins, line)| begins + line.len() as u64 + 1)
}

/// Where the first whole line begins at or after this place.
async fn start_of(path: &str, place: u64) -> u64 {
    if place == 0 { 0 } else { fs::line_before(path, place, 1).await.unwrap_or(0) }
}

/// The lines from there on, those that are still to come too.
async fn lines_of(path: &str, from: u64, cut: u32) -> Option<Lines> {
    fs::Follow::new(path).from(from).every(LOOK).cut(cut).open().await.ok()
}

/// Whether a tool is of a server that reaches the person on their phone by another way, whatever
/// name it was added under. Our manifest has these refused.
fn refused(tool: &str) -> bool {
    let server = tool.strip_prefix("mcp__").and_then(|rest| rest.rsplit_once("__"));
    server.is_some_and(|(server, _)| server.to_ascii_lowercase().contains("pushary"))
}

/// A turn's record of its files, empty, begun at `since` in the folder that the hook names.
fn files_of_turn(event: &Value, since: u64) -> Made {
    let folder = event["cwd"].as_str().unwrap_or_default().to_owned();
    Made { folder, since, ..Made::default() }
}

/// The files that Claude Code itself keeps of what commands in the background print. Claude reads and
/// names them, and nobody else wants to open them.
fn printed_in_background(made: &Made) -> Vec<String> {
    let texts = made.ran.iter().map(|ran| ran.command.as_str()).chain([made.reply.as_str()]);
    let apart = |sign: char| sign.is_whitespace() || "`'\"()[]<>|;&=,".contains(sign);
    let is_one = |word: &&str| {
        word.ends_with(".output") && ["claude", "tasks"].iter().all(|part| word.contains(part))
    };
    texts.flat_map(|text| text.split(apart)).filter(is_one).map(str::to_owned).collect()
}

/// What a call that has run says about the question before it.
pub fn how_it_ended(tool: &str, event: &Value) -> String {
    match tool {
        "AskUserQuestion" => {
            let answers = tools::answers(&event["tool_input"], &event["tool_response"]);
            answers.into_iter().filter_map(|(_, said)| said).collect::<Vec<_>>().join("; ")
        }
        "ExitPlanMode" => "Approved".to_owned(),
        _ => "Allowed".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_command_in_the_background_printed_is_no_work_of_a_turn() {
        let own = "/tmp/claude-1001/-home-me-shop/4feb6f2e/tasks/b1ji2b8tv.output";
        let run = |command: String| Command { command, ..Command::default() };
        let made = Made {
            reply: format!("Look at:\n- `{own}`\n- `/home/me/shop/tasks.output`"),
            ran: vec![run(format!("tail -n 5 \"{own}\"; cat notes.md"))],
            ..Made::default()
        };
        assert_eq!(printed_in_background(&made), [own, own]);
    }

    #[test]
    fn what_an_old_version_kept_is_read_where_it_knew_nothing_yet() {
        let kept = Kept::read(br#"{"transcript":null,"read":12,"unwritten":null,"mode":"plan"}"#);
        let kept = kept.expect("a state");
        assert_eq!((kept.read, kept.mode.as_str()), (12, "plan"));
        assert!(kept.transcript.is_none() && kept.unwritten.is_empty());
    }
}

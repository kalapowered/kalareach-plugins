// SPDX-License-Identifier: Apache-2.0

//! The handle on the session: what phones see of it, the messages that wait, the questions to the
//! person, and the keyboard. Every task may have one.

use crate::api::talk::{Ask, FileRef, PaletteCommand, SessionState, What, Why};
use crate::api::{
    AtPrompt, Card, Desk, Did, Error, Made, Message, Millis, NOTIFY, Not, On, Phones, Process,
    Reopens, Reply, Show, Shown, Stands, Type, Typed, Waits, Want,
};
use crate::ask::AskTicket;
use crate::fs;
use crate::host::{self, Failed};
use crate::instance::{self, HERE};
use crate::screen::View;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedMutexGuard, watch};

#[derive(Clone, Debug)]
pub struct Cx {
    session: Arc<str>,
}

impl Cx {
    pub(crate) fn new(session: &str) -> Cx {
        Cx { session: session.into() }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    /// Where the program was started: the folder of the session, in most cases.
    pub fn folder(&self) -> String {
        HERE.with(|here| here.program().folder.clone())
    }

    /// The process that this instance follows.
    pub fn process(&self) -> Process {
        instance::process()
    }

    /// Its number in front, if it has the terminal.
    pub fn front(&self) -> Option<u64> {
        HERE.with(|here| *here.front.borrow())
    }

    // ---- What it can look at. Each is as new as the last message of `kr`, and each has a way to
    // ---- wait for the next change.

    pub fn screen(&self) -> Arc<View> {
        HERE.with(|here| here.screen.borrow().clone())
    }

    pub fn screens(&self) -> watch::Receiver<Arc<View>> {
        HERE.with(|here| here.screen.subscribe())
    }

    /// Who is at the computer, and how often they have typed there.
    pub fn desk(&self) -> Desk {
        HERE.with(|here| *here.desk.borrow())
    }

    pub fn desks(&self) -> watch::Receiver<Desk> {
        HERE.with(|here| here.desk.subscribe())
    }

    /// A phone shows the session now.
    pub fn looked_at(&self) -> bool {
        HERE.with(|here| here.phones.borrow().look)
    }

    /// No phone is paired that could answer anything.
    pub fn no_phones(&self) -> bool {
        HERE.with(|here| here.phones.borrow().none)
    }

    /// Whether a stop may hold messages back: the phones can show them.
    pub fn shows_held(&self) -> bool {
        HERE.with(|here| here.phones.borrow().show_held)
    }

    pub fn phones(&self) -> watch::Receiver<Phones> {
        HERE.with(|here| here.phones.subscribe())
    }

    // ---- The conversation

    /// Adds an item to the conversation, or replaces the one with this id where it stands. The id
    /// comes from the program, never from a counter, so that reading again changes nothing.
    pub fn put(&self, id: impl Into<String>, what: What) {
        self.put_item(id.into(), what, None);
    }

    /// The same for something that happened at another time than now, in milliseconds since 1970.
    pub fn put_at(&self, id: impl Into<String>, what: What, at: u64) {
        self.put_item(id.into(), what, Some(at));
    }

    /// Puts words into the conversation that the program has for the person now, and that need no
    /// answer, and notifies phones of them. Only the first time for an id: one that is there already
    /// stays as it is, and rings nobody. So say this wherever you hear of the words first, with when
    /// the program said them. Older ones, and all of them with a `kr` that can't do this yet, only
    /// stand in the conversation.
    pub fn notify(&self, id: impl Into<String>, text: impl Into<String>, at: Option<Millis>) {
        let (item, text) = (id.into(), text.into());
        if !HERE.with(|here| here.known.borrow_mut().insert(item.clone())) {
            return;
        }
        let want = match self.can_notify() {
            true => Want::Notify { item: Some(item), text, at },
            false => {
                Want::Put { item, what: What::Wrote { text, writing: false }, at, only_new: true }
            }
        };
        host::tell(want, &[]);
    }

    /// Notifies phones of words that stand in the conversation already, like the beginning of a reply.
    /// Nothing keeps that they were said. So say this only of what happens now, and never of what a
    /// log tells. A `kr` that can't do this yet does nothing.
    pub fn notify_only(&self, text: impl Into<String>, at: Millis) {
        if self.can_notify() {
            host::tell(Want::Notify { item: None, text: text.into(), at: Some(at) }, &[]);
        }
    }

    /// Whether this `kr` can notify phones.
    pub fn can_notify(&self) -> bool {
        HERE.with(|here| here.can(NOTIFY))
    }

    /// Puts what was said to the questions of an ask in place of its item: an item for each question
    /// with its answer, in the order asked.
    pub fn put_answers(&self, item: &str, ask: &str, said: Vec<(String, String)>) {
        for (number, (title, reply)) in said.into_iter().enumerate() {
            let item = if number == 0 { item.to_owned() } else { format!("{item}/{number}") };
            let (ask, detail) = (ask.to_owned(), String::new());
            self.put(item, What::Asked { ask, title, detail, reply: Some(reply) });
        }
    }

    fn put_item(&self, item: String, what: What, at: Option<u64>) {
        HERE.with(|here| here.known.borrow_mut().insert(item.clone()));
        host::tell(Want::Put { item, what, at, only_new: false }, &[]);
    }

    /// Whether the conversation has had an item with this id.
    pub fn has(&self, id: &str) -> bool {
        HERE.with(|here| here.known.borrow().contains(id))
    }

    /// The ids and texts of what the program wrote, for items whose id begins so.
    pub async fn written(&self, start: &str) -> Vec<(String, String)> {
        match host::ask(Want::Written { start: start.to_owned() }, &[]).await {
            Ok((Reply::Written { items }, _)) => items,
            _ => Vec::new(),
        }
    }

    /// "I am on it", the first thing to say for a Stop. True: it is ours, and `kr` presses nothing.
    /// False: that was too late, `kr` has pressed the key, and a second one could mean something
    /// else. So press none. Without this word a Stop that you drop is pressed by `kr`.
    pub async fn on_it(&self, person: u64) -> bool {
        HERE.with(|here| here.on_it.set(here.on_it.get().max(person)));
        host::yes(Want::Has { person }).await.unwrap_or(false)
    }

    // ---- The session on phones

    pub fn show(&self, show: Show) {
        host::show(show);
    }

    /// What it is about now. Everything that phones show outlives this instance: items, buttons, the
    /// line and the state. So after a restart say a state only for what is new since then. "Finished"
    /// once more for an old answer would ring on the phone once more.
    pub fn state(&self, state: SessionState) {
        self.show(Show { state: Some(state), ..Show::default() });
    }

    /// One line about what it does now.
    pub fn line(&self, line: impl Into<String>) {
        self.show(Show { line: Some(line.into()), ..Show::default() });
    }

    /// All its buttons.
    pub fn commands(&self, commands: Vec<PaletteCommand>) {
        self.show(Show { commands: Some(commands), ..Show::default() });
    }

    /// It works and takes more words, so both ways to send make sense.
    pub fn can_queue(&self, can_queue: bool) {
        self.show(Show { can_queue: Some(can_queue), ..Show::default() });
    }

    /// It takes attached files that a message doesn't name.
    pub fn takes_files(&self, takes: bool) {
        self.show(Show { takes_files: Some(takes), ..Show::default() });
    }

    /// What Conversation shows: messages, or a part of the screen.
    pub fn shows(&self, screen: Shown) {
        self.show(Show { screen: Some(screen), ..Show::default() });
    }

    /// It is ready for words. Until then `kr` keeps them.
    pub fn ready(&self, ready: bool) {
        self.show(Show { ready: Some(ready), ..Show::default() });
    }

    // ---- What the person can do after a restart of the computer

    /// The conversation is opened again when these words follow the command. The shell's plugin quotes
    /// each of them.
    pub fn goes_on(&self, name: &str, args: &[&str]) {
        self.goes_on_in(&self.folder(), name, args);
    }

    /// The same for one that isn't where the session is.
    pub fn goes_on_in(&self, folder: &str, name: &str, args: &[&str]) {
        let args = args.iter().map(|arg| (*arg).to_owned()).collect();
        let with = Reopens { folder: folder.into(), name: name.into(), args };
        host::tell(Want::Reopens { with: Some(with) }, &[]);
    }

    /// The person has begun a conversation without a message, which can't be opened again.
    pub fn nothing_to_open(&self) {
        host::tell(Want::Reopens { with: None }, &[]);
    }

    /// Starts the program again with a file, once it has left and the shell is back. False: `kr`
    /// can't do that here, so don't make it leave. After it the wish is the next instance's to
    /// answer, which has it in [`crate::Started::parcel`]. Dropping its [`crate::Done`] here says
    /// nothing then.
    pub async fn at_prompt(&self, with: AtPrompt) -> bool {
        let person = with.person;
        let can = host::done(Want::AtPrompt { with: Some(with) }, &[]).await.is_ok();
        if can {
            HERE.with(|here| here.handed_on.set(Some(person)));
        }
        can
    }

    /// It stays after all, and its wish is this instance's again.
    pub fn stays(&self) {
        HERE.with(|here| here.handed_on.set(None));
        host::tell(Want::AtPrompt { with: None }, &[]);
    }

    // ---- Messages that wait. `kr` owns them, so they outlive this plugin.

    /// Shows a message as one that waits its turn. Before the program gets it.
    pub fn queue(&self, id: &str, message: Message) {
        let new = Waits { item: id.into(), stands: Stands::Waits, message: message.clone() };
        HERE.with(|here| {
            here.known.borrow_mut().insert(id.to_owned());
            here.change(new, Want::Wait { item: id.to_owned(), message, at: None }).let_be();
        });
    }

    /// The program may have it from now on. Wait for this before the request that hands it over: true
    /// once that is kept, so that no later instance sends it a second time. False: it doesn't wait
    /// any more, or nobody could keep that, and then don't hand it over. Where its words are typed
    /// ([`Cx::type_if`]), `kr` does this by itself.
    pub async fn sending(&self, id: &str) -> bool {
        let Some((before, message)) = self.stands_so(id) else { return false };
        let new = |stands| Waits { item: id.to_owned(), stands, message: message.clone() };
        let (sent, old) = (new(Stands::Sent), new(before));
        let asked = HERE.with(|here| here.change(sent, Want::Sending { item: id.to_owned() }));
        // A task of its own: whoever gives up here doesn't take it back.
        let kept = crate::spawn(async move {
            let kept = matches!(asked.await, Ok((Reply::Yes, _)));
            if !kept {
                HERE.with(|here| here.back(old));
            }
            kept
        });
        kept.await.unwrap_or(false)
    }

    /// A stop holds this message back, and only a person sends it now.
    pub fn hold(&self, id: &str) {
        if let Some(message) = self.waiting(id) {
            let new = Waits { item: id.to_owned(), stands: Stands::Held, message };
            HERE.with(|here| here.change(new, Want::Hold { item: id.to_owned() }).let_be());
        }
    }

    /// It didn't get to the program after all, and nobody wants it any more. If a phone has seen its
    /// row, that says these words from now on.
    pub fn forget(&self, id: &str, text: impl Into<String>, bad: bool) {
        let (item, text) = (id.to_owned(), text.into());
        HERE.with(|here| here.gone(id, Want::Forget { item, text, bad }).let_be());
    }

    /// The program has taken this message. False if nothing is known of it, and then the program's
    /// own words go in.
    pub fn took(&self, id: &str) -> bool {
        HERE.with(|here| {
            let waits = here.waits(|waits| waits.iter().any(|one| one.item == id));
            if waits {
                here.gone(id, Want::Took { item: id.to_owned() }).let_be();
            }
            waits || here.known.borrow().contains(id)
        })
    }

    /// The message of this id, waiting, on its way or held back.
    pub fn waiting(&self, id: &str) -> Option<Message> {
        self.stands_so(id).map(|(_, message)| message)
    }

    pub fn is_held(&self, id: &str) -> bool {
        self.stands_so(id).is_some_and(|(stands, _)| stands == Stands::Held)
    }

    fn stands_so(&self, id: &str) -> Option<(Stands, Message)> {
        HERE.with(|here| {
            here.waits(|waits| {
                let one = waits.iter().find(|one| one.item == id)?;
                Some((one.stands, one.message.clone()))
            })
        })
    }

    /// All messages that wait, are on their way or are held back, in the order in which they came.
    pub fn all_waiting(&self) -> Vec<Waits> {
        HERE.with(|here| here.waits(<[Waits]>::to_vec))
    }

    /// Those that wait their turn in this conversation.
    pub fn queued(&self, conversation: &str) -> Vec<String> {
        let waits =
            |one: &&Waits| one.stands != Stands::Held && one.message.conversation == conversation;
        HERE.with(|here| {
            here.waits(|all| all.iter().filter(waits).map(|one| one.item.clone()).collect())
        })
    }

    /// Whether a stop can hold this message with all that it says and carries. `pictured`: it has a
    /// picture that only the program itself has.
    pub fn keeps(&self, conversation: &str, id: &str, pictured: bool) -> bool {
        self.stands_so(id).is_some_and(|(stands, message)| {
            stands != Stands::Held
                && message.conversation == conversation
                && (!pictured || !message.said.files.is_empty())
        })
    }

    /// "Send" on a held message: what to send, if it was written for this conversation. If not, it
    /// is held again.
    pub fn claim(&self, id: &str, conversation: &str) -> Result<Message, Did> {
        let Some(message) = self.waiting(id) else {
            return Err(no(Why::NothingThere, "That message isn't waiting any more."));
        };
        if message.conversation != conversation {
            self.hold(id);
            let why = "That message was written in another conversation, so it wasn't sent.";
            return Err(no(Why::NothingThere, why));
        }
        Ok(message)
    }

    // ---- Questions

    /// Asks the person. The id must never have been used for another question.
    ///
    /// The question shows on phones, and not in the conversation. Where it should stay there, put a
    /// [`crate::api::talk::What::Asked`] with the same id. When you read a log that was written before this instance
    /// began, read to its end first ([`crate::stream::Stream::lines_now`] gives nothing more then),
    /// and ask only what is still open there: the answer can stand further down.
    pub fn ask(&self, ask: Ask) -> AskTicket {
        AskTicket::new(ask)
    }

    /// What on the screen waits for a key, where nothing else says so. None: nothing does.
    pub fn card(&self, card: Option<Card>) {
        host::tell(Want::Card { card }, &[]);
    }

    // ---- The keyboard

    /// Takes the keyboard, so that nothing else types for this program until the guard is gone.
    /// None if it isn't free in this time.
    pub async fn keyboard(&self, within: Duration) -> Option<Keyboard> {
        let lock = HERE.with(|here| here.keyboard.clone());
        let end = crate::time::Instant::now() + within;
        let lock = crate::time::timeout_at(end, lock.lock_owned()).await.ok()?;
        let left = end.saturating_duration_since(crate::time::Instant::now()).as_millis();
        // Made before the answer: giving up while that is on its way lets go too.
        let mut keyboard = Keyboard { ours: true, _lock: lock };
        let wait = left.try_into().unwrap_or(u32::MAX);
        keyboard.ours = host::yes(Want::Keyboard { wait }).await.unwrap_or(false);
        keyboard.ours.then_some(keyboard)
    }

    /// Types these bytes for the program, if all that `how` asks for is so in that moment. It has to
    /// say what this is for (`on`) and what the screen shows (`only`, see [`View::only`]): without
    /// that nothing is ever typed.
    ///
    /// Words for a message ([`On::Message`]) are typed once. Before the first letter it is kept that
    /// the message is on its way, and that is taken back only if nothing was typed.
    pub async fn type_if(&self, bytes: &[u8], how: Type) -> Typed {
        let item = match &how.on {
            On::Message { item } if how.words => item.clone(),
            _ => return typed(host::ask(Want::Type(how), bytes).await),
        };
        let Some((stands, message)) = self.stands_so(&item) else {
            return Typed::No { why: Not::Late };
        };
        let new = |stands| Waits { item: item.clone(), stands, message: message.clone() };
        let asked = HERE.with(|here| here.typed(new(Stands::Sent), Want::Type(how), bytes));
        let typed = typed(asked.await);
        if matches!(typed, Typed::No { .. }) {
            HERE.with(|here| here.back(new(stands)));
        }
        typed
    }

    // ---- What is kept

    /// Keeps this for the next instance that follows the same process. Send it whenever something
    /// changed that reading again wouldn't bring back.
    pub fn save(&self, format: u32, state: &[u8]) {
        host::tell(Want::Save { format }, state);
    }

    /// The same before something that can't be taken back, such as the key that puts a draft aside:
    /// true once it is kept.
    pub async fn saved(&self, format: u32, state: &[u8]) -> bool {
        host::done(Want::Save { format }, state).await.is_ok()
    }

    /// Keeps a small value on this computer, for all instances of this plugin: a file in its own
    /// folder, see [`crate::fs::own`]. None forgets it.
    pub fn keep(&self, name: &str, value: Option<&str>) {
        let name = name.to_owned();
        match value {
            Some(value) => host::tell(Want::Write { name }, value.as_bytes()),
            None => host::tell(Want::Remove { name }, &[]),
        };
    }

    pub async fn kept(&self, name: &str) -> Option<String> {
        fs::read_to_string(&fs::own(name), 1 << 20).await.ok()
    }

    // ---- What `kr` finds out by itself

    /// `kr` puts cards for the web pages on this computer that the text names, and for the ports
    /// that the program listens on.
    pub fn links(&self, text: impl Into<String>) {
        host::tell(Want::Links { text: text.into() }, &[]);
    }

    /// `kr` puts cards for the files that a turn made. Done when it has looked at all of them.
    pub async fn made(&self, made: Made) {
        let _ = host::done(Want::Made(made), &[]).await;
    }

    /// The files of a turn that is read back, by what it did and when it was over. Nothing is put:
    /// their cards belong below that turn, and not at the end.
    pub async fn made_before(&self, made: Made, until: Millis) -> Vec<String> {
        match host::ask(Want::Made(Made { until: Some(until), ..made }), &[]).await {
            Ok((Reply::Files { files }, _)) => files.into_iter().map(|file| file.path).collect(),
            _ => Vec::new(),
        }
    }
}

/// The keyboard is ours for as long as this is kept.
#[derive(Debug)]
pub struct Keyboard {
    ours: bool,
    _lock: OwnedMutexGuard<()>,
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        if self.ours {
            host::tell(Want::LetGo, &[]);
        }
    }
}

fn typed(answer: Result<host::Answered, Failed>) -> Typed {
    match answer {
        Ok((Reply::Typed(typed), _)) => typed,
        // It surely didn't get to the keyboard.
        Err(Failed { error: Error::NotAllowed | Error::NotSent, .. }) => {
            Typed::No { why: Not::Never }
        }
        Err(Failed { error: Error::Gone, .. }) => Typed::No { why: Not::Gone },
        _ => Typed::Unknown,
    }
}

/// A file for an item or a message. `kr` fills in the rest.
pub fn file_ref(path: impl Into<String>) -> FileRef {
    FileRef { path: path.into(), ..FileRef::default() }
}

/// The answer to a person that something wasn't done, and why.
pub fn no(why: Why, text: impl Into<String>) -> Did {
    Did::No { why, text: text.into() }
}

// SPDX-License-Identifier: Apache-2.0

//! The handle on the session: what phones see of it, the messages that wait, the questions to the
//! person, and the keyboard. Every task may have one.

use crate::api::talk::{Ask, FileRef, PaletteCommand, SessionState, What, Why};
use crate::api::{
    self, AtPrompt, Card, Desk, Did, Made, Message, Phones, Process, Reopens, Reply, Show, Shown,
    Stands, Type, Typed, Waits, Want,
};
use crate::ask::AskTicket;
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

    /// The folder of the session.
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

    // ---- The session on phones

    pub fn show(&self, show: Show) {
        host::show(show);
    }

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

    /// The conversation is opened again when these words follow the command.
    pub fn goes_on(&self, name: &str, words: &str) {
        self.goes_on_in(&self.folder(), name, words);
    }

    /// The same for one that isn't where the session is.
    pub fn goes_on_in(&self, folder: &str, name: &str, words: &str) {
        let with = Reopens { folder: folder.into(), name: name.into(), words: words.into() };
        host::tell(Want::Reopens { with: Some(with) }, &[]);
    }

    /// The person has begun a conversation without a message, which can't be opened again.
    pub fn nothing_to_open(&self) {
        host::tell(Want::Reopens { with: None }, &[]);
    }

    /// Starts the program again with a file, once it has left and the shell is back.
    pub fn at_prompt(&self, at_prompt: AtPrompt) {
        host::tell(Want::AtPrompt(at_prompt), &[]);
    }

    // ---- Messages that wait. `kr` owns them, so they outlive this plugin.

    /// Shows a message as one that waits its turn. Before the program gets it.
    pub fn queue(&self, id: &str, message: Message) {
        let new = Waits { item: id.into(), stands: Stands::Waits, message: message.clone() };
        HERE.with(|here| {
            here.known.borrow_mut().insert(id.to_owned());
            here.change(new, Want::Wait { item: id.to_owned(), message });
        });
    }

    /// The program may have it from now on. What hands it over comes right behind this.
    pub fn sending(&self, id: &str) {
        self.stands(id, Stands::Sent, Want::Sending { item: id.to_owned() });
    }

    /// A stop holds this message back, and only a person sends it now.
    pub fn hold(&self, id: &str) {
        self.stands(id, Stands::Held, Want::Hold { item: id.to_owned() });
    }

    fn stands(&self, id: &str, stands: Stands, want: Want) {
        HERE.with(|here| {
            if let Some(message) = self.waiting(id) {
                here.change(Waits { item: id.to_owned(), stands, message }, want);
            }
        });
    }

    /// It didn't get to the program after all, and nobody wants it any more.
    pub fn forget(&self, id: &str) {
        HERE.with(|here| here.gone(id, Want::Forget { item: id.to_owned() }));
    }

    /// The program has taken this message. False if nothing is known of it, and then the program's
    /// own words go in.
    pub fn took(&self, id: &str) -> bool {
        HERE.with(|here| {
            let waits = here.waits(|waits| waits.iter().any(|one| one.item == id));
            if waits {
                here.gone(id, Want::Took { item: id.to_owned() });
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

    /// Types these bytes for the program, if all that `only` asks for is so in that moment.
    pub async fn type_if(&self, bytes: &[u8], only: Type) -> Typed {
        match host::ask(Want::Type(only), bytes).await {
            Ok((Reply::Typed(typed), _)) => typed,
            // It surely didn't get to the keyboard.
            Err(Failed { error: api::Error::NotAllowed | api::Error::NotSent, .. }) => {
                Typed::No { why: api::Not::Never }
            }
            Err(Failed { error: api::Error::Gone, .. }) => Typed::No { why: api::Not::Gone },
            _ => Typed::Unknown,
        }
    }

    /// Types these keys for the program. True once it has read all of them.
    pub async fn type_in(&self, bytes: &[u8]) -> bool {
        self.type_if(bytes, Type::default()).await == Typed::Read
    }

    // ---- What is kept

    /// Keeps this for the next instance that follows the same process. Send it whenever something
    /// changed that reading again wouldn't bring back.
    pub fn save(&self, format: u32, state: &[u8]) {
        host::tell(Want::Save { format }, state);
    }

    /// Keeps a small value for this plugin on this computer. None forgets it.
    pub fn keep(&self, name: &str, value: Option<String>) {
        host::tell(Want::Keep { name: name.to_owned(), value }, &[]);
    }

    pub async fn kept(&self, name: &str) -> Option<String> {
        match host::ask(Want::Kept { name: name.to_owned() }, &[]).await {
            Ok((Reply::Kept { value }, _)) => value,
            _ => None,
        }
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

    /// The file as a card or a message shows it.
    pub async fn reference(&self, path: &str) -> Option<FileRef> {
        match host::ask(Want::Reference { path: path.to_owned() }, &[]).await {
            Ok((Reply::Ref { file }, _)) => file,
            _ => None,
        }
    }

    /// The whole lines that an edit touches, before and after it. None if nobody can say.
    pub async fn whole_lines(
        &self,
        path: &str,
        old: &str,
        new: &str,
        every_place: bool,
    ) -> Option<(String, String)> {
        let (path, old, new) = (path.to_owned(), old.to_owned(), new.to_owned());
        match host::ask(Want::WholeLines { path, old, new, every_place }, &[]).await {
            Ok((Reply::Lines { lines }, _)) => lines,
            _ => None,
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

/// The answer to a person that something wasn't done, and why.
pub fn no(why: Why, text: impl Into<String>) -> Did {
    Did::No { why, text: text.into() }
}

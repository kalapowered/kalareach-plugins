// SPDX-License-Identifier: Apache-2.0

//! Opening a file that a person sent. GNU nano has it beside the one that is open. pico can't have a
//! second one: it is left, one question at a time, and the shell starts it again with the file. The
//! words that came with the file go to the new one. Nothing is typed ahead: what pico hadn't read, the
//! shell would.

use crate::screen::{Nano, Prompt};
use crate::{Here, did};
use kr_plugin::api::talk::{FileRef, Why};
use kr_plugin::api::{AtPrompt, Did, Typed, Wish};
use kr_plugin::time::{Duration, sleep_until};
use kr_plugin::{Event, Parcel, fs, no, select, text};
use serde::{Deserialize, Serialize};

/// How long a new pico has to show its file.
const OPENS: Duration = Duration::from_secs(10);
/// So long before the phone gives up, leaving pico has failed: it is to hear why.
const LAST: Duration = Duration::from_millis(300);
/// How long nano takes to ask something.
pub const ASKS: Duration = Duration::from_secs(2);
/// What a file has in its first bytes says whether it is text.
const START: u32 = 8192;
const FORMAT: u32 = 1;

const ONE_FILE: &str = "This nano can't open a second file.";
const NOT_OPENED: &str = "nano didn't open the file. Look at what it says.";
const NOT_THERE: &str = "nano didn't find the file. It may run on another computer.";
const NOT_KEPT: &str = "KalaReach couldn't save that. Try again.";
const STOPPED: &str = "It was stopped before the file was open.";

/// Words and a file that wait until the open file is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    file: String,
    words: String,
}

/// What the instance before this one kept.
pub fn kept(saved: &[u8]) -> Option<Held> {
    serde_json::from_slice(saved).ok()
}

/// Whether what nano asks for the name of goes into a buffer of its own. None: it asks in a language
/// that isn't known here.
fn in_new_buffer(asks: &str) -> Option<bool> {
    // The folder stands behind it, and can be called anything.
    let asks = asks.split(" [").next().unwrap_or_default();
    asks.starts_with("File to ").then(|| asks.contains("new buffer"))
}

/// The words without the name of the file, and without the space that kept the two apart.
pub fn without(words: String, file: &FileRef) -> String {
    let Some(name) = text::mention(&words, file) else { return words };
    let [before, after] = [format!("{name} "), format!(" {name}")];
    let found = [before, after, name].into_iter().find(|one| words.contains(one));
    let words = found.map_or(words.clone(), |found| words.replacen(&found, "", 1));
    if words.trim().is_empty() { String::new() } else { words }
}

/// Whether this title is the file's. A long one is cut off.
fn is_title(title: &str, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let part = title.trim_matches('.');
    !part.is_empty() && (title == name || name.starts_with(part) || name.ends_with(part))
}

/// The beginning of a text file. Any other would fill the screen with noise.
async fn starts_of(file: &FileRef) -> Result<Vec<u8>, Did> {
    match fs::read_part(&file.path, 0, START).await {
        Ok((_, start)) if !start.contains(&0) => Ok(start),
        Ok(_) => Err(no(Why::Unsupported, "nano can only open text files.")),
        Err(_) => Err(no(Why::NotNow, "The computer can't read that file.")),
    }
}

impl Here {
    /// Kept before a phone hears of it, so that a new `kr` neither loses it nor brings it back. False:
    /// it couldn't be kept, and all is as before.
    async fn holds(&self, held: Option<Held>) -> bool {
        let kept = serde_json::to_vec(&held).unwrap_or_default();
        let saved = self.cx.saved(FORMAT, &kept).await;
        if saved {
            self.held.send_replace(held);
        }
        saved
    }

    pub async fn forgets(&self) -> Did {
        if self.holds(None).await { Did::Done } else { no(Why::Other, NOT_KEPT) }
    }

    /// The open file has changes, and the message waits until the person says that they are saved.
    async fn waits_with(&self, held: Held) -> Did {
        match self.holds(Some(held)).await {
            true => no(Why::Held, "The open file has unsaved changes."),
            false => no(Why::NotNow, "Save the open file first."),
        }
    }

    /// GNU nano opens a file in a buffer of its own if it is told so, which M-F switches on and off
    /// for all files after it. What it asks says which of the two it is.
    pub async fn open_beside(&self, person: u64, file: &FileRef) -> Result<(), Did> {
        let ok = |typed: Typed| if typed == Typed::Read { Ok(()) } else { Err(did(typed)) };
        let start = starts_of(file).await?;
        let shows = !start.iter().all(|byte| byte.is_ascii_whitespace() || byte.is_ascii_digit());
        let before = self.reader.read(&self.cx.screen()).unwrap_or_default();
        ok(self.press(person, Prompt::Text, |_, _| Some(vec![0x12])).await)?;
        let asks = |nano: Nano| (nano.prompt == Prompt::Line).then_some(nano.status);
        // One that is restricted, or shows a file without changing it, doesn't ask.
        let Some(first) = self.sees(ASKS, asks).await else {
            return Err(no(Why::Unsupported, ONE_FILE));
        };
        if in_new_buffer(&first) != Some(true) {
            let switch =
                async || ok(self.press(person, Prompt::Line, |_, _| Some(b"\x1bf".to_vec())).await);
            let other = async |than: &str| {
                self.sees(ASKS, |nano| asks(nano).filter(|status| status != than)).await
            };
            switch().await?;
            // In every language it takes more words to say that the buffer is a new one.
            let right = |second: &str| match in_new_buffer(second) {
                Some(new) => new,
                None => second.chars().count() > first.chars().count(),
            };
            let ready = match other(&first).await {
                Some(second) if right(&second) => true,
                Some(second) => {
                    switch().await?;
                    other(&second).await.is_some_and(|third| third == first)
                }
                // It has only one, and would put the file into it.
                None => false,
            };
            if !ready {
                let _ = self.press(person, Prompt::Line, |_, _| Some(vec![0x03])).await;
                return Err(no(Why::Unsupported, ONE_FILE));
            }
        }
        let path = format!("{}\r", file.path);
        ok(self.type_at(person, Prompt::Line, true, |_, _| Some(path.clone().into())).await)?;
        // After an error the old one is still there, and the words aren't for that. A new one has no
        // changes yet.
        let is_new = |nano: &Nano| {
            let another = nano.title != before.title || nano.head != before.head;
            nano.prompt == Prompt::Text && another && !nano.modified
        };
        let there = |nano: Nano| (is_new(&nano) && (!shows || !nano.blank)).then_some(());
        if self.sees(ASKS, there).await.is_some() {
            return Ok(());
        }
        if !self.reader.read(&self.cx.screen()).is_some_and(|nano| is_new(&nano)) {
            return Err(no(Why::NotNow, NOT_OPENED));
        }
        // It began a new file of that name, which goes again.
        let _ = self.press(person, Prompt::Text, |nano, _| is_new(nano).then(|| vec![0x18])).await;
        Err(no(Why::NotNow, NOT_THERE))
    }

    /// Only for pico.
    pub async fn open_instead(
        &mut self,
        person: u64,
        nano: &Nano,
        words: String,
        files: Vec<FileRef>,
    ) -> Option<Did> {
        let [file] = &files[..] else {
            return Some(no(Why::Unsupported, "This nano opens one file at a time."));
        };
        if let Err(did) = starts_of(file).await {
            return Some(did);
        }
        let held = Held { file: file.path.clone(), words: without(words, file) };
        if !nano.modified {
            return self.starts_with(person, held, false).await;
        }
        if nano.title.is_empty() {
            return Some(no(Why::NotNow, "Save the open file under a name first."));
        }
        // Whether it can be started again is known before the person decides.
        if !self.cx.at_prompt(starts(person, &held)).await {
            return Some(no(Why::Unsupported, ONE_FILE));
        }
        self.cx.stays();
        Some(self.waits_with(held).await)
    }

    /// The button. Answered once the new pico has the file and the words: the phone keeps the message
    /// until then, so that a save that fails loses neither.
    pub async fn save_and_open(&mut self, person: u64) -> Option<Did> {
        let held = self.held.borrow().clone();
        let now = self.reader.read(&self.cx.screen());
        let asks_nothing = now.is_some_and(|nano| nano.prompt == Prompt::Text);
        match held.filter(|_| asks_nothing) {
            Some(held) => self.starts_with(person, held, true).await,
            None => Some(no(Why::NotNow, "That doesn't work in nano now.")),
        }
    }

    /// Leaves pico, to be started again with a file. `save`: the person chose to save what is open.
    /// None: it has left, and the next one answers.
    async fn starts_with(&mut self, person: u64, held: Held, save: bool) -> Option<Did> {
        if !self.cx.at_prompt(starts(person, &held)).await {
            return Some(no(Why::Unsupported, ONE_FILE));
        }
        let did = self.leaves(person, &held, save).await;
        if did.is_some() {
            // The person goes on in this one: nothing is to start by itself when they leave it.
            self.cx.stays();
        }
        did
    }

    async fn leaves(&mut self, person: u64, held: &Held, save: bool) -> Option<Did> {
        let typed = self.press(person, Prompt::Text, |_, _| Some(vec![0x18])).await;
        if typed != Typed::Read {
            return Some(did(typed));
        }
        let end = self.by.checked_sub(LAST).unwrap_or(self.by);
        let mut screens = self.cx.screens();
        // Each question is answered once, in its turn: one that comes again, after a save that failed,
        // is the person's own.
        let mut answered = Prompt::Text;
        loop {
            let now = self.reader.read(&screens.borrow_and_update());
            let now = now.map(|nano| (nano.prompt, nano.status)).unwrap_or_default();
            let answer: &[u8] = match (answered, now.0) {
                (Prompt::Text, Prompt::YesNo) if save => b"y",
                (Prompt::YesNo, Prompt::Name) => b"\r",
                // It has changes that its title didn't show. Ctrl+C takes the question back.
                (Prompt::Text, Prompt::YesNo) => {
                    let _ = self.press(person, Prompt::YesNo, |_, _| Some(vec![0x03])).await;
                    return Some(self.waits_with(held.clone()).await);
                }
                (Prompt::Name, Prompt::Text)
                    if now.1.starts_with("Cannot") || now.1.contains("rror") =>
                {
                    return Some(no(Why::NotNow, "nano couldn't save the file."));
                }
                _ => b"",
            };
            if !answer.is_empty() {
                let typed = self.press(person, now.0, |_, _| Some(answer.to_vec())).await;
                if typed != Typed::Read {
                    return Some(did(typed));
                }
                answered = now.0;
            }
            select! {
                _ = screens.changed() => {}
                event = self.events.next() => match event {
                    None | Some(Event::Ended) => {
                        self.over = true;
                        return None;
                    }
                    Some(Event::Person { wish: Wish::Stop, done, .. }) => {
                        // The host presses Ctrl+C, which takes back what pico asks.
                        done.send(Did::Plain);
                        return Some(no(Why::NotNow, STOPPED));
                    }
                    Some(Event::Person { wish: Wish::Run { button, .. }, done, .. })
                        if button == "forget" =>
                    {
                        // The message is gone, so nothing is to start for it.
                        done.send(self.forgets().await);
                        return Some(no(Why::NotNow, STOPPED));
                    }
                    Some(Event::Person { done, .. }) => {
                        let why = "nano is opening the file. Try again in a moment.";
                        done.send(no(Why::NotNow, why));
                    }
                    Some(_) => {}
                },
                () = sleep_until(end) => {
                    return Some(no(Why::NotNow, "nano hasn't opened the file yet."));
                }
            }
        }
    }

    /// The words that came with the file that this pico was started for.
    pub async fn arrives(&self, Parcel { text, id, done }: Parcel) {
        let Some(Held { file, words }) = kept(text.as_bytes()) else { return };
        // A Mac's nano starts with an empty "New Buffer": the file is there once its name is.
        let there = |nano: Nano| {
            (nano.prompt == Prompt::Text && is_title(&nano.title, &file)).then_some(())
        };
        let did = match self.sees(OPENS, there).await {
            Some(()) => self.types(id, &words).await,
            None => no(Why::NotNow, "nano hasn't opened the file yet."),
        };
        done.send(did);
    }
}

fn starts(person: u64, held: &Held) -> AtPrompt {
    let parcel = serde_json::to_string(held).unwrap_or_default();
    AtPrompt { file: Some(held.file.clone()), parcel, person }
}

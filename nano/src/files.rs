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
    let known = asks.starts_with("File to ");
    known.then(|| asks.contains("new buffer"))
}

impl Here {
    /// Kept before a phone hears of it, so that a new `kr` neither loses it nor brings it back.
    pub async fn holds(&self, held: Option<Held>) {
        let kept = serde_json::to_vec(&held).unwrap_or_default();
        self.cx.saved(FORMAT, &kept).await;
        self.held.send_replace(held);
    }

    /// GNU nano opens a file in a buffer of its own if it is told so, which M-F switches on and off
    /// for all files after it. What it asks says which of the two it is.
    pub async fn open_beside(&self, person: u64, file: &FileRef) -> Result<(), Did> {
        let ok = |typed: Typed| if typed == Typed::Read { Ok(()) } else { Err(did(typed)) };
        let before = self.reader.read(&self.cx.screen()).unwrap_or_default().title;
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
                    other(&second).await.is_some()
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
        // After an error the old one is still there, and the words aren't for that.
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let there = |nano: Nano| {
            let shows = nano.title != before || nano.title == name;
            (nano.prompt == Prompt::Text && shows).then_some(())
        };
        self.sees(ASKS, there).await.ok_or_else(|| no(Why::NotNow, NOT_OPENED))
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
        // pico shows any bytes as they are, so a picture would fill the screen with noise.
        match fs::read_part(&file.path, 0, START).await {
            Ok((_, start)) if !start.contains(&0) => {}
            Ok(_) => return Some(no(Why::Unsupported, "nano can only open text files.")),
            Err(_) => return Some(no(Why::NotNow, "The computer can't read that file.")),
        }
        // The name goes, with the space after it, and the words stay as they were written.
        let words = match text::mention(&words, file) {
            Some(name) if words.contains(&format!("{name} ")) => {
                words.replacen(&format!("{name} "), "", 1)
            }
            Some(name) => words.replacen(&name, "", 1),
            None => words,
        };
        let words = if words.trim().is_empty() { String::new() } else { words };
        let held = Held { file: file.path.clone(), words };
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
        self.holds(Some(held)).await;
        Some(has_changes())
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
                    self.holds(Some(held.clone())).await;
                    return Some(has_changes());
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
                        return Some(no(Why::NotNow, "It was stopped before the file was open."));
                    }
                    Some(Event::Person { wish: Wish::Run { button, .. }, done, .. })
                        if button == "forget" =>
                    {
                        self.holds(None).await;
                        done.send(Did::Done);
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
    pub async fn arrives(&self, Parcel { text: words, id, done }: Parcel) {
        // A Mac's nano starts with an empty "New Buffer": the file is there once its name is.
        let there =
            |nano: Nano| (nano.prompt == Prompt::Text && !nano.title.is_empty()).then_some(());
        let did = match self.sees(OPENS, there).await {
            Some(()) => self.types(id, &words).await,
            None => no(Why::NotNow, "nano hasn't opened the file yet."),
        };
        done.send(did);
    }
}

fn starts(person: u64, held: &Held) -> AtPrompt {
    AtPrompt { file: Some(held.file.clone()), parcel: held.words.clone(), person }
}

fn has_changes() -> Did {
    no(Why::Held, "The open file has unsaved changes.")
}

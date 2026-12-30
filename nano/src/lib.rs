// SPDX-License-Identifier: Apache-2.0

//! nano, and pico, which macOS calls nano. All that is known of it is what it draws.

mod buttons;
mod files;
mod moves;
/// Public for its recordings.
pub mod screen;

use files::Held;
use kr_plugin::api::talk::{FileRef, Why};
use kr_plugin::api::{Did, Not, On, Program, Role, Shown, Type, Typed, Wish};
use kr_plugin::sync::watch;
use kr_plugin::time::{Duration, Instant, timeout};
use kr_plugin::{Cx, Event, Events, Started, View, no, select, spawn, text};
use screen::{Nano, Prompt, Reader};
use std::rc::Rc;

kr_plugin::plugin!(manifest: "../nano.toml", start: start);

/// How often keys are tried again after the screen has changed under them, and how long the next
/// picture may take.
const TRIES: usize = 5;
const PICTURE: Duration = Duration::from_millis(300);

struct Here {
    cx: Cx,
    reader: Rc<Reader>,
    events: Events,
    /// The message whose file waits for the open one to be saved.
    held: watch::Sender<Option<Held>>,
    /// It draws in another program's process.
    drawn: bool,
    /// It runs on another computer, over ssh.
    away: bool,
    /// So long the phone waits for what is being done.
    by: Instant,
    /// The program has ended.
    over: bool,
}

async fn start(started: Started) {
    let Started { cx, events, start, saved, parcel } = started;
    let Role::Program(Program { drawn, away, .. }) = start.role else { return };
    let reader = Rc::new(Reader::new(!drawn));
    let (held, waits) = watch::channel(files::kept(&saved));
    cx.takes_files(!away);
    spawn(show(cx.clone(), Rc::clone(&reader), waits));
    let mut here = Here { cx, reader, events, held, drawn, away, by: Instant::now(), over: false };
    if let Some(parcel) = parcel {
        here.arrives(parcel).await;
    }
    while !here.over
        && let Some(event) = here.events.next().await
    {
        if let Event::Person { id, by, wish, done } = event {
            here.by = by;
            // None: the next nano has it.
            if let Some(did) = here.person(id, wish).await {
                done.send(did);
            }
        }
    }
}

/// Shows each picture, with the buttons for what nano asks in it.
async fn show(cx: Cx, reader: Rc<Reader>, mut held: watch::Receiver<Option<Held>>) {
    let (mut screens, mut last) = (cx.screens(), None);
    loop {
        let view = screens.borrow_and_update().clone();
        let waits = held.borrow_and_update().is_some();
        match reader.read(&view) {
            Some(nano) => {
                cx.shows(nano.shown(view.picture()));
                let buttons = buttons::of(&nano, waits);
                if last.as_ref() != Some(&buttons) {
                    cx.commands(buttons.clone());
                    last = Some(buttons);
                }
            }
            // It hasn't drawn yet, and what was there before it is no news. For one that is set up to
            // draw no title, the host doesn't wait long.
            None if last.is_none() => {}
            // Something else draws here now.
            None => cx.shows(Shown::Plain),
        }
        let more = select! {
            changed = screens.changed() => changed.is_ok(),
            changed = held.changed() => changed.is_ok(),
        };
        if !more {
            return;
        }
    }
}

impl Here {
    async fn person(&mut self, id: u64, wish: Wish) -> Option<Did> {
        if let Wish::Run { button, .. } = &wish
            && button == "forget"
        {
            // The message that waited with its file was deleted on a phone.
            return Some(self.forgets().await);
        }
        let view = self.cx.screen();
        let Some(nano) = self.reader.read(&view) else {
            // Something else draws in that program now, such as a shell, and this was for nano.
            let not_its = self.drawn && !matches!(wish, Wish::Stop);
            return Some(if not_its { something_else() } else { Did::Plain });
        };
        Some(match wish {
            Wish::Say { text, files, .. } => return self.says(id, &nano, text, files).await,
            Wish::Open { files } => return self.says(id, &nano, String::new(), files).await,
            Wish::Run { button, .. } if button == "save-open" => {
                return self.save_and_open(id).await;
            }
            // One that it showed before could answer what it asks now.
            Wish::Run { button, .. }
                if !buttons::of(&nano, false).iter().any(|now| now.id == button) =>
            {
                something_else()
            }
            Wish::Run { button, value } => {
                let value = value.unwrap_or_default();
                let keys = |nano: &Nano, view: &View| {
                    buttons::keys(&button, &value, nano, view.app_cursor())
                };
                did(self.press(id, nano.prompt, keys).await)
            }
            Wish::MoveTo { row, col, .. } if nano.prompt == Prompt::Text => {
                did(self.press(id, nano.prompt, |nano, view| moves::to(nano, view, row, col)).await)
            }
            Wish::MoveTo { .. } => no(Why::NotNow, "Answer nano or close its help first."),
            // To some of its questions the key for another page says yes.
            Wish::Scroll { .. } if !matches!(nano.prompt, Prompt::Text | Prompt::Help) => {
                no(Why::NotNow, "Answer nano first.")
            }
            Wish::Scroll { rows } => {
                let keys = |nano: &Nano, view: &View| Some(moves::scroll(nano, view, rows));
                did(self.press(id, nano.prompt, keys).await)
            }
            _ => Did::Plain,
        })
    }

    /// Words, and files to open beside the one that is open.
    async fn says(
        &mut self,
        person: u64,
        nano: &Nano,
        mut words: String,
        files: Vec<FileRef>,
    ) -> Option<Did> {
        if self.away && !files.is_empty() {
            return Some(no(
                Why::Unsupported,
                "This nano runs on another computer, without the file.",
            ));
        }
        Some(match nano.prompt {
            Prompt::Text if nano.pico && !files.is_empty() => {
                return self.open_instead(person, nano, words, files).await;
            }
            Prompt::Text => {
                for file in &files {
                    words = files::without(words, file);
                    if let Err(did) = self.open_beside(person, file).await {
                        return Some(did);
                    }
                }
                self.types(person, &words).await
            }
            Prompt::Help => no(Why::NotNow, "Close the help first."),
            // The shell would run the words.
            Prompt::Command => {
                no(Why::NotNow, "nano asks for a command to run. Type it in the terminal.")
            }
            _ if text::unnamed(&words, &files) => {
                no(Why::NotNow, "Answer nano first, then send the file.")
            }
            // The first letter would be the answer, and the rest something else.
            Prompt::YesNo => {
                let words = words.trim().to_lowercase();
                let key = match words.as_str() {
                    "yes" => "y",
                    "no" => "n",
                    key if key.chars().count() == 1 => key,
                    _ => {
                        return Some(no(
                            Why::NotNow,
                            "nano asks for yes or no. Answer that first.",
                        ));
                    }
                };
                did(self.press(person, Prompt::YesNo, |_, _| Some(key.into())).await)
            }
            prompt => {
                if prompt == Prompt::Name
                    && let Err(did) = self.clears_name(person).await
                {
                    return Some(did);
                }
                let words = text::with_files(&words, &files, |file| file.path.clone());
                // One line, and its Enter.
                let words = format!("{}\r", words.replace(['\n', '\r', '\t'], " "));
                did(self.type_at(person, prompt, true, |_, _| Some(words.clone().into())).await)
            }
        })
    }

    /// A new name takes the place of the one that is there. Of a long one nano shows only a part.
    async fn clears_name(&self, person: u64) -> Result<(), Did> {
        let name = |nano: Nano| (nano.prompt == Prompt::Name).then(|| nano.answer().to_owned());
        for _ in 0..TRIES {
            let Some(now) = self.reader.read(&self.cx.screen()).and_then(name) else { break };
            if now.is_empty() {
                return Ok(());
            }
            let keys = format!("\x05{}", "\x7f".repeat(now.chars().count()));
            let typed =
                self.press(person, Prompt::Name, |_, _| Some(keys.clone().into_bytes())).await;
            if typed != Typed::Read {
                return Err(did(typed));
            }
            self.sees(files::ASKS, |nano| name(nano).filter(|new| *new != now)).await;
        }
        Err(something_else())
    }

    /// Words for the text.
    async fn types(&self, person: u64, words: &str) -> Did {
        if words.is_empty() {
            return Did::Done;
        }
        did(self.type_at(person, Prompt::Text, true, |_, _| Some(words.into())).await)
    }

    /// Presses keys while nano waits for this.
    async fn press(
        &self,
        person: u64,
        at: Prompt,
        keys: impl Fn(&Nano, &View) -> Option<Vec<u8>>,
    ) -> Typed {
        self.type_at(person, at, false, keys).await
    }

    /// Types what is right for the screen as it is in that moment. Where that changes first, as when a
    /// message of nano goes away, it is looked at again.
    async fn type_at(
        &self,
        person: u64,
        at: Prompt,
        words: bool,
        what: impl Fn(&Nano, &View) -> Option<Vec<u8>>,
    ) -> Typed {
        let mut screens = self.cx.screens();
        let mut file = None;
        for _ in 0..TRIES {
            let view = screens.borrow_and_update().clone();
            let nano = self.reader.read(&view).filter(|nano| nano.prompt == at);
            let Some(nano) = nano else { break };
            // While nano draws its last rows, or tells something before it asks, the cursor isn't in the
            // text, and what is typed then may answer the question.
            if at == Prompt::Text && nano.cursor.is_none() {
                let _ = timeout(PICTURE, screens.changed()).await;
                continue;
            }
            // Not into another one of its files.
            if *file.get_or_insert_with(|| nano.title.clone()) != nano.title {
                break;
            }
            let Some(bytes) = what(&nano, &view) else { break };
            let on = On::Person { person };
            let how = Type { on, words, only: nano.only(&view), ..Type::default() };
            match self.cx.type_if(&bytes, how).await {
                Typed::No { why: Not::Screen } => {}
                typed => return typed,
            }
            let _ = timeout(PICTURE, screens.changed()).await;
        }
        Typed::No { why: Not::Screen }
    }

    /// Waits until the screen reads so. None: it didn't within this time.
    async fn sees<T>(&self, within: Duration, is: impl Fn(Nano) -> Option<T>) -> Option<T> {
        let mut screens = self.cx.screens();
        let seen = async {
            loop {
                let view = screens.borrow_and_update().clone();
                if let Some(seen) = self.reader.read(&view).and_then(&is) {
                    return Some(seen);
                }
                screens.changed().await.ok()?;
            }
        };
        timeout(within, seen).await.ok().flatten()
    }
}

/// What a person hears of keys and words that were typed for them.
fn did(typed: Typed) -> Did {
    match typed {
        Typed::Read => Did::Done,
        Typed::Part { .. } | Typed::Unknown => {
            Did::Unsure { text: "nano may have only a part of that. Look at its text.".to_owned() }
        }
        Typed::No { why: Not::Gone } => no(Why::Gone, "nano isn't there any more."),
        Typed::No { .. } => something_else(),
    }
}

fn something_else() -> Did {
    no(Why::NotNow, "nano showed something else, so nothing was typed.")
}

// SPDX-License-Identifier: Apache-2.0

//! The questions that no hook reports and that a phone can answer: whether to trust a folder, which
//! Claude Code asks before it starts, whether auto mode is to be the default, and what to do at a
//! limit. The keys go to the dialog while it is in front.

use crate::follow::Follow;
use crate::held::Follower;
use crate::screen::{self, AUTO, TRUST_ALL, YesNo};
use crate::shown::{PICTURE, Screen, Turn};
use crate::{limit, say};
use kr_plugin::api::Typed;
use kr_plugin::api::talk::{Answer, Ask, AskWhat, Choice, Question, What};
use kr_plugin::sync::oneshot;
use kr_plugin::time::{Duration, Instant, sleep};
use kr_plugin::{AskTicket, Cx, path, select, spawn};

/// This much of an answer tells it from the other one.
const START: usize = 10;
/// How long the screen may take to follow an arrow key.
pub const FOLLOWS: Duration = Duration::from_secs(3);
/// How long a dialog may take to close after Enter. A busy computer needs its time, and the phone
/// hears nothing better meanwhile: it gives up after 14 s.
pub const CLOSES: Duration = Duration::from_secs(8);

impl Follow {
    /// Puts the question on the phone and in the conversation. Sending on the returned end says that
    /// it was answered at the terminal.
    pub fn ask_yes_no(&self, asks: &'static YesNo, id: String) -> oneshot::Sender<()> {
        let rows = self.screen.rows();
        let (title, beside) = if *asks == AUTO {
            let title = "Make auto mode your default permission mode?".to_owned();
            (title, screen::auto_facts(&rows))
        } else {
            let whole = screen::repository(&rows).filter(|_| *asks == TRUST_ALL);
            let whole = whole.map(|path| format!("the repository {path}"));
            let place = whole.unwrap_or_else(|| self.named(self.process.folder.as_deref()));
            (format!("Do you trust the files in {place}?"), screen::trust_facts(&rows))
        };
        self.ask_to_pick(Picks::YesNo(asks), id, title, &beside)
    }

    /// `beside`: what only the question itself says, and not its row in the conversation.
    pub fn ask_to_pick(
        &self,
        picks: Picks,
        id: String,
        title: String,
        beside: &str,
    ) -> oneshot::Sender<()> {
        let item = format!("ask:{id}");
        let (cx, detail) = (self.cx.clone(), String::new());
        let line = What::Asked { ask: id.clone(), title: title.clone(), detail, reply: None };
        cx.put(item.clone(), line);
        let what = question(format!("{title}{beside}"), &picks);
        let ask = Ask { id: id.clone(), name: None, folder: None, what, files: None, hook: None };
        let ticket = cx.ask(ask);
        let (settle, settled) = oneshot::channel();
        let asked = Asked { id, item, title };
        spawn(wait(cx, self.screen.clone(), picks, ticket, settled, asked));
        settle
    }

    /// It was answered at the terminal while nobody here saw it.
    pub fn answered_away(&self, id: String, title: String) {
        let (detail, reply) = (String::new(), Some("Answered in Terminal".to_owned()));
        self.cx.put(format!("ask:{id}"), What::Asked { ask: id, title, detail, reply });
    }

    fn named(&self, folder: Option<&str>) -> String {
        match folder {
            Some(folder) if path::here().below(folder, &self.home) == Some("") => {
                "your home folder".to_owned()
            }
            Some(folder) => folder.to_owned(),
            None => "this folder".to_owned(),
        }
    }
}

struct Asked {
    id: String,
    item: String,
    title: String,
}

/// What there is to pick on the screen.
pub enum Picks {
    YesNo(&'static YesNo),
    /// All rows of the menu at a limit, also those that a phone doesn't get, and how often somebody
    /// had typed at the desk before it came up.
    Limit(Vec<String>, Follower, u64),
}

impl Picks {
    fn choices(&self) -> Vec<Choice> {
        let choice = |id: &str, name: &str| Choice {
            id: id.to_owned(),
            name: name.to_owned(),
            detail: String::new(),
        };
        match self {
            Picks::YesNo(asks) => vec![choice("yes", asks.yes), choice("no", asks.no)],
            Picks::Limit(rows, ..) => limit::choices(rows),
        }
    }

    /// The words of the choice that the answer is, as they stand on the screen.
    fn wanted(&self, answer: &Answer) -> Option<String> {
        let id = match answer {
            Answer::Allow { .. } => return None,
            Answer::Deny { .. } => match self {
                Picks::YesNo(_) => "no",
                Picks::Limit(rows, ..) => return limit::stops(rows),
            },
            Answer::Replies { replies } => replies.first()?.choices.first()?,
        };
        let choice = self.choices().into_iter().find(|choice| choice.id == id)?;
        Some(match self {
            Picks::YesNo(_) => choice.name,
            // The whole row, of which a button shows only the start.
            Picks::Limit(..) => choice.id,
        })
    }

    async fn choose(&self, screen: &Turn, words: &str) -> Chosen {
        match self {
            Picks::YesNo(asks) => choose(screen, asks, words == asks.yes).await,
            Picks::Limit(rows, me, desk) => limit::choose(screen, rows, words, (me, *desk)).await,
        }
    }
}

fn question(text: String, picks: &Picks) -> AskWhat {
    let question = Question {
        id: "yes-no".to_owned(),
        text,
        choices: picks.choices(),
        many: false,
        free: false,
        secret: false,
    };
    AskWhat::Question { questions: vec![question] }
}

async fn wait(
    cx: Cx,
    screen: Screen,
    picks: Picks,
    mut ticket: AskTicket,
    // Kept to the end: once it is gone, the watcher knows that this question is over.
    mut settled: oneshot::Receiver<()>,
    asked: Asked,
) {
    let Asked { id, item, title } = asked;
    let reply = select! {
        biased;
        _ = &mut settled => None,
        reply = ticket.reply() => reply,
    };
    let said = match reply {
        None => {
            ticket.answered_here("Answered in Terminal");
            "Answered in Terminal".to_owned()
        }
        Some(reply) => {
            let turn = screen.turn(reply.on()).await;
            let words = picks.wanted(&reply.answer);
            let chosen = match (&words, turn) {
                (Some(words), Some(screen)) => picks.choose(&screen, words).await,
                _ => Chosen::Not,
            };
            let words = words.unwrap_or_default();
            match chosen {
                Chosen::Taken => {
                    reply.taken();
                    words
                }
                Chosen::Unsure => {
                    reply.unsure();
                    format!("{words}, but it may not have arrived")
                }
                Chosen::Not => {
                    reply.refused("That didn't work. Answer it in Terminal.");
                    "Not answered".to_owned()
                }
            }
        }
    };
    cx.put(item, What::Asked { ask: id, title, detail: String::new(), reply: Some(said) });
}

/// What became of an answer at the dialog.
pub enum Chosen {
    Taken,
    /// Enter was given to Claude Code, and nobody knows whether it took it.
    Unsure,
    /// Enter was never pressed.
    Not,
}

/// Moves the cursor to the answer and presses Enter. It presses Enter only while the dialog is in
/// front and the cursor is seen on that answer. A later Claude Code that draws it otherwise is left
/// to the person.
async fn choose(screen: &Turn, asks: &'static YesNo, yes: bool) -> Chosen {
    let words = say::packed(if yes { asks.yes } else { asks.no });
    let arrow: &[u8] = if yes == asks.yes_first { b"\x1b[A" } else { b"\x1b[B" };
    let on = |rows: &[String]| screen::dialog(rows).is_some_and(|one| one.asks == Some(asks));
    // Both from one look. A narrow terminal breaks an answer, and shows its start beside the
    // cursor.
    let cursor = |rows: &[String]| screen::cursor(rows).filter(|_| on(rows));
    for _ in 0..3 {
        let Some(at) = cursor(&screen.rows()) else { return Chosen::Not };
        let start = at.trim_start_matches('❯');
        let same = |rows: &[String]| cursor(rows).as_ref() == Some(&at);
        if at.contains(&words) || start.chars().count() >= START && words.starts_with(start) {
            return match screen.press_told(b"\r", same).await {
                Typed::No { .. } => Chosen::Not,
                // "No" ends Claude Code, and its screen then stays as it was.
                Typed::Read
                    if until(CLOSES, || !on(&screen.rows()) || screen.ended.get()).await =>
                {
                    Chosen::Taken
                }
                Typed::Read | Typed::Part { .. } | Typed::Unknown => Chosen::Unsure,
            };
        }
        if screen.press_on(arrow, same).await.is_err() {
            return Chosen::Not;
        }
        until(FOLLOWS, || cursor(&screen.rows()).is_some_and(|now| now != at)).await;
    }
    Chosen::Not
}

pub async fn until(most: Duration, done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + most;
    while !done() {
        if Instant::now() > end {
            return false;
        }
        sleep(PICTURE).await;
    }
    true
}

// SPDX-License-Identifier: Apache-2.0

//! The plugin for `todo`. Its log is the conversation, what it asks in the terminal is a question on
//! the phone too, and a button offers what is on the list to tick it off.

use kr_plugin::api::talk::{Answer, Ask, AskWhat, Question, Ran, Said, SessionState, What, Why};
use kr_plugin::api::{Did, Not, On, Only, Shown, Type, Typed, Wish};
use kr_plugin::buttons::{choice, pick};
use kr_plugin::fs::{Batch, Follow};
use kr_plugin::{AskTicket, Cx, Event, Reply, Started, no, now, path, select};
use serde::Deserialize;

kr_plugin::plugin!(manifest: "../todo.toml", start: start);

/// A line of the log. "Added milk" is what it `did`, and the whole list comes after that.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Line {
    Typed { text: String },
    Answer { text: String },
    Did { text: String },
    List { items: Vec<String> },
    Question { text: String },
    Answered { yes: bool },
}

/// One `todo`, as far as its log was read.
struct Todo {
    cx: Cx,
    list: Vec<String>,
    /// What it asks now: the id of that line, and the question.
    asks: Option<(String, String)>,
    /// The same on the phones.
    ticket: Option<AskTicket>,
}

async fn start(started: Started) {
    let Started { cx, mut events, start, .. } = started;
    cx.shows(Shown::Messages);
    let Some(folder) = start.host.config.get("TODO_HOME") else { return };
    let log = path::here().join(folder, &format!("{}.jsonl", cx.process().pid));
    let Ok(mut log) = Follow::new(log).open().await else { return };
    let mut todo = Todo { cx, list: Vec::new(), asks: None, ticket: None };
    // First all that is there, in one go: a question in it may have its answer further on.
    todo.read(&log.now().await.unwrap_or_default());
    loop {
        select! {
            Ok(Some(new)) = log.next() => todo.read(&[new]),
            Some(reply) = answer(&mut todo.ticket) => todo.pass_on(reply).await,
            event = events.next() => match event {
                // "Tick off", with one of its choices.
                Some(Event::Person { id, wish: Wish::Run { value: Some(item), .. }, done, .. }) => {
                    done.send(todo.tick_off(id, &item).await);
                }
                Some(Event::Person { done, .. }) => done.send(Did::Plain),
                Some(Event::Ended) | None => break,
                Some(_) => {}
            },
        }
    }
    // There are some seconds left for what it wrote just before its end.
    todo.read(&log.now().await.unwrap_or_default());
}

/// Waits for the answer from a phone, if anything is asked there.
async fn answer(ticket: &mut Option<AskTicket>) -> Option<Reply> {
    match ticket {
        Some(ticket) => ticket.reply().await,
        None => std::future::pending().await,
    }
}

impl Todo {
    /// Takes in new lines of the log, and shows how it stands after the last of them.
    fn read(&mut self, new: &[Batch]) {
        for (place, line) in new.iter().flat_map(Batch::lines) {
            let Ok(line) = serde_json::from_slice(line) else { continue };
            // The same after a restart, and never used again: a question's id has to be so.
            let process = self.cx.process();
            let id = format!("todo-{}-{}-{place}", process.pid, process.started);
            let is_new = !self.cx.has(&id);
            match line {
                Line::Typed { text } if is_new => {
                    self.cx.put(id, What::Said(Said { text, files: Vec::new() }));
                    self.cx.state(SessionState::Working { since: now() });
                }
                Line::Answer { text } if is_new => {
                    self.cx.put(id, What::Wrote { text, writing: false });
                    self.cx.state(SessionState::Finished { at: now(), failed: false });
                }
                Line::Did { text } if is_new => {
                    let icon = "edit".to_owned();
                    self.cx.put(id, What::Ran(Ran { title: text, icon, ..Ran::default() }));
                }
                Line::Typed { .. } | Line::Answer { .. } | Line::Did { .. } => {}
                Line::List { items } => self.list = items,
                Line::Question { text } => {
                    self.put_question(&id, &text, None);
                    self.asks = Some((id, text));
                }
                Line::Answered { yes } => {
                    let reply = if yes { "Yes" } else { "No" };
                    if let Some((id, text)) = self.asks.take() {
                        self.put_question(&id, &text, Some(reply));
                    }
                    // Somebody answered in the terminal, unless the phone has it from us already.
                    self.ticket.take().into_iter().for_each(|ticket| ticket.answered_here(reply));
                }
            }
        }
        if let (Some((id, text)), None) = (&self.asks, &self.ticket) {
            self.ticket = Some(self.cx.ask(yes_or_no(id, text)));
        }
        let choices: Vec<_> = self.list.iter().map(|item| choice(item)).collect();
        let button = (!choices.is_empty()).then(|| pick("done", "Tick off", "done", "", choices));
        self.cx.commands(button.into_iter().collect());
    }

    /// The question as it stands in the conversation, with the answer once there is one.
    fn put_question(&self, id: &str, title: &str, reply: Option<&str>) {
        let (ask, title, reply) = (id.to_owned(), title.to_owned(), reply.map(str::to_owned));
        self.cx.put(id, What::Asked { ask, title, detail: String::new(), reply });
    }

    async fn tick_off(&self, person: u64, item: &str) -> Did {
        if !self.list.iter().any(|one| one == item) {
            return no(Why::NothingThere, "That isn't on the list any more.");
        }
        match self.type_at("todo>", &format!("done {item}\r"), On::Person { person }).await {
            Typed::Read => Did::Done,
            Typed::No { .. } => no(Why::NotNow, "The list isn't at its prompt."),
            _ => Did::Unsure { text: "Look at the terminal: that may have arrived.".to_owned() },
        }
    }

    /// Types the answer from a phone where `todo` asks.
    async fn pass_on(&self, reply: Reply) {
        let Some((_, text)) = &self.asks else { return };
        let chosen = |choice| match &reply.answer {
            Answer::Replies { replies } => replies.iter().any(|reply| reply.choices == [choice]),
            _ => false,
        };
        let keys = if chosen("Yes") { "y\r" } else { "n\r" };
        match self.type_at(&format!("{text} [y/N]"), keys, reply.on()).await {
            Typed::Read => reply.taken(),
            Typed::No { .. } => reply.refused("The terminal doesn't ask that any more."),
            _ => reply.unsure(),
        }
    }

    /// Types this if the cursor stands in a row that reads so, and nothing was printed since.
    async fn type_at(&self, row: &str, keys: &str, on: On) -> Typed {
        let screen = self.cx.screen();
        let (at, _) = screen.cursor();
        if screen.row(at) != row {
            return Typed::No { why: Not::Screen };
        }
        let only = Only { printed: Some(screen.offset()), ..screen.only([at]) };
        self.cx.type_if(keys.as_bytes(), Type { on, only, ..Type::default() }).await
    }
}

fn yes_or_no(id: &str, text: &str) -> Ask {
    let question = Question {
        id: "delete".to_owned(),
        text: text.to_owned(),
        choices: vec![choice("Yes"), choice("No")],
        many: false,
        free: false,
        secret: false,
    };
    let what = AskWhat::Question { questions: vec![question] };
    Ask { id: id.to_owned(), name: None, folder: None, what, files: None, hook: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::api::talk::QuestionReply;
    use kr_plugin::api::{Over, Taken};
    use kr_plugin::testing::{Kr, program};
    use kr_plugin::time::Duration;

    const ASKS: &str = r#"{"kind":"typed","text":"clear"}
{"kind":"question","text":"Delete all 2?"}
"#;
    const DELETED: &str = r#"{"kind":"answered","yes":true}
{"kind":"did","text":"Deleted all"}
{"kind":"list","items":[]}
{"kind":"answer","text":"The list is empty."}
"#;

    /// A session with a `todo` in it, whose log and screen are these.
    fn todo(log: &str, screen: &str) -> Kr {
        let kr = Kr::new(plugin(), program("todo")).config("TODO_HOME", "/home/me/.todo");
        let mut kr = kr.start();
        writes(&mut kr, log);
        kr.draw(screen);
        let last = screen.lines().last().unwrap_or_default();
        let cursor = (screen.lines().count() as u16 - 1, last.len() as u16 + 1);
        kr.change(|screen| screen.cursor = cursor);
        kr
    }

    fn writes(kr: &mut Kr, lines: &str) {
        kr.append(&format!("/home/me/.todo/{}.jsonl", program("todo").process.pid), lines);
    }

    fn conversation(kr: &Kr) -> Vec<String> {
        let row = |(_, what): &(String, What)| match what {
            What::Said(said) => format!("> {}", said.text),
            What::Wrote { text, .. } => text.clone(),
            What::Asked { title, reply, .. } => format!("{title} {reply:?}"),
            What::Ran(ran) => format!("[{}] {}", ran.icon, ran.title),
            _ => String::new(),
        };
        kr.items.iter().map(row).collect()
    }

    #[test]
    fn a_phone_answers() {
        let mut kr = todo(ASKS, "todo> clear\nDelete all 2? [y/N]");
        // Another one takes over, asks the same and doesn't ask twice.
        kr.restart();
        kr.pass(Duration::from_secs(20));
        assert_eq!(kr.asks.len(), 1);
        let ask = kr.asks[0].id.clone();
        let choices = vec!["Yes".to_owned()];
        let reply = QuestionReply { question: "delete".to_owned(), choices, text: None };
        kr.answer(&ask, Answer::Replies { replies: vec![reply] });
        assert_eq!(kr.all_typed(), "y\r");
        assert!(matches!(&kr.answered[..], [(of, Taken::Taken)] if *of == ask));
        writes(&mut kr, DELETED);
        let end = ["Delete all 2? Some(\"Yes\")", "[edit] Deleted all", "The list is empty."];
        assert_eq!(conversation(&kr)[1..], end);
        assert!(kr.asks.is_empty());
    }

    #[test]
    fn the_terminal_answers() {
        let mut kr = todo(ASKS, "todo> clear\nDelete all 2? [y/N]");
        writes(&mut kr, DELETED);
        let [(_, Over::Here { reply })] = &kr.unasked[..] else { panic!("still asked") };
        assert_eq!((reply.as_str(), kr.all_typed().as_str()), ("Yes", ""));
        // Another one takes over, and nothing is news to it.
        let finished = kr.shows.state;
        kr.pass(Duration::from_secs(60));
        kr.restart();
        assert!(kr.asks.is_empty());
        assert_eq!((kr.items.len(), kr.shows.state), (4, finished));
    }

    #[test]
    fn the_button_ticks_off_what_is_on_the_list() {
        let log = "{\"kind\":\"list\",\"items\":[\"milk\",\"eggs\"]}\n";
        let mut kr = todo(log, "todo>");
        let tap = kr.run("done", Some("eggs"));
        assert!(matches!(kr.did(tap), Some(Did::Done)));
        let tap = kr.run("done", Some("tea"));
        assert!(matches!(kr.did(tap), Some(Did::No { why: Why::NothingThere, .. })));
        kr.draw("todo> add te");
        let tap = kr.run("done", Some("milk"));
        assert!(matches!(kr.did(tap), Some(Did::No { why: Why::NotNow, .. })));
        assert_eq!(kr.all_typed(), "done eggs\r");
    }
}

// SPDX-License-Identifier: Apache-2.0

//! The plugin for `parrot`: its log is the conversation, and one button says hello.

use kr_plugin::api::talk::{Said, SessionState, What, Why};
use kr_plugin::api::{Did, On, Shown, Type, Typed, Wish};
use kr_plugin::fs::{Batch, Follow};
use kr_plugin::{Cx, Event, Started, buttons::button, no, now, path, select};

kr_plugin::plugin!(manifest: "../parrot.toml", start: start);

/// Runs once for each parrot, from when it is started until it ends.
async fn start(started: Started) {
    let Started { cx, mut events, start, .. } = started;
    cx.shows(Shown::Messages);
    cx.commands(vec![button("hello", "Say hello", "", "")]);
    let log = format!(".parrot/{}.log", cx.process().pid);
    let log = path::here().join(&start.host.home, &log);
    let Ok(mut log) = Follow::new(log).open().await else { return };
    loop {
        select! {
            Ok(Some(new)) = log.next() => read(&cx, &new),
            event = events.next() => match event {
                Some(Event::Person { id, wish: Wish::Run { .. }, done, .. }) => {
                    let _ = done.send(hello(&cx, id).await);
                }
                // Words and all else: `kr` types them, as it does for any program.
                Some(Event::Person { done, .. }) => drop(done.send(Did::Plain)),
                Some(Event::Ended) | None => return,
                Some(_) => {}
            },
        }
    }
}

/// Puts new lines of the log into the conversation. The id of a line is its place in the log, so
/// that one that is read again after a restart isn't there twice.
fn read(cx: &Cx, new: &Batch) {
    for (place, line) in new.lines() {
        let id = format!("{}-{place}", cx.process().pid);
        let line = String::from_utf8_lossy(line);
        if let Some(text) = line.strip_prefix("you: ") {
            cx.put(id, What::Said(Said { text: text.to_owned(), files: Vec::new() }));
            cx.state(SessionState::Working { since: now() });
        } else if let Some(text) = line.strip_prefix("parrot: ") {
            cx.put(id, What::Wrote { text: text.to_owned(), writing: false });
            // The phone rings for this, if nobody is looking.
            cx.state(SessionState::Finished { at: now(), failed: false });
        }
    }
}

/// Types "hello" at an empty prompt, and nowhere else.
async fn hello(cx: &Cx, person: u64) -> Did {
    let screen = cx.screen();
    let (prompt, _) = screen.cursor();
    if screen.row(prompt) != ">" {
        return no(Why::NotNow, "The parrot is still busy.");
    }
    // What it is for, and what the screen has to show in the moment in which it is typed.
    let (on, only) = (On::Person { person }, screen.only([prompt]));
    match cx.type_if(b"hello\r", Type { on, only, ..Type::default() }).await {
        Typed::Read => Did::Done,
        Typed::No { .. } => no(Why::NotNow, "The parrot is still busy."),
        _ => Did::Unsure { text: "Look at the terminal: that may have arrived.".to_owned() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kr_plugin::testing::{Kr, program};

    /// A session with a parrot in it, which waits at its prompt.
    fn parrot() -> Kr {
        let mut kr = Kr::new(plugin(), program("parrot")).start();
        kr.draw(">");
        kr
    }

    #[test]
    fn the_log_is_the_conversation() {
        let mut kr = parrot();
        let log = format!("/home/me/.parrot/{}.log", program("parrot").process.pid);
        kr.append(&log, "you: good morning\n");
        assert!(matches!(kr.shows.state, Some(SessionState::Working { .. })));
        kr.append(&log, "parrot: good morning!\n");
        assert!(matches!(&kr.items[1].1, What::Wrote { text, .. } if text == "good morning!"));
        assert!(matches!(kr.shows.state, Some(SessionState::Finished { .. })));
    }

    #[test]
    fn the_button_types_only_at_the_prompt() {
        let mut kr = parrot();
        let tap = kr.run("hello", None);
        assert!(matches!(kr.did(tap), Some(Did::Done)));
        kr.draw("> hello");
        let tap = kr.run("hello", None);
        assert!(matches!(kr.did(tap), Some(Did::No { .. })));
        assert_eq!(kr.all_typed(), "hello\r");
    }
}

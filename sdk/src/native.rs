// SPDX-License-Identifier: Apache-2.0

//! A plugin that is linked in and not a module. It speaks the same messages, so whoever runs it needs
//! no second way: `kr` itself while a program's code moves out of it, and the tests of `kr`. What
//! people run is always the module.

use crate::log::{LINES, Level};
use crate::plugin::Plugin;
use crate::{clock, host, instance, runtime};
use std::marker::PhantomData;

/// One instance. It lives on the thread that made it, and a thread has one at a time.
pub struct Native {
    plugin: Plugin,
    here: PhantomData<*const ()>,
}

impl Native {
    /// With the clock of the computer.
    pub fn new(plugin: Plugin) -> Native {
        clear();
        clock::set(None);
        LINES.set(Some(Vec::new()));
        Native { plugin, here: PhantomData }
    }

    /// With the clock of a test, which goes on only as [`crate::testing::advance`] says.
    pub(crate) fn in_a_test(plugin: Plugin) -> Native {
        crate::testing::begin();
        Native { plugin, here: PhantomData }
    }

    /// The first message, and the requests that come of it, in order.
    pub fn start(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        self.plugin.start(message);
        host::take_sent()
    }

    /// Every later one.
    pub fn handle(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        self.plugin.handle(message);
        host::take_sent()
    }

    /// The lines for the log since the last look.
    pub fn logged(&mut self) -> Vec<(Level, String)> {
        LINES.with_borrow_mut(|lines| lines.as_mut().map(std::mem::take)).unwrap_or_default()
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        clear();
    }
}

/// A question to a plugin that is linked in, as the module answers it.
pub fn call(plugin: &Plugin, message: &[u8]) -> Vec<u8> {
    plugin.call(message)
}

/// Nothing of an earlier instance or test is left on this thread.
pub(crate) fn clear() {
    // The tasks first: as they go they give up what they asked for.
    runtime::clear();
    instance::clear();
    host::clear();
    LINES.set(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::talk::{Ask, AskWhat};
    use crate::api::{Error, Event, Host, Os, Reply, Role, Start, pack};
    use crate::{Started, begin, no_calls, spawn};
    use serde_json::json;

    fn starts(start: fn(Started)) -> Native {
        let host = Host {
            os: Os::Linux,
            version: String::new(),
            root: String::new(),
            program: String::new(),
            home: String::new(),
            uploads: String::new(),
            own: String::new(),
            config: Default::default(),
            off: false,
        };
        let role = Role::Program(crate::testing::program("small"));
        let start_with = pack(&Start { host, role, can: Vec::new() }, &[]).unwrap();
        let mut native = Native::new(Plugin { manifest: "", start, call: no_calls });
        native.start(&start_with);
        native
    }

    #[test]
    fn whoever_runs_it_gets_its_lines() {
        let mut native = starts(|_| begin(async { crate::warning!("no {}", "book") }));
        assert_eq!(native.logged(), [(Level::Warn, "no book".to_owned())]);
        assert!(native.logged().is_empty());
    }

    /// `kr` can be older than the plugin, or newer.
    #[test]
    fn a_question_that_gets_no_answer_that_it_knows_is_over() {
        let mut native = starts(|started| {
            for id in ["one", "two"] {
                let what = AskWhat::InTerminal { text: "Look".to_owned() };
                let (id, name, folder) = (id.to_owned(), None, None);
                let ask = Ask { id: id.clone(), name, folder, what, files: None, hook: None };
                let mut ticket = started.cx.ask(ask);
                spawn(async move {
                    let none = ticket.reply().await.is_none();
                    crate::info!("{id} is over: {none}");
                });
            }
        });
        let words = "a word of a later version".to_owned();
        let reply = Reply::Failed { error: Error::NotAllowed, words };
        native.handle(&pack(&Event::Reply { to: 1, reply }, &[]).unwrap());
        let last = |native: &mut Native| native.logged().pop().map(|(_, line)| line);
        assert_eq!(last(&mut native).as_deref(), Some("one is over: true"));
        let answer =
            json!({ "event": "answer", "ask": "two", "of": 2, "answer": { "is": "maybe" } });
        native.handle(&pack(&answer, &[]).unwrap());
        assert_eq!(last(&mut native).as_deref(), Some("two is over: true"));
    }
}

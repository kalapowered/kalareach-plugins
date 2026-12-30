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
    use crate::api::{Host, Os, Role, Start, pack};
    use crate::{begin, no_calls};

    #[test]
    fn whoever_runs_it_gets_its_lines() {
        let start = |_| begin(async { crate::warning!("no {}", "book") });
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
        assert_eq!(native.logged(), [(Level::Warn, "no book".to_owned())]);
        assert!(native.logged().is_empty());
    }
}

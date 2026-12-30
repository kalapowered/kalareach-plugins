// SPDX-License-Identifier: Apache-2.0

//! Where the time comes from: from `kr` in a module, from the test in a test, from the computer when
//! the plugin is linked in. It is asked for every time, because the standard library has no clock in
//! a module.

use std::time::Duration;

#[cfg(target_family = "wasm")]
mod source {
    use super::Duration;

    #[link(wasm_import_module = "kr")]
    unsafe extern "C" {
        /// Milliseconds since 1970.
        safe fn now() -> u64;
        /// Milliseconds since the plugin started. They never go back.
        safe fn monotonic() -> u64;
    }

    pub fn wall() -> Duration {
        Duration::from_millis(now())
    }

    pub fn steady() -> Duration {
        Duration::from_millis(monotonic())
    }
}

#[cfg(not(target_family = "wasm"))]
mod source {
    use super::Duration;
    use std::cell::Cell;
    use std::sync::LazyLock;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    /// Every test begins at this moment, so that what it writes is the same each time:
    /// 1 January 2026, 00:00 UTC.
    const BEGINS: Duration = Duration::from_secs(1_767_225_600);

    static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

    thread_local! {
        /// How much of a test's time has passed on this thread. None: it isn't a test's.
        static PASSED: Cell<Option<Duration>> = const { Cell::new(None) };
    }

    pub fn wall() -> Duration {
        match PASSED.get() {
            Some(passed) => BEGINS + passed,
            None => SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default(),
        }
    }

    pub fn steady() -> Duration {
        PASSED.get().unwrap_or_else(|| STARTED.elapsed())
    }

    pub fn is_the_tests() -> bool {
        PASSED.get().is_some()
    }

    pub fn set(passed: Option<Duration>) {
        PASSED.set(passed);
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use source::{is_the_tests, set};
pub(crate) use source::{steady, wall};

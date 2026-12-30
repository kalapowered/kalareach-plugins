// SPDX-License-Identifier: Apache-2.0

//! Where the time comes from: from `kr` in a plugin, from the test otherwise. Both are asked of it
//! every time, because the standard library has no clock in a module.

use std::time::Duration;

#[cfg(target_family = "wasm")]
mod source {
    use super::Duration;

    #[link(wasm_import_module = "kr")]
    unsafe extern "C" {
        /// Milliseconds since 1970.
        safe fn now() -> u64;
        /// Nanoseconds since some moment before the plugin started. They never go back.
        safe fn monotonic() -> u64;
    }

    pub fn wall() -> Duration {
        Duration::from_millis(now())
    }

    pub fn steady() -> Duration {
        Duration::from_nanos(monotonic())
    }
}

#[cfg(not(target_family = "wasm"))]
mod source {
    use super::Duration;
    use std::cell::Cell;

    /// Every test begins at this moment, so that what it writes is the same each time:
    /// 1 January 2026, 00:00 UTC.
    const BEGINS: Duration = Duration::from_secs(1_767_225_600);

    thread_local! {
        static PASSED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    pub fn wall() -> Duration {
        BEGINS + PASSED.get()
    }

    pub fn steady() -> Duration {
        PASSED.get()
    }

    pub fn set(passed: Duration) {
        PASSED.set(passed);
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use source::set;
pub(crate) use source::{steady, wall};

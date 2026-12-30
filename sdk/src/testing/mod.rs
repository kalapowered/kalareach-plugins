// SPDX-License-Identifier: Apache-2.0

//! A plugin in a test, on the computer that it is written on. Time stands still while anything can go
//! on, and jumps to the next timer when nothing can. So a test of minutes takes no time, and it is
//! the same each time.
//!
//! [`Kr`] is the other side: `kr` with a session, a person and a program of the test. [`block_on`]
//! is for a part of a plugin that needs none of that.

mod cut;
mod kr;
mod shells;
mod streams;

pub use kr::{Kr, Typing, program, stand_in};
pub use shells::check_quoting;
#[cfg(unix)]
pub use shells::check_start;

use crate::time::{Duration, Instant};
use crate::{clock, native, random, runtime, task};
use std::future::Future;
use std::task::{Context, Poll, Waker};

/// Runs a test from its start to its end, with a clock that begins anew.
///
/// # Panics
/// If it waits for something that nothing can bring any more.
pub fn block_on<T: 'static>(test: impl Future<Output = T> + 'static) -> T {
    begin();
    let mut test = std::pin::pin!(task::spawn(test));
    loop {
        runtime::run();
        if let Poll::Ready(done) = test.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            runtime::clear();
            return done.expect("nobody stops the test itself");
        }
        let next = runtime::next_due().expect("the test waits, and nothing is left to happen");
        pass_to(next);
    }
}

/// An empty runtime and a clock at its start.
pub fn begin() {
    native::clear();
    random::begin();
    clock::set(Some(Duration::ZERO));
}

/// Lets this much time pass, with each timer at its own moment.
pub fn advance(duration: Duration) {
    let end = Instant::now() + duration;
    runtime::run();
    while let Some(next) = runtime::next_due().filter(|next| *next <= end) {
        pass_to(next);
        runtime::run();
    }
    pass_to(end);
    runtime::run();
}

pub(crate) fn pass_to(at: Instant) {
    let now = Instant::now();
    if at > now {
        clock::set(Some(clock::steady() + (at - now)));
    }
}

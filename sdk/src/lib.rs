// SPDX-License-Identifier: Apache-2.0

//! What a KalaReach plugin is written with. A plugin is a WebAssembly module with one thread and no
//! access to anything: `kr` hands it what happens as messages, and it answers with messages. Nothing
//! waits for an answer in between, so this crate brings a small runtime. A plugin is written as
//! ordinary async tasks, and names, places and behaviour are those of `tokio` as far as they go.
//!
//! Built for the computer itself, the same plugin runs in a test, with a clock that the test moves
//! ([`testing`]).

mod clock;
pub mod runtime;
pub mod sync;
pub mod task;
#[cfg(not(target_family = "wasm"))]
pub mod testing;
pub mod time;

pub use task::spawn;
/// Buffered reading and the traits of streams.
pub use tokio::io;
pub use tokio::{join, pin, select, try_join};

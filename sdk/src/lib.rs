// SPDX-License-Identifier: Apache-2.0

//! What a KalaReach plugin is written with. A plugin is a WebAssembly module with one thread and no
//! access to anything: `kr` hands it what happens as messages, and it answers with messages. Nothing
//! waits for an answer in between, so this crate brings a small runtime. A plugin is written as
//! ordinary async tasks, and names, places and behaviour are those of `tokio` as far as they go.
//!
//! ```ignore
//! kr_plugin::plugin!(manifest: "../plugin.toml", start: start);
//!
//! async fn start(mut started: Started) {
//!     while let Some(event) = started.events.next().await {
//!         …
//!     }
//! }
//! ```
//!
//! Built for the computer itself, the same plugin runs in a test, with a clock, a screen and a
//! person of the test ([`testing`]).

mod ask;
pub mod buttons;
mod clock;
mod cx;
#[doc(hidden)]
pub mod files;
pub mod fs;
mod hook;
pub mod host;
pub mod http;
mod instance;
pub mod keys;
pub mod log;
#[doc(hidden)]
pub mod module;
#[cfg(not(target_family = "wasm"))]
pub mod native;
pub mod path;
mod plugin;
pub mod process;
pub mod random;
pub mod runtime;
mod screen;
pub mod stand_in;
pub mod stream;
pub mod sync;
pub mod task;
#[cfg(not(target_family = "wasm"))]
pub mod testing;
pub mod text;
pub mod time;

pub use ask::{AskTicket, Reply};
pub use cx::{Cx, Keyboard, file_ref, no};
pub use hook::{Hook, HookReply};
pub use host::Failed;
pub use instance::{Event, Events};
pub use kr_plugin_api as api;
pub use plugin::{Plugin, Started, begin, no_calls};
pub use screen::View;
pub use stream::Stream;
pub use task::spawn;
pub use time::now;
/// Buffered reading and the traits of streams.
pub use tokio::io;
pub use tokio::{join, pin, select, try_join};

/// Where the answer to a person goes. A plugin that drops it says that nobody knows.
pub type Done = tokio::sync::oneshot::Sender<api::Did>;

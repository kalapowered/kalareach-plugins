// SPDX-License-Identifier: Apache-2.0

//! What the plugins of several shells have in common.
//!
//! - `posix.rs`: how sh, zsh and bash read a word, and fish too as far as this goes.
//! - `words.rs`: a line as its commands and their words.
//! - `block.rs`: whether a line is whole.
//! - `printed.rs`: what a shell printed: its aliases, and what it says of a line.

pub mod block;
pub mod posix;
pub mod printed;
pub mod start;
pub mod words;

use kr_plugin_api::call::Answer;

pub fn text(text: String) -> Answer {
    Answer::Text { text }
}

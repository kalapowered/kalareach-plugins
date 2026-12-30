// SPDX-License-Identifier: Apache-2.0

//! Coding agents for tests. Each speaks as the real one does, with the messages that were recorded
//! from it, but needs no account, does what the message to it says (see [`script`]) and goes wrong
//! on demand (see [`faults`]). OpenCode needs no such double: see [`opencode`].

pub mod claude;
pub mod codex;
pub mod faults;
mod now;
pub mod opencode;
pub mod out;
pub mod recorded;
mod run;
pub mod script;

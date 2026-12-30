// SPDX-License-Identifier: Apache-2.0

//! What tests need for OpenCode. It is free software and takes any model server, so they run the
//! real one: with [`model`], which needs no account and does what a message says, and behind
//! [`between`], which makes its server go wrong on demand.

pub mod between;
mod http;
pub mod model;

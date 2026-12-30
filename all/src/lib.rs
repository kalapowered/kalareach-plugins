// SPDX-License-Identifier: Apache-2.0

//! All plugins, the only place that lists them. `kr` takes them from here.

mod code;

pub use code::{CODED, files, modules, native};

// `MANIFESTS` holds the id and the text of each. `SERIAL` is the number of this set: a signed list
// replaces it only with a higher one. Both are from `build.rs`.
include!(concat!(env!("OUT_DIR"), "/manifests.rs"));

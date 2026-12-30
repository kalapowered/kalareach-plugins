// SPDX-License-Identifier: Apache-2.0

//! All plugins, the only place that lists them. `kr` takes them from here.

mod code;

pub use code::{CODED, SERIAL, WAITING, files, modules, native};
/// What runs one that is linked in.
pub use kr_plugin as sdk;

// `MANIFESTS`, from `build.rs`: the id and the text of each.
include!(concat!(env!("OUT_DIR"), "/manifests.rs"));

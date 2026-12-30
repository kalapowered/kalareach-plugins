// SPDX-License-Identifier: Apache-2.0

//! All plugins, the only place that lists them. `kr` takes them from here.

mod code;

pub use code::{CODED, SERIAL, WAITING, files, modules, native};
pub use kr_plugin::log::Level;
pub use kr_plugin::native::Native;

// `MANIFESTS`, from `build.rs`: the id and the text of each.
include!(concat!(env!("OUT_DIR"), "/manifests.rs"));

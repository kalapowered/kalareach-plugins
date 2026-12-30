// SPDX-License-Identifier: Apache-2.0

//! All plugins, the only place that lists them. `kr` takes them from here.

mod code;

pub use code::{CODED, SERIAL, files, modules, native};
/// What runs one that is linked in.
pub use kr_plugin as sdk;

// `PROGRAMS`, from `build.rs`: the id and the manifest of each one that needs no code.
include!(concat!(env!("OUT_DIR"), "/programs.rs"));

/// The id and the manifest of each plugin.
pub const MANIFESTS: &[(&str, &str)] = &{
    let mut all = [("", ""); PROGRAMS.len() + code::MANIFESTS.len()];
    let mut n = 0;
    while n < all.len() {
        all[n] = match n < PROGRAMS.len() {
            true => PROGRAMS[n],
            false => code::MANIFESTS[n - PROGRAMS.len()],
        };
        n += 1;
    }
    all
};

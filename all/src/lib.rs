// SPDX-License-Identifier: Apache-2.0

//! All plugins, the only place that lists them. `kr` takes them from here.

// `MANIFESTS` holds the id and the text of each. `SERIAL` is the number of this set: a signed list
// replaces it only with a higher one. Both are from `build.rs`.
include!(concat!(env!("OUT_DIR"), "/manifests.rs"));

macro_rules! linked {
    ($($id:literal $of:ident)*) => {
        /// The code of the plugin with this id, linked in.
        pub fn native(id: &str) -> Option<kr_plugin::Plugin> {
            match id {
                $($id => Some($of::plugin()),)*
                _ => None,
            }
        }

        /// What its manifest names in `from`, by name.
        pub fn files(id: &str) -> &'static [(&'static str, &'static str)] {
            match id {
                $($id => $of::FILES,)*
                _ => &[],
            }
        }
    };
}

linked! {
    "bash" kr_bash
    "cmd" kr_cmd
    "fish" kr_fish
    "powershell" kr_powershell
    "sh" kr_sh
    "zsh" kr_zsh
}

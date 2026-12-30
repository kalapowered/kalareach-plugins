// SPDX-License-Identifier: Apache-2.0

//! The plugins that are code. A release has the modules that `build.sh` made. A `kr` that is built
//! without them has the same plugins linked in, so these sources alone make a whole one.

use kr_plugin::Plugin;

// Both from `build.rs`. `MODULES`: those in the folder that KR_PLUGINS names. `SERIAL`: the number of a
// release's set, which a signed list replaces only with a higher one. What somebody builds has none.
include!(concat!(env!("OUT_DIR"), "/modules.rs"));

macro_rules! plugins {
    ($($id:literal $of:ident)*) => {
        /// The id of each, by name.
        pub const CODED: &[&str] = &[$($id),*];

        /// The manifest of each, which lies beside its code.
        pub const MANIFESTS: &[(&str, &str)] = &[$(($id, $of::MANIFEST)),*];

        #[cfg(modules)]
        const _: () = {
            $(assert!(is_there($id.as_bytes()), concat!("KR_PLUGINS has no ", $id, ".wasm"));)*
            assert!(MODULES.len() == CODED.len(), "KR_PLUGINS has a module that isn't in this list");
        };

        /// One that is linked in. There is none where the modules are.
        pub fn native(id: &str) -> Option<Plugin> {
            match id {
                $(#[cfg(not(modules))] $id => Some($of::plugin()),)*
                _ => None,
            }
        }

        /// The files that its manifest names, each with its name: a shell's scripts.
        pub fn files(id: &str) -> &'static [(&'static str, &'static str)] {
            match id {
                $($id => $of::FILES,)*
                _ => &[],
            }
        }
    };
}

plugins! {
    "bash" kr_bash
    "claude" kr_claude
    "cmd" kr_cmd
    "codex" kr_codex
    "fish" kr_fish
    "nano" kr_nano
    "opencode" kr_opencode
    "powershell" kr_powershell
    "sh" kr_sh
    "zsh" kr_zsh
}

/// The module of each, packed with zlib, with its id. Empty in a build that has the plugins linked in.
pub fn modules() -> &'static [(&'static str, &'static [u8])] {
    MODULES
}

/// Whether the folder that KR_PLUGINS names has this one.
#[cfg(modules)]
const fn is_there(id: &[u8]) -> bool {
    let mut n = 0;
    while n < MODULES.len() {
        let (name, mut at) = (MODULES[n].0.as_bytes(), 0);
        while at < id.len() && at < name.len() && id[at] == name[at] {
            at += 1;
        }
        if at == id.len() && at == name.len() {
            return true;
        }
        n += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// One that is missing in the list above would be in no `kr`.
    #[test]
    fn each_plugin_that_is_code_is_in_the_list() {
        let folders = std::fs::read_dir(".").unwrap().map(|entry| entry.unwrap().path());
        let coded = |folder: &Path| {
            let id = folder.file_name()?.to_str()?;
            let own = folder.join(format!("{id}.toml")).is_file();
            (own && folder.join("Cargo.toml").is_file()).then(|| id.to_owned())
        };
        let mut found: Vec<String> = folders.filter_map(|folder| coded(&folder)).collect();
        found.sort();
        assert_eq!(found, CODED);
        assert!(
            CODED.iter().all(|id| native(id).is_some() != modules().iter().any(|m| m.0 == *id))
        );
    }
}

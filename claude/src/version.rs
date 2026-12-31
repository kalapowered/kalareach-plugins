// SPDX-License-Identifier: Apache-2.0

//! A Claude Code that is too old to tell us anything: what a person hears about it.

use kr_plugin::api::Run;
use kr_plugin::process;

/// The first one that takes the hooks of a folder that a variable names.
const FIRST: [u32; 3] = [2, 1, 280];

/// What a person is to be told, where this Claude Code is too old. `folder`: the one that it was
/// started in, which we may read. This needs nothing that is in there.
pub async fn too_old(folder: &str) -> Option<String> {
    let run = Run {
        args: vec!["--version".to_owned()],
        folder: folder.to_owned(),
        within: 10_000,
        ..Run::default()
    };
    let said = process::output(run, &[]).await.ok()?;
    words(std::str::from_utf8(&said.bytes).ok()?)
}

/// `said`: what `--version` prints, "2.1.358 (Claude Code)".
fn words(said: &str) -> Option<String> {
    let version = said.split_whitespace().next()?;
    let numbers: Option<Vec<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    let numbers = numbers.filter(|numbers| numbers.len() == FIRST.len())?;
    let first = FIRST.map(|number| number.to_string()).join(".");
    (numbers.as_slice() < FIRST.as_slice()).then(|| {
        format!(
            "KalaReach needs Claude Code {first} or newer. This is {version}, so it shows only in \
             Terminal. To update it, run this on the computer, then start Claude Code again:\n\
             claude update"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_older_one_is_too_old() {
        for fits in ["2.1.280 (Claude Code)\n", "2.1.358 (Claude Code)", "2.2.0", "3.0.1"] {
            assert_eq!(words(fits), None, "{fits}");
        }
        for old in ["2.1.279 (Claude Code)", "2.0.300 (Claude Code)", "1.0.128 (Claude Code)"] {
            assert!(words(old).is_some_and(|said| said.contains("needs Claude Code 2.1.280")));
        }
        // Whatever this is, nobody hears that it is too old.
        for odd in ["", "claude", "2.1", "2.1.9-beta (Claude Code)", "error: 2 1 200"] {
            assert_eq!(words(odd), None, "{odd}");
        }
    }
}

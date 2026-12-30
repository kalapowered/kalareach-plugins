// SPDX-License-Identifier: Apache-2.0

//! `docs/plugins.md` shows a whole plugin. It is the example `parrot`, which is built and tested.

use std::fs::read_to_string;

/// The lines of a file, whatever they end in on this system.
fn lines(path: &str) -> Vec<String> {
    let text = read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    text.lines().map(str::to_owned).collect()
}

#[test]
fn the_page_shows_the_example() {
    let page = lines("../docs/plugins.md").join("\n");
    for name in ["parrot", "parrot.toml", "src/lib.rs"] {
        let mut file = lines(&format!("examples/parrot/{name}"));
        file.retain(|line| !line.contains("SPDX-License-Identifier"));
        let shown = format!("\n{}\n```", file.join("\n").trim());
        assert!(page.contains(&shown), "docs/plugins.md shows another {name}");
    }
}

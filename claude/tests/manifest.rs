// SPDX-License-Identifier: Apache-2.0

//! What `kr` reads of this plugin before any of its code runs.

use kr_plugin::api::manifest::Manifest;
use serde_json::Value;

fn manifest() -> Manifest {
    toml::from_str(kr_claude::MANIFEST).expect("it is a manifest")
}

#[test]
fn every_file_that_it_names_is_in_the_module() {
    let named: Vec<String> = manifest().files.into_iter().map(|file| file.from).collect();
    let there: Vec<&str> = kr_claude::FILES.iter().map(|(name, _)| *name).collect();
    assert_eq!(named, there);
    for (_, text) in kr_claude::FILES {
        serde_json::from_str::<Value>(text).expect("Claude Code reads it as JSON");
    }
}

#[test]
fn what_a_hook_prints_by_itself_is_for_the_event_that_it_names() {
    let manifest = manifest();
    let hooks = manifest.hooks.expect("Claude Code has hooks");
    let run: Value = serde_json::from_str(kr_claude::FILES[1].1).unwrap();
    for fixed in &hooks.fixed {
        let print: Value = serde_json::from_str(&fixed.print).unwrap();
        assert_eq!(print["hookSpecificOutput"]["hookEventName"], fixed.event.as_str());
    }
    for event in
        hooks.tell.iter().chain(&hooks.wait).chain(hooks.fixed.iter().map(|one| &one.event))
    {
        assert!(run["hooks"][event].is_array(), "Claude Code isn't told to run {event}");
    }
    // A person may take a day.
    assert_eq!(run["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"], 86_400);
}

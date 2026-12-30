// SPDX-License-Identifier: Apache-2.0

//! `kr` leaves out a plugin whose manifest it can't read. Nothing else here would say so.

use kr_plugin::api::{INTERFACE, manifest::Manifest};
use kr_plugins::{CODED, MANIFESTS, files};
use toml::{Table, Value};

/// One that got code has its file beside that, and no longer in `programs/`.
#[test]
fn each_plugin_has_one_manifest() {
    let mut ids: Vec<&str> = MANIFESTS.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    assert!(ids.windows(2).all(|two| two[0] != two[1]), "one is there twice: {ids:?}");
}

#[test]
fn each_manifest_can_be_read() {
    for (id, text) in MANIFESTS {
        let read: Manifest = toml::from_str(text).unwrap_or_else(|why| panic!("{id}.toml: {why}"));
        // Code says for which version of the types it was written.
        let suits = read.interface.map_or(!CODED.contains(id), |made_for| made_for <= INTERFACE);
        assert!(suits, "{id}.toml: interface");
        // What was read is written again: a key that is gone then was read by nothing.
        let written: Value = toml::from_str::<Table>(text).unwrap().into();
        lost(id, &written, &Value::try_from(read).unwrap());
    }
}

fn lost(at: &str, written: &Value, read: &Value) {
    match (written, read) {
        (Value::Table(written), Value::Table(read)) => {
            for (key, value) in written {
                let at = format!("{at}.{key}");
                lost(&at, value, read.get(key).unwrap_or_else(|| panic!("nothing reads {at}")));
            }
        }
        (Value::Array(written), Value::Array(read)) => {
            written.iter().zip(read).for_each(|(written, read)| lost(at, written, read));
        }
        _ => {}
    }
}

/// A release looks in the finished programs for folders of the computer that built them. An example in
/// a file that is in there as it is would look like one.
#[test]
fn no_file_names_a_folder_of_somebody() {
    let scripts = CODED.iter().flat_map(|id| files(id));
    for (name, text) in MANIFESTS.iter().chain(scripts) {
        for folder in ["/Users/", "/Volumes/", "/home/", r"\Users\"] {
            assert!(!text.contains(folder), "{name} names something in {folder}");
        }
    }
}

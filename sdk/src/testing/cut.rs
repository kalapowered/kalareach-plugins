// SPDX-License-Identifier: Apache-2.0

//! Long strings, as `kr` cuts them: see [`CUT`].

use crate::api::CUT;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The strings of some JSON, or of a line of it, that have more bytes than this are cut. The JSON can
/// have words before it, as the `data: ` of an event. What isn't JSON stays as it is.
pub fn strings(line: &[u8], most: Option<u32>) -> Vec<u8> {
    let Some(most) = most else { return line.to_vec() };
    let begins = line.iter().position(|byte| matches!(byte, b'{' | b'[' | b'"')).unwrap_or(0);
    let (before, json) = line.split_at(begins);
    let Ok(mut value) = serde_json::from_slice(json) else { return line.to_vec() };
    if !shorten(&mut value, most as usize) {
        return line.to_vec();
    }
    let end = if json.ends_with(b"\n") { "\n" } else { "" };
    [before, format!("{value}{end}").as_bytes()].concat()
}

/// Whether there was anything to cut.
fn shorten(value: &mut Value, most: usize) -> bool {
    match value {
        Value::String(text) if text.len() > most => {
            let start = &text[..text.floor_char_boundary(most / 2)];
            let end = &text[text.ceil_char_boundary(text.len() - (most - most / 2))..];
            let hash = Sha256::digest(text.as_bytes());
            let hash: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
            *text = format!("{start}{CUT}{} {hash}{CUT}{end}", text.len());
            true
        }
        Value::Array(all) => all.iter_mut().fold(false, |any, one| shorten(one, most) | any),
        Value::Object(all) => all.values_mut().fold(false, |any, one| shorten(one, most) | any),
        _ => false,
    }
}

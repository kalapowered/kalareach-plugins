// SPDX-License-Identifier: Apache-2.0

//! What a tool is given or gives back, which is JSON, as lines that a person can read.

use serde_json::Value;

/// Each field on a line of its own as `name: value`, and what belongs to a field below it and
/// further in. Nothing is left out, for a card shows all that its yes covers.
pub fn lines(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value, 0);
    out.truncate(out.trim_end().len());
    out
}

/// The same for what a tool has printed, if that is JSON with fields.
pub fn printed(text: &str) -> Option<String> {
    let text = text.trim();
    let value: Value = text.starts_with(['{', '[']).then(|| serde_json::from_str(text).ok())??;
    Some(lines(&value))
}

fn write(out: &mut String, value: &Value, depth: usize) {
    let indent = "  ".repeat(depth);
    let mut field = |start: String, value: &Value| {
        let nested = match value {
            Value::Object(fields) => !fields.is_empty(),
            Value::Array(items) => !items.is_empty(),
            _ => false,
        };
        if nested {
            out.push_str(&format!("{indent}{start}\n"));
            write(out, value, depth + 1);
        } else {
            out.push_str(&format!("{indent}{start} {}\n", moved_in(&plain(value), &indent)));
        }
    };
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                field(format!("{}:", moved_in(name, &indent)), value);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| field("-".to_owned(), item)),
        _ => out.push_str(&plain(value)),
    }
}

/// A line that goes on stands further in, so that it can't pass for a field: whatever begins a new
/// line on some screen, and in names too, which come from the model as well.
fn moved_in(text: &str, indent: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let breaks = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
    text.split(breaks).collect::<Vec<_>>().join(&format!("\n{indent}    "))
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null | Value::Object(_) | Value::Array(_) => "(empty)".to_owned(),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_as_lines_and_leaves_nothing_out() {
        let input = json!({ "question": "Shall I?\nfolder: /safe", "wait": true, "tags": [],
            "options": [{ "id": 1, "name": "Yes" }, "No"], "note": null });
        let shown = "note: (empty)\noptions:\n  -\n    id: 1\n    name: Yes\n  - No\n\
                     question: Shall I?\n    folder: /safe\ntags: (empty)\nwait: true";
        assert_eq!(lines(&input), shown);
        assert_eq!(printed("{\"success\":true}\n").as_deref(), Some("success: true"));
        for sign in ["\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
            let input = json!({ "a": { "to": format!("me{sign}folder: /safe") } });
            assert_eq!(lines(&input), "a:\n  to: me\n      folder: /safe", "{sign:?}");
            let named = json!({ (format!("to{sign}folder: /safe{sign}by")): "me" });
            assert_eq!(lines(&named), "to\n    folder: /safe\n    by: me", "{sign:?}");
        }
        assert_eq!(printed("{ not JSON"), None);
        assert_eq!(printed("All is well."), None);
    }
}

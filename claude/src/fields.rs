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
            // A line that goes on stands further in, so that it can't pass for a field.
            let value = plain(value).replace('\n', &format!("\n{indent}    "));
            out.push_str(&format!("{indent}{start} {value}\n"));
        }
    };
    match value {
        Value::Object(fields) => {
            fields.iter().for_each(|(name, value)| field(format!("{name}:"), value));
        }
        Value::Array(items) => items.iter().for_each(|item| field("-".to_owned(), item)),
        _ => out.push_str(&plain(value)),
    }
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
        assert_eq!(printed("{ not JSON"), None);
        assert_eq!(printed("All is well."), None);
    }
}

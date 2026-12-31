// SPDX-License-Identifier: Apache-2.0

//! Claude Code's tools in a person's words: a line for each, a diff for an edit.

use crate::text::file_name;
use kr_plugin::api::diff;
use kr_plugin::api::talk::{FileRef, Ran, RunState, What};
use kr_plugin::text::{short, start_of};
use serde_json::Value;

/// The most of a diff that goes with an item or an ask.
const DIFF: usize = 16 * 1024;

/// Tools that are Claude Code's own business and no news to anybody.
pub fn hidden(name: &str) -> bool {
    matches!(
        name,
        "ToolSearch" | "TaskCreate" | "TaskGet" | "TaskList" | "TaskOutput" | "ReportFindings"
    )
}

/// Whether this call gives a command to a shell. `Monitor` runs one too, and Claude reads each line
/// that it prints. It can also listen to an address, and then there is no command.
pub fn runs_a_command(name: &str, input: &Value) -> bool {
    matches!(name, "Bash" | "PowerShell") || name == "Monitor" && input["command"].is_string()
}

/// What a tool does, as one line, and a second line about it if there is one.
pub fn title(name: &str, input: &Value) -> (String, String) {
    let field = |key: &str| input[key].as_str().unwrap_or_default();
    let path = || match field("file_path") {
        "" => field("notebook_path"),
        path => path,
    };
    let line = |text: &str| short(text.lines().next().unwrap_or_default(), 120);
    match name {
        // Claude Code says what a command is for, which reads better than its first line. The
        // command itself is then the second line.
        _ if runs_a_command(name, input) => match line(field("description")) {
            said if !said.is_empty() => (said, short(field("command"), 2000)),
            _ => (line(field("command")), String::new()),
        },
        "Read" => (format!("Read {}", file_name(path())), path().to_owned()),
        "Edit" | "NotebookEdit" => (format!("Edit {}", file_name(path())), path().to_owned()),
        "Write" => (format!("Write {}", file_name(path())), path().to_owned()),
        "Grep" => (format!("Search for {}", line(field("pattern"))), field("path").to_owned()),
        "Glob" => (format!("Look for {}", line(field("pattern"))), field("path").to_owned()),
        "WebFetch" => (format!("Open {}", line(field("url"))), String::new()),
        "WebSearch" => (format!("Search the web for {}", line(field("query"))), String::new()),
        "Agent" | "Task" => (format!("Subagent: {}", line(field("description"))), String::new()),
        "ExitPlanMode" => ("Show the plan".to_owned(), String::new()),
        "Skill" => (format!("Use the skill {}", field("skill")), String::new()),
        "SendMessage" => {
            let about = match line(field("summary")) {
                none if none.is_empty() => line(field("message")),
                about => about,
            };
            let to = Some(field("to")).filter(|to| is_a_name(to)).unwrap_or("an agent");
            (format!("Message to {to}: {about}"), short(field("message"), 2000))
        }
        _ => match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => {
                (format!("{server}: {}", tool.replace('_', " ")), String::new())
            }
            None => (name.to_owned(), String::new()),
        },
    }
}

/// A file, of which `kr` finds out the rest.
pub fn file(path: &str) -> FileRef {
    FileRef { path: path.to_owned(), ..FileRef::default() }
}

/// Whether a message goes to a name, and not to a number such as `a1b2c3d4e5f60718a` or to an
/// address, which say nothing to a person.
fn is_a_name(to: &str) -> bool {
    let number = to.len() >= 12 && to.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    !to.is_empty() && !number && !to.contains([':', '/', '*'])
}

/// The picture of its row.
pub fn icon(name: &str) -> &'static str {
    match name {
        "Bash" | "PowerShell" | "Monitor" => "command",
        "Read" => "file",
        "Edit" | "NotebookEdit" | "Write" => "edit",
        "Grep" | "Glob" => "search",
        "WebFetch" | "WebSearch" => "web",
        _ => "",
    }
}

pub fn ran(icon: &str, title: String, detail: String, state: RunState) -> What {
    What::Ran(Ran {
        title,
        detail,
        state,
        output: String::new(),
        more: false,
        exit: None,
        took: None,
        folder: None,
        icon: icon.to_owned(),
    })
}

/// The text of a tool's result, which is a string or a list of blocks.
pub fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let texts = blocks.iter().filter_map(|block| block["text"].as_str());
            texts.collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// The questions of a call, as Claude asked them, with what the person picked or wrote. JSON has the
/// answers in the order of the alphabet.
pub fn answers<'a>(input: &'a Value, result: &'a Value) -> Vec<(&'a str, Option<&'a str>)> {
    let questions = input["questions"].as_array().into_iter().flatten();
    let answer = |question| result["answers"][question].as_str().filter(|said| !said.is_empty());
    questions.filter_map(|one| one["question"].as_str()).map(|one| (one, answer(one))).collect()
}

/// A written file with what changed in it, from the result of the tool that wrote it.
pub fn edited(name: &str, result: &Value) -> Option<What> {
    if !matches!(name, "Edit" | "Write" | "NotebookEdit") {
        return None;
    }
    let path = result["filePath"].as_str().or_else(|| result["notebook_path"].as_str())?;
    let created = result["type"] == "create";
    let mut diff = String::new();
    let (mut added, mut removed) = (0, 0);
    for hunk in result["structuredPatch"].as_array().into_iter().flatten() {
        let number = |key: &str| hunk[key].as_u64().unwrap_or(0);
        diff.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            number("oldStart"),
            number("oldLines"),
            number("newStart"),
            number("newLines")
        ));
        for line in hunk["lines"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            added += u32::from(line.starts_with('+'));
            removed += u32::from(line.starts_with('-'));
            diff.push_str(line);
            diff.push('\n');
        }
    }
    if created && diff.is_empty() {
        let content = result["content"].as_str().unwrap_or_default();
        added = content.lines().count() as u32;
        diff = diff::change("", content);
    }
    let file = file(path);
    Some(What::Edited { file, created, added, removed, diff: start_of(&diff, DIFF).to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_to_an_agent_says_what_it_is_about() {
        let row = |to: &str| {
            let input =
                json!({ "to": to, "summary": "tests are green", "message": "All 12.\nGo on." });
            title("SendMessage", &input)
        };
        let (named, detail) = row("reviewer");
        assert_eq!(named, "Message to reviewer: tests are green");
        assert_eq!(detail, "All 12.\nGo on.");
        for number in ["a1b2c3d4e5f60718a", "uds:/tmp/a.sock", ""] {
            assert_eq!(row(number).0, "Message to an agent: tests are green");
        }
        let input = json!({ "to": "reviewer", "message": "All 12.\nGo on." });
        assert_eq!(title("SendMessage", &input).0, "Message to reviewer: All 12.");
    }

    #[test]
    fn the_answers_stand_as_the_questions_were_asked() {
        let input =
            json!({ "questions": [{ "question": "Tea or coffee?" }, { "question": "Morning?" }] });
        let result = json!({ "answers": { "Morning?": "Yes", "Tea or coffee?": "Coffee" } });
        let both = [("Tea or coffee?", Some("Coffee")), ("Morning?", Some("Yes"))];
        assert_eq!(answers(&input, &result), both);
        let none = [("Tea or coffee?", None), ("Morning?", None)];
        assert_eq!(answers(&input, &Value::Null), none);
    }
}

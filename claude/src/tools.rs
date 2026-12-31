// SPDX-License-Identifier: Apache-2.0

//! Claude Code's tools in a person's words: a line for each, a diff for an edit.

use crate::fields;
use crate::text::file_name;
use kr_plugin::api::diff;
use kr_plugin::api::talk::{FileRef, Ran, RunState, What};
use kr_plugin::text::{short, start_of};
use serde_json::Value;

/// The most of a diff that goes with an item or an ask.
const DIFF: usize = 16 * 1024;

/// The tool with which Claude says something to a person who isn't there.
pub const NOTIFIES: &str = "PushNotification";

/// What Claude says with it.
pub fn notifies(input: &Value) -> String {
    input["message"].as_str().unwrap_or_default().trim().to_owned()
}

/// Tools that are Claude Code's own business and no news to anybody.
pub fn hidden(name: &str) -> bool {
    matches!(
        name,
        "ToolSearch"
            | "TaskCreate"
            | "TaskGet"
            | "TaskList"
            | "TaskOutput"
            | "ListAgents"
            | "ReportFindings"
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
            (format!("Message to {to}: {about}"), String::new())
        }
        "Monitor" => {
            let address = input["ws"]["url"].as_str().unwrap_or("what happens");
            (format!("Listen to {}", line(address)), String::new())
        }
        "TaskStop" => ("Stop what runs in the background".to_owned(), String::new()),
        NOTIFIES => (format!("Notification: {}", line(field("message"))), String::new()),
        "Workflow" => (format!("Workflow: {}", line(workflow(input))), String::new()),
        _ => match mcp(name) {
            Some((server, tool)) => (format!("{server}: {tool}"), String::new()),
            None => (in_words(name), String::new()),
        },
    }
}

/// What an agent is told with this call.
pub fn tells<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    match name {
        "Agent" | "Task" => input["prompt"].as_str(),
        "SendMessage" => input["message"].as_str(),
        _ => None,
    }
}

/// Whether what its row opens to is words of an agent or a model, and not what a program printed.
pub fn is_read(name: &str, failed: bool) -> bool {
    match name {
        "Agent" | "Task" | "WebFetch" => !failed,
        name => name == "SendMessage",
    }
}

/// What opens with a tap on its row, where what the tool has printed is meant for Claude Code and
/// not for a person.
pub fn behind(name: &str, input: &Value, printed: &str) -> Option<String> {
    let result = || fields::printed(printed);
    match name {
        // That it was sent is no news, that it wasn't is.
        "SendMessage" => {
            let message = input["message"].as_str().unwrap_or_default().to_owned();
            let result: Option<Value> = serde_json::from_str(printed).ok();
            Some(match result {
                Some(result) if result["success"] == true => message,
                _ => format!("{message}\n\n{printed}"),
            })
        }
        "Monitor" => printed.starts_with("Monitor started").then(String::new),
        // Its number and its kind say nothing to a person, and its message has the number too.
        "TaskStop" => {
            let result: Value = serde_json::from_str(printed).ok()?;
            Some(format!("Stopped: {}", result["command"].as_str()?))
        }
        _ if mcp(name).is_some() => {
            let result = result().unwrap_or_else(|| printed.to_owned());
            Some(format!("{}\n\n{result}", fields::lines(input)).trim().to_owned())
        }
        "Bash" | "PowerShell" | "Read" | "Grep" | "Glob" | "WebFetch" | "Agent" | "Task" => None,
        _ => result(),
    }
}

/// The server and the tool in `mcp__shop__list_orders`, in words. One that the person has connected
/// at claude.ai has only its own name.
pub fn mcp(name: &str) -> Option<(String, String)> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    let server = server.strip_prefix("claude_ai_").unwrap_or(server);
    Some((server.replace('_', " "), tool.replace('_', " ")))
}

/// "EnterWorktree" as "Enter worktree".
fn in_words(name: &str) -> String {
    let mut words = String::new();
    let mut before = None;
    for (at, letter) in name.char_indices() {
        let begins = letter.is_uppercase() && before.is_some_and(char::is_lowercase);
        // Not the first of more capitals, such as in "LSP".
        let alone = !name[at + letter.len_utf8()..].starts_with(char::is_uppercase);
        match begins {
            true if alone => words.extend([' ', letter.to_ascii_lowercase()]),
            true => words.extend([' ', letter]),
            false => words.push(letter),
        }
        before = Some(letter);
    }
    words
}

/// What a workflow is called: by its own name, that in its script, or that of its file.
fn workflow(input: &Value) -> &str {
    fn quoted(text: &str) -> Option<&str> {
        let text = text.trim_start();
        let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"' | '`'))?;
        text[1..].split(quote).next()
    }
    let script = input["script"].as_str().and_then(|script| script.split_once("name:"));
    input["name"]
        .as_str()
        .or_else(|| script.and_then(|(_, rest)| quoted(rest)))
        .or_else(|| input["scriptPath"].as_str().map(file_name))
        .unwrap_or("without a name")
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
        words: false,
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
        assert_eq!(row("reviewer").0, "Message to reviewer: tests are green");
        for number in ["a1b2c3d4e5f60718a", "uds:/tmp/a.sock", ""] {
            assert_eq!(row(number).0, "Message to an agent: tests are green");
        }
        let input = json!({ "to": "reviewer", "message": "All 12.\nGo on." });
        assert_eq!(title("SendMessage", &input).0, "Message to reviewer: All 12.");
        let sent = r#"{"success":true,"message":"Message queued for delivery."}"#;
        assert_eq!(behind("SendMessage", &input, sent).as_deref(), Some("All 12.\nGo on."));
        let failed = behind("SendMessage", &input, "No agent is named reviewer.").unwrap();
        assert_eq!(failed, "All 12.\nGo on.\n\nNo agent is named reviewer.");
    }

    /// What Claude Code 2.1.358 gives back.
    const STOPPED: &str = r#"{"message":"Successfully stopped task: bfipgc4ty (sleep 102)","task_id":"bfipgc4ty","task_type":"local_bash","command":"sleep 102"}"#;

    #[test]
    fn a_tool_is_shown_in_words_and_never_as_json() {
        let row = |name: &str, input: Value| title(name, &input).0;
        let stop = json!({ "task_id": "bfipgc4ty" });
        assert_eq!(row("TaskStop", stop), "Stop what runs in the background");
        let push = json!({ "message": "The build is done." });
        assert_eq!(row("PushNotification", push), "Notification: The build is done.");
        let listen = json!({ "ws": { "url": "wss://example.com" } });
        assert_eq!(row("Monitor", listen), "Listen to wss://example.com");
        assert_eq!(row("EnterWorktree", json!({})), "Enter worktree");
        assert_eq!(row("LSP", json!({})), "LSP");
        assert_eq!(row("mcp__shop__list_orders", json!({})), "shop: list orders");
        assert_eq!(row("mcp__claude_ai_Gmail__get_thread", json!({})), "Gmail: get thread");
        let script = "export const meta = {\n  name: 'find-flaky',\n}\nphase('Scan')";
        assert_eq!(row("Workflow", json!({ "script": script })), "Workflow: find-flaky");
        let path = json!({ "scriptPath": "/w/audit.js" });
        assert_eq!(row("Workflow", path), "Workflow: audit.js");

        let input = json!({ "status": "open" });
        let shown = behind("mcp__shop__list_orders", &input, r#"{"orders":[{"id":7}]}"#);
        assert_eq!(shown.as_deref(), Some("status: open\n\norders:\n  -\n    id: 7"));
        let shown = behind("mcp__shop__list_orders", &json!({}), "None.");
        assert_eq!(shown.as_deref(), Some("None."));
        let stopped = behind("TaskStop", &json!({}), STOPPED);
        assert_eq!(stopped.as_deref(), Some("Stopped: sleep 102"));
        let watches = "Monitor started (task b1, expires in 1m).";
        assert_eq!(behind("Monitor", &json!({}), watches).as_deref(), Some(""));
        assert_eq!(behind("Bash", &json!({}), "{\"a\":1}"), None);
        assert_eq!(behind("Skill", &json!({}), "Launching skill: notes"), None);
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

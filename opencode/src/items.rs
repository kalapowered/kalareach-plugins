// SPDX-License-Identifier: Apache-2.0

//! OpenCode's messages and tools as items of a conversation.

use crate::reports;
use crate::runs::deletes;
use kr_plugin::api::talk::{FileRef, Ran, RunState, Said, What};
use kr_plugin::text::{end_of, first_of, line, shown, start_of};
use kr_plugin::time::now;
use kr_plugin::{file_ref, path};
use serde_json::Value;

/// The most of a diff that goes with an item or an ask.
const DIFF: usize = 16 * 1024;
/// The end of an output that goes with an item.
pub const LINES: usize = 40;
pub const BYTES: usize = 8 * 1024;
/// The start of words that one agent says to another.
pub const WORDS: usize = 4 * 1024;

/// One thing to put into the conversation: its id, and what it is.
pub type Shown = (String, What);

/// A tool call, as far as it is.
pub struct Tool<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub input: &'a Value,
    /// "running", "completed" or "error".
    pub status: &'a str,
    pub content: &'a Value,
    pub metadata: &'a Value,
    pub error: &'a Value,
}

impl Tool<'_> {
    fn is_agent(&self) -> bool {
        matches!(self.name, "subagent" | "task")
    }

    /// The call is over, and what it began goes on. A message says when that ends, see
    /// [`crate::reports`].
    fn left_running(&self) -> bool {
        let can = self.is_agent() || self.name == "shell";
        can && self.status == "completed" && self.metadata["status"] == "running"
    }
}

/// A path as a phone can open it.
fn file(path: &str, folder: &str) -> FileRef {
    file_ref(path::here().join(folder, path))
}

fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}

/// The words of a tool's result.
pub fn words(content: &Value) -> String {
    let blocks = content.as_array().into_iter().flatten();
    blocks.filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// What a running tool does, as one line about the whole session.
pub fn doing(name: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str().unwrap_or_default();
    match name {
        "shell" => format!("Running {}", line(field("command"), 80)),
        "read" => format!("Reading {}", name_of(field("path"))),
        "patch" | "apply_patch" if !deletes(input).is_empty() => "Deleting files".into(),
        "write" | "edit" | "patch" | "apply_patch" => "Editing files".into(),
        "glob" | "grep" => "Searching the files".into(),
        "webfetch" | "websearch" => "Searching the web".into(),
        "question" => "Asking you".into(),
        "subagent" | "task" => "Working with a helper".into(),
        _ => "Working".into(),
    }
}

/// What a tool does, as one line, and a second line about it.
fn title(tool: &Tool) -> (String, String) {
    let field = |key: &str| tool.input[key].as_str().unwrap_or_default();
    let path = || match field("path") {
        "" => field("filePath"),
        path => path,
    };
    let with = |verb: &str, what: &str| (format!("{verb} {}", line(what, 100)), String::new());
    match tool.name {
        // What the agent says a command is for reads better than the command, which is then the
        // second line, as for Claude Code.
        "shell" => match line(field("description"), 120) {
            said if !said.is_empty() => (said, field("command").chars().take(2000).collect()),
            _ => (line(field("command"), 120), String::new()),
        },
        "read" => (format!("Read {}", name_of(path())), path().to_owned()),
        "write" => (format!("Write {}", name_of(path())), path().to_owned()),
        "edit" => (format!("Edit {}", name_of(path())), path().to_owned()),
        "patch" | "apply_patch" => match deletes(tool.input).as_slice() {
            [] => ("Edit files".into(), String::new()),
            [path] => (format!("Delete {}", name_of(path)), (*path).to_owned()),
            paths => ("Delete files".into(), paths.join("\n")),
        },
        "glob" => with("Look for", field("pattern")),
        "grep" => with("Search for", field("pattern")),
        "webfetch" => with("Open", field("url")),
        "websearch" => with("Search the web for", field("query")),
        "subagent" | "task" => with("Subagent:", field("description")),
        "skill" => with("Use the skill", field("name")),
        // Its own little programs, which call the tools of connected servers and the browser.
        "execute" => {
            let calls = tool.metadata["toolCalls"].as_array().into_iter().flatten();
            let mut used: Vec<&str> = calls.filter_map(|call| call["tool"].as_str()).collect();
            used.dedup();
            match used.as_slice() {
                [] | ["search"] => ("Look for tools".into(), String::new()),
                used => (format!("Use {}", line(&used.join(", "), 100)), String::new()),
            }
        }
        name => (name.to_owned(), String::new()),
    }
}

/// The picture of a tool's row. One of a connected server has the plain one.
fn icon(name: &str) -> &'static str {
    match name {
        "shell" => "command",
        "read" => "file",
        "write" | "edit" | "patch" | "apply_patch" => "edit",
        "glob" | "grep" => "search",
        "webfetch" | "websearch" => "web",
        "subagent" | "task" | "execute" => "run",
        _ => "",
    }
}

/// The items for a tool call. A question has none: it is shown as the question that it asks.
pub fn tool(tool: &Tool, folder: &str, took: Option<u64>) -> Vec<Shown> {
    if tool.name == "question" {
        return Vec::new();
    }
    if tool.status == "completed" {
        let edited = edited(tool, folder);
        if !edited.is_empty() {
            return edited;
        }
    }
    let (title, detail) = title(tool);
    let exit = tool.metadata["exit"].as_i64().and_then(|exit| i32::try_from(exit).ok());
    // Since OpenCode 2.7, a command that was stopped says so only in its words.
    let stopped = [words(tool.content), tool.error["message"].as_str().unwrap_or_default().into()]
        .iter()
        .any(|said| said.contains("Command interrupted by the user"));
    let state = match tool.status {
        _ if stopped => RunState::Stopped,
        "completed" if exit.is_some_and(|exit| exit != 0) => RunState::Failed,
        "completed" => RunState::Good,
        "error" if tool.error["type"] == "aborted" => RunState::Stopped,
        "error" => RunState::Failed,
        _ => RunState::Running,
    };
    let said = said(tool);
    let words = tool.is_agent() && tool.status != "error";
    let (output, more) = match words {
        true => first_of(&said, WORDS),
        false => end_of(&said, BYTES, LINES),
    };
    let output = output.to_owned();
    let took = took.filter(|_| !tool.left_running());
    let icon = icon(tool.name).to_owned();
    // Only where a command runs somewhere else than the conversation works.
    let at = tool.input["workdir"].as_str().filter(|_| tool.name == "shell");
    let folder = at.map(|at| path::here().resolved(at, folder)).filter(|at| at != folder);
    let ran = Ran { title, detail, state, output, more, exit, took, folder, icon, words };
    vec![(tool.id.to_owned(), What::Ran(ran))]
}

/// All that a tool said, as a person reads it.
pub fn said(tool: &Tool) -> String {
    let mut said = match tool.status {
        "error" => tool.error["message"].as_str().unwrap_or_default().to_owned(),
        // What it is told to do, until it has a report.
        _ if tool.is_agent() && (tool.status != "completed" || tool.left_running()) => {
            tool.input["prompt"].as_str().unwrap_or_default().to_owned()
        }
        // Only how its model is to wait for it.
        _ if tool.left_running() => String::new(),
        _ => words(tool.content),
    };
    // OpenCode tells the model how a command ended. The item says it in its own way.
    let ends = said.rfind("Command exited with code ").filter(|_| tool.name == "shell");
    if let Some(at) = ends {
        said.truncate(at);
    }
    if said.trim() == "(no output)" && !tool.is_agent() {
        said.clear();
    }
    // What a tool only read or found is the model's business, not news.
    let quiet = matches!(tool.name, "read" | "glob" | "grep" | "webfetch" | "websearch" | "skill");
    if quiet && tool.status != "error" {
        said.clear();
    }
    said
}

/// A file that is gone: there is none to open, only what was in it.
fn deleted(path: &str, patch: &str) -> What {
    let was = removed(patch);
    let (output, more) = end_of(&was, BYTES, LINES);
    What::Ran(Ran {
        title: format!("Delete {}", name_of(path)),
        detail: path.to_owned(),
        state: RunState::Good,
        output: output.to_owned(),
        more,
        exit: None,
        took: None,
        folder: None,
        icon: "edit".to_owned(),
        words: false,
    })
}

/// What a patch takes out of a file. The names of the file stand above its first "@@".
fn removed(patch: &str) -> String {
    let lines = patch.lines().skip_while(|line| !line.starts_with("@@"));
    lines.filter_map(|line| line.strip_prefix('-')).map(|line| format!("{line}\n")).collect()
}

/// The files that a finished tool changed.
fn edited(tool: &Tool, folder: &str) -> Vec<Shown> {
    let changed = |path: &str, created, added, removed, diff: &str| {
        let diff = start_of(diff, DIFF).to_owned();
        What::Edited { file: file(path, folder), created, added, removed, diff }
    };
    if tool.name == "write" {
        let path = tool.input["path"].as_str().or_else(|| tool.input["filePath"].as_str());
        let (Some(path), Some(content)) = (path, tool.input["content"].as_str()) else {
            return Vec::new();
        };
        let created = words(tool.content).starts_with("Created");
        let added = u32::try_from(content.lines().count()).unwrap_or(u32::MAX);
        let diff = added_lines(content);
        return vec![(tool.id.to_owned(), changed(path, created, added, 0, &diff))];
    }
    let files = tool.metadata["files"].as_array().into_iter().flatten();
    files
        .enumerate()
        .filter_map(|(number, one)| {
            let path = one["file"].as_str()?;
            let count = |key: &str| u32::try_from(one[key].as_u64().unwrap_or(0)).unwrap_or(0);
            let patch = one["patch"].as_str().unwrap_or_default();
            // From the first change on: the lines before it only name the file again.
            let patch = patch.find("\n@@").map_or(patch, |at| &patch[at + 1..]);
            let id = match number {
                0 => tool.id.to_owned(),
                number => format!("{}:{number}", tool.id),
            };
            let created = one["status"] == "added";
            let what = match one["status"] == "deleted" {
                true => deleted(path, patch),
                false => changed(path, created, count("additions"), count("deletions"), patch),
            };
            Some((id, what))
        })
        .collect()
}

fn added_lines(content: &str) -> String {
    let mut diff = format!("@@ -0,0 +1,{} @@\n", content.lines().count());
    for one in content.lines() {
        if diff.len() > DIFF {
            break;
        }
        diff.push('+');
        diff.push_str(one);
        diff.push('\n');
    }
    diff
}

/// The files of a message of the person's.
pub fn files(message: &Value) -> Vec<FileRef> {
    let files = message["files"].as_array().into_iter().flatten();
    files
        .filter_map(|one| {
            let uri = one["source"]["uri"].as_str().or_else(|| one["uri"].as_str());
            match uri.and_then(|uri| path::here().from_address(uri)) {
                Some(path) => Some(file_ref(path)),
                None => {
                    let name = one["name"].as_str()?.to_owned();
                    let mime = one["mime"].as_str().unwrap_or_default().to_owned();
                    Some(FileRef { name, mime, ..FileRef::default() })
                }
            }
        })
        .collect()
}

/// The items of one message from the server's history, in their order.
pub fn message(message: &Value, folder: &str) -> Vec<Shown> {
    let Some(id) = message["id"].as_str() else { return Vec::new() };
    let text = message["text"].as_str().unwrap_or_default();
    match message["type"].as_str().unwrap_or_default() {
        "user" => {
            vec![(id.to_owned(), What::Said(Said { text: text.to_owned(), files: files(message) }))]
        }
        "shell" => {
            let command = message["command"].as_str().unwrap_or_default();
            let said = message["output"]["output"].as_str().unwrap_or_default();
            let (output, more) = end_of(said, BYTES, LINES);
            let exit = message["exit"].as_i64().and_then(|exit| i32::try_from(exit).ok());
            let state = match message["status"].as_str() {
                Some("running") => RunState::Running,
                Some("exited") if exit.unwrap_or(0) == 0 => RunState::Good,
                Some("killed") => RunState::Stopped,
                _ => RunState::Failed,
            };
            let (title, output) = (line(command, 120), output.to_owned());
            let (detail, icon) = (String::new(), "command".to_owned());
            let (took, folder, words) = (None, None, false);
            let ran = Ran { title, detail, state, output, more, exit, took, folder, icon, words };
            vec![(id.to_owned(), What::Ran(ran))]
        }
        "assistant" => assistant(id, message, folder),
        "synthetic" => reports::row(message).map(|row| (id.to_owned(), row)).into_iter().collect(),
        "compaction" if message["status"] == "completed" => vec![summarised(id)],
        _ => Vec::new(),
    }
}

pub fn summarised(id: &str) -> Shown {
    let text = "OpenCode summarised the conversation.".to_owned();
    (id.to_owned(), What::Note { text, bad: false })
}

/// The id of the nth piece of text or of thinking of a message, as the live events count them.
pub fn part(message: &str, kind: char, number: u64) -> String {
    format!("{message}:{kind}{number}")
}

/// The id of a tool call's row. A model's server may give the same call id again in a later
/// message, and a row with the id of an older one would take its place.
pub fn call_row(message: &str, call: &str) -> String {
    format!("{message}:{call}")
}

/// A tool call of a message, as the server's history has it.
fn call<'a>(row: &'a str, content: &'a Value) -> Tool<'a> {
    let state = &content["state"];
    Tool {
        id: row,
        name: content["name"].as_str().unwrap_or_default(),
        input: &state["input"],
        status: state["status"].as_str().unwrap_or_default(),
        content: &state["content"],
        metadata: &state["metadata"],
        error: &state["error"],
    }
}

/// The call of this message that a row shows, and which of its files.
fn called<'a>(message: &'a Value, row: &str) -> Option<(&'a Value, usize)> {
    let (_, id) = row.split_once(':')?;
    let calls = message["content"].as_array()?;
    let called = |id: &str| calls.iter().find(|one| one["type"] == "tool" && one["id"] == id);
    // The files of one call after the first have their number behind its id.
    called(id).map(|content| (content, 0)).or_else(|| {
        let (id, number) = id.rsplit_once(':')?;
        Some((called(id)?, number.parse().ok()?))
    })
}

/// When a row of a message that is read came to be as it is: a call and a command when they ended,
/// one that still runs when it began, and anything else with its message.
pub fn came(message: &Value, row: &str) -> u64 {
    let time = &message["time"];
    let call = called(message, row).map(|(content, _)| &content["time"]);
    let ends = call.or_else(|| (message["type"] == "shell").then_some(time));
    ends.and_then(|time| time["completed"].as_u64())
        .or_else(|| call.and_then(|time| time["ran"].as_u64().or_else(|| time["created"].as_u64())))
        .or_else(|| time["created"].as_u64())
        .unwrap_or_else(now)
}

/// The whole output of a row: of one of the calls of this message, or of the command or the report
/// that it is.
pub fn whole(message: &Value, row: &str) -> Option<String> {
    if message["type"] == "synthetic" {
        return Some(reports::said(message));
    }
    if !row.contains(':') {
        return message["output"]["output"].as_str().map(|text| shown(text).into_owned());
    }
    let (content, number) = called(message, row)?;
    let call = call(row, content);
    let file = &call.metadata["files"][number];
    let text = match call.status == "completed" && file["status"] == "deleted" {
        true => removed(file["patch"].as_str().unwrap_or_default()),
        false => said(&call),
    };
    Some(shown(&text).into_owned())
}

fn assistant(id: &str, message: &Value, folder: &str) -> Vec<Shown> {
    let (mut texts, mut thoughts) = (0, 0);
    let mut all = Vec::new();
    for content in message["content"].as_array().into_iter().flatten() {
        let text = content["text"].as_str().unwrap_or_default();
        match content["type"].as_str().unwrap_or_default() {
            "text" => {
                if !text.trim().is_empty() {
                    let what = What::Wrote { text: text.to_owned(), writing: false };
                    all.push((part(id, 't', texts), what));
                }
                texts += 1;
            }
            "reasoning" => {
                if !text.trim().is_empty() {
                    let what = What::Thought { text: text.to_owned() };
                    all.push((part(id, 'r', thoughts), what));
                }
                thoughts += 1;
            }
            "tool" => {
                let row = call_row(id, content["id"].as_str().unwrap_or_default());
                let took = content["time"]["completed"]
                    .as_u64()
                    .zip(content["time"]["ran"].as_u64())
                    .map(|(done, ran)| done.saturating_sub(ran));
                all.extend(tool(&call(&row, content), folder, took));
            }
            _ => {}
        }
    }
    if let Some(error) = message["error"]["message"].as_str()
        && message["error"]["type"] != "aborted"
    {
        let what = What::Note { text: error.to_owned(), bad: true };
        all.push((format!("{id}:error"), what));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_that_is_read_back_has_the_time_of_what_it_shows() {
        let _kr = crate::begun();
        let call = |id: &str, time: Value| json!({ "type": "tool", "id": id, "name": "shell", "time": time });
        let message = json!({ "id": "msg_1", "type": "assistant", "time": { "created": 5, "completed": 90 },
            "content": [
                { "type": "text", "text": "I look." },
                call("ended", json!({ "created": 10, "ran": 20, "completed": 40 })),
                call("runs", json!({ "created": 50, "ran": 60 })),
                call("bare", Value::Null),
            ] });
        let came = |row: &str| came(&message, row);
        assert_eq!([came("msg_1:t0"), came("msg_1:ended"), came("msg_1:ended:1")], [5, 40, 40]);
        assert_eq!([came("msg_1:runs"), came("msg_1:bare")], [60, 5]);
        let typed =
            json!({ "id": "msg_2", "type": "shell", "time": { "created": 5, "completed": 9 } });
        assert_eq!(super::came(&typed, "msg_2"), 9);
    }

    /// The shapes that OpenCode 2.0.11 gave for a command, an edit and a reply.
    #[test]
    fn reads_a_message_of_the_agents() {
        let _kr = crate::begun();
        let patch =
            "Index: hello.txt\n===\n--- hello.txt\n+++ hello.txt\n@@ -1,1 +1,1 @@\n-hello\n+hi\n";
        let message = json!({ "id": "msg_1", "type": "assistant", "content": [
            { "type": "reasoning", "text": "Think." },
            { "type": "tool", "id": "call_1", "name": "shell", "time": { "ran": 10, "completed": 40 },
              "state": { "status": "completed", "input": { "command": "false" },
                "content": [{ "type": "text", "text": "oh no\n" }, { "type": "text", "text": "Command exited with code 1." }],
                "metadata": { "exit": 1 } } },
            { "type": "tool", "id": "call_2", "name": "edit",
              "state": { "status": "completed", "input": { "path": "hello.txt" },
                "metadata": { "files": [{ "file": "hello.txt", "patch": patch, "status": "modified", "additions": 1, "deletions": 1 }] } } },
            { "type": "text", "text": "Done." },
        ] });
        let shown = super::message(&message, "/work");
        let ids: Vec<&str> = shown.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["msg_1:r0", "msg_1:call_1", "msg_1:call_2", "msg_1:t0"]);
        let What::Ran(Ran { title, state, output, exit, took, .. }) = &shown[1].1 else {
            panic!("{:?}", shown[1].1)
        };
        assert_eq!((title.as_str(), *state, output.as_str()), ("false", RunState::Failed, "oh no"));
        assert_eq!((*exit, *took), (Some(1), Some(30)));
        let What::Edited { file, added, removed, diff, .. } = &shown[2].1 else {
            panic!("{:?}", shown[2].1)
        };
        assert_eq!((*added, *removed), (1, 1));
        assert_eq!(file.path, "/work/hello.txt");
        assert_eq!(diff, "@@ -1,1 +1,1 @@\n-hello\n+hi\n");
    }

    #[test]
    fn gives_each_tool_its_picture() {
        let picture = |name: &str| {
            let nothing = &Value::Null;
            let tool = Tool {
                id: "msg_1:call_1",
                name,
                input: nothing,
                status: "running",
                content: nothing,
                metadata: nothing,
                error: nothing,
            };
            match super::tool(&tool, "/work", None).pop() {
                Some((_, What::Ran(ran))) => ran.icon,
                other => panic!("{name}: {other:?}"),
            }
        };
        for (icon, names) in [
            ("command", &["shell"][..]),
            ("file", &["read"]),
            ("edit", &["write", "edit", "patch", "apply_patch"]),
            ("search", &["glob", "grep"]),
            ("web", &["webfetch", "websearch"]),
            ("run", &["subagent", "task", "execute"]),
            ("", &["skill", "github_create_issue"]),
        ] {
            for name in names {
                assert_eq!(picture(name), icon, "{name}");
            }
        }
    }

    #[test]
    fn says_where_a_command_runs_that_runs_somewhere_else() {
        let _kr = crate::begun();
        let folder = |workdir: &str| {
            let input = json!({ "command": "ls", "workdir": workdir });
            let message = json!({ "id": "msg_1", "type": "assistant", "content": [
                { "type": "tool", "id": "call_1", "name": "shell",
                  "state": { "status": "running", "input": input } },
            ] });
            match super::message(&message, "/work").pop() {
                Some((_, What::Ran(ran))) => ran.folder,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(folder("/tmp").as_deref(), Some("/tmp"));
        assert_eq!(folder("sub").as_deref(), Some("/work/sub"));
        assert_eq!(folder("/work"), None);
    }

    #[test]
    fn a_file_that_goes_is_not_one_to_open() {
        let _kr = crate::begun();
        let was: String = (1..=60).map(|line| format!("-- {line}\n")).collect();
        let lines: String = was.lines().map(|line| format!("-{line}\n")).collect();
        let file = |name: &str, status: &str, lines: &str| {
            let patch = format!("--- {name}\n+++ {name}\n@@ -1,60 +0,0 @@\n{lines}");
            json!({ "file": name, "patch": patch, "status": status })
        };
        let patch = "*** Begin Patch\n*** Delete File: sub/five.txt\n*** End Patch";
        let mut message = json!({ "id": "msg_1", "type": "assistant", "content": [
            { "type": "tool", "id": "call_1", "name": "patch",
              "state": { "status": "completed", "input": { "patchText": patch },
                "metadata": { "files": [file("a.txt", "modified", "-a\n+b\n"),
                    file("sub/five.txt", "deleted", &lines)] } } },
        ] });
        let shown = super::message(&message, "/work");
        assert!(matches!(&shown[0].1, What::Edited { file, .. } if file.path == "/work/a.txt"));
        let (id, What::Ran(ran)) = &shown[1] else { panic!("{:?}", shown[1]) };
        assert_eq!((ran.title.as_str(), ran.state), ("Delete five.txt", RunState::Good));
        assert!(ran.more && ran.output.starts_with("-- 21\n") && ran.output.ends_with("-- 60"));
        assert_eq!(whole(&message, id), Some(was));
        // One that was turned down says what it was about.
        message["content"][0]["state"]["status"] = "error".into();
        message["content"][0]["state"]["metadata"] = Value::Null;
        let (_, What::Ran(ran)) = &super::message(&message, "/work")[0] else { panic!("no row") };
        assert_eq!((ran.title.as_str(), ran.state), ("Delete five.txt", RunState::Failed));
    }

    /// A row has the end of a long output, and a phone can ask for all of it.
    #[test]
    fn gives_the_whole_of_a_long_output() {
        let output: String = (1..=100).map(|line| format!("{line}\n")).collect();
        let content = json!([{ "type": "text", "text": output }]);
        let message = json!({ "id": "msg_1", "type": "assistant", "content": [
            { "type": "tool", "id": "call_1", "name": "shell",
              "state": { "status": "completed", "input": { "command": "seq 100" }, "content": content } },
        ] });
        let (id, What::Ran(ran)) = &super::message(&message, "/work")[0] else { panic!("no row") };
        assert!(ran.more && ran.output.starts_with("61\n") && ran.output.ends_with("100"));
        assert_eq!(whole(&message, id), Some(output.clone()));
        let shell = json!({ "id": "msg_2", "type": "shell", "output": { "output": output } });
        assert_eq!(whole(&shell, "msg_2"), Some(output));
    }
}

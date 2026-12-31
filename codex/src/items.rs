// SPDX-License-Identifier: Apache-2.0

//! Codex's items as items of a conversation.

use crate::output;
use kr_plugin::api::talk::{Ran, RunState, Said, What};
use kr_plugin::file_ref;
use kr_plugin::text::first_of;
use serde_json::Value;

const DIFF: usize = 60_000;
/// How much of the words of an agent a row carries.
const WORDS: usize = 4 * 1024;
/// The longest title of a command's row, in characters.
const TITLE: usize = 120;

/// What a person's answer to a question of Codex's looks like in the conversation on the wire.
const REPLY: &str = "<send_user_message_question_reply>";

/// One of the items that show one of Codex's.
#[derive(Debug)]
pub struct Row {
    pub id: String,
    pub what: What,
    /// All of its output, where the row carries only the end.
    pub whole: Option<String>,
}

/// The items that show one of Codex's. Nothing for those that a person needn't see.
pub fn shown(item: &Value, done: bool, folder: &str) -> Vec<Row> {
    let Some(id) = item["id"].as_str() else { return Vec::new() };
    let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
    let row = |(what, whole)| vec![Row { id: id.to_owned(), what, whole }];
    let what = match item["type"].as_str().unwrap_or_default() {
        "userMessage" => said(item),
        "agentMessage" => {
            let text = text("text");
            (!text.trim().is_empty()).then_some(What::Wrote { text, writing: !done })
        }
        "reasoning" => {
            let text = strings(&item["summary"]).join("\n\n");
            (!text.trim().is_empty()).then_some(What::Thought { text })
        }
        "plan" => Some(What::Plan { text: text("text") }),
        "commandExecution" => return row(command(item, folder)),
        "fileChange" => return changes(id, item, folder),
        "mcpToolCall" => {
            let title = format!("{}: {}", text("server"), text("tool"));
            let detail = brief(&item["arguments"]);
            let output = item["error"]["message"].as_str().map_or_else(
                || {
                    let parts = item["result"]["content"].as_array();
                    let parts = parts.into_iter().flatten();
                    parts.filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
                },
                str::to_owned,
            );
            return row(tool("", title, detail, state(&item["status"]), &output, item));
        }
        "dynamicToolCall" => {
            let (title, detail) = (text("tool"), brief(&item["arguments"]));
            return row(tool("", title, detail, state(&item["status"]), "", item));
        }
        "webSearch" => {
            let query = item["query"].as_str().filter(|query| !query.is_empty());
            let title = query.map_or_else(
                || "Search the web".to_owned(),
                |query| format!("Search the web: {query}"),
            );
            let state = if done { RunState::Good } else { RunState::Running };
            return row(tool("web", title, String::new(), state, "", item));
        }
        "imageView" => Some(What::File { file: file_ref(text("path")) }),
        "imageGeneration" => {
            item["savedPath"].as_str().map(|path| What::File { file: file_ref(path) })
        }
        "subAgentActivity" => {
            let name = text("agentPath");
            let name = name.rsplit('/').next().unwrap_or_default();
            let kind = text("kind");
            let state = match kind.as_str() {
                "interrupted" => RunState::Stopped,
                _ => RunState::Good,
            };
            let title = format!("Helper {name}: {kind}");
            return row(tool("", title, String::new(), state, "", item));
        }
        "collabAgentToolCall" => {
            let title = match text("tool").as_str() {
                "spawnAgent" => "Start a helper",
                "sendInput" => "Tell a helper something",
                "wait" => "Wait for helpers",
                "closeAgent" => "Close a helper",
                _ => "Work with a helper",
            };
            // What a helper is told, and what it says itself.
            let states = item["agentsStates"].as_object().into_iter().flatten();
            let said = states.filter_map(|(_, helper)| helper["message"].as_str());
            let words: Vec<_> = item["prompt"].as_str().into_iter().chain(said).collect();
            return row(read(title.to_owned(), &words.join("\n\n---\n\n"), item));
        }
        "contextCompaction" => done.then(|| What::Note {
            text: "Codex summarised the conversation to make room.".into(),
            bad: false,
        }),
        "enteredReviewMode" => {
            Some(What::Note { text: format!("Review: {}", text("review")), bad: false })
        }
        _ => None,
    };
    what.map(|what| row((what, None))).unwrap_or_default()
}

fn strings(list: &Value) -> Vec<String> {
    let list = list.as_array().into_iter().flatten();
    list.filter_map(|entry| entry.as_str().map(str::to_owned)).collect()
}

fn said(item: &Value) -> Option<What> {
    let mut words = Vec::new();
    let mut files = Vec::new();
    for part in item["content"].as_array().into_iter().flatten() {
        match part["type"].as_str().unwrap_or_default() {
            "text" => words.push(part["text"].as_str().unwrap_or_default().to_owned()),
            "localImage" => files.extend(part["path"].as_str().map(file_ref)),
            "skill" => words.extend(part["name"].as_str().map(|name| format!("${name}"))),
            _ => {}
        }
    }
    let mut text = words.join("\n");
    if let Some(replies) = text.strip_prefix(REPLY) {
        let replies = replies.trim().trim_end_matches("</send_user_message_question_reply>");
        if let Ok(replies) = serde_json::from_str::<Vec<Value>>(replies.trim()) {
            let answers = replies.iter().filter_map(|reply| reply["answer"].as_str());
            text = answers.collect::<Vec<_>>().join("\n");
        }
    }
    (!text.is_empty() || !files.is_empty()).then_some(What::Said(Said { text, files }))
}

fn state(status: &Value) -> RunState {
    match status.as_str() {
        // Codex says nothing of an item that can't go wrong.
        None => RunState::Good,
        Some("inProgress") => RunState::Running,
        Some("completed") => RunState::Good,
        Some("failed") => RunState::Failed,
        Some("declined" | "interrupted") => RunState::Stopped,
        // A later Codex has more words for it, and none of them has to mean that it went well.
        Some(_) => RunState::Unknown,
    }
}

/// The row of a tool, and all of its output where the row carries only the end.
fn tool(
    icon: &str,
    title: String,
    detail: String,
    state: RunState,
    output: &str,
    item: &Value,
) -> (What, Option<String>) {
    let (output, whole) = output::end(output);
    let ran = Ran {
        title,
        detail,
        state,
        output,
        more: whole.is_some(),
        exit: None,
        took: item["durationMs"].as_u64(),
        folder: None,
        icon: icon.to_owned(),
        words: false,
    };
    (What::Ran(ran), whole)
}

/// The row of a tool that opens to words.
fn read(title: String, words: &str, item: &Value) -> (What, Option<String>) {
    let (what, _) = tool("", title, String::new(), state(&item["status"]), "", item);
    let What::Ran(ran) = what else { return (what, None) };
    let (start, more) = first_of(words, WORDS);
    let ran = Ran { output: start.to_owned(), more, words: true, ..ran };
    (What::Ran(ran), more.then(|| words.to_owned()))
}

/// The arguments of a tool on one short line.
fn brief(arguments: &Value) -> String {
    let text = match arguments {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    match text.char_indices().nth(200) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

fn command(item: &Value, folder: &str) -> (What, Option<String>) {
    let line = item["command"].as_str().unwrap_or_default();
    let line = unwrapped(line);
    let exit = item["exitCode"].as_i64().map(|exit| exit as i32);
    let state = match (state(&item["status"]), exit) {
        (RunState::Good, Some(exit)) if exit != 0 => RunState::Failed,
        (state, _) => state,
    };
    let (output, whole) = output::end(item["aggregatedOutput"].as_str().unwrap_or_default());
    let (icon, (title, detail)) = match explored(&item["commandActions"]) {
        Some((icon, explored)) => (icon, (explored, line)),
        None => ("command", headline(&line)),
    };
    let cwd = item["cwd"].as_str().filter(|cwd| *cwd != folder);
    let ran = Ran {
        title,
        detail,
        state,
        output,
        more: whole.is_some(),
        exit,
        took: item["durationMs"].as_u64(),
        folder: cwd.map(str::to_owned),
        icon: icon.to_owned(),
        words: false,
    };
    (What::Ran(ran), whole)
}

/// The first line of a command, which titles its row, and what the opened row shows: the lines
/// after it, or all of them where the first had to be cut. A script in the title would fill the line
/// under the session's name, too.
pub fn headline(command: &str) -> (String, String) {
    let command = command.trim();
    let (first, rest) = command.split_once('\n').unwrap_or((command, ""));
    match first.char_indices().nth(TITLE) {
        Some((end, _)) => (format!("{}…", &first[..end]), command.to_owned()),
        None => (first.trim_end().to_owned(), rest.to_owned()),
    }
}

/// "Read a.rs, b.rs" for a command that only looks around, with its picture before it.
fn explored(actions: &Value) -> Option<(&'static str, String)> {
    let actions = actions.as_array().filter(|actions| !actions.is_empty())?;
    let mut read = Vec::new();
    let mut other = Vec::new();
    for action in actions {
        let path = action["path"].as_str();
        match action["type"].as_str()? {
            "read" => read.push(action["name"].as_str()?.to_owned()),
            "listFiles" => {
                let list = path.map_or("List files".to_owned(), |path| format!("List {path}"));
                other.push(("folder", list));
            }
            "search" => {
                let query = action["query"].as_str()?;
                let search = match path {
                    Some(path) => format!("Search {path} for {query}"),
                    None => format!("Search for {query}"),
                };
                other.push(("search", search));
            }
            _ => return None,
        }
    }
    if !read.is_empty() {
        read.dedup();
        other.insert(0, ("file", format!("Read {}", read.join(", "))));
    }
    // The picture is that of the first.
    let (icon, _) = other[0];
    let all: Vec<String> = other.into_iter().map(|(_, one)| one).collect();
    Some((icon, all.join(", ")))
}

/// The command inside `/bin/zsh -lc '...'`, or on Windows `pwsh.exe -Command '...'`.
pub fn unwrapped(line: &str) -> String {
    in_shell(line).map_or_else(|| line.to_owned(), |(_, script)| script)
}

/// Where systems and package managers keep shells.
const SHELLS: [&str; 7] = [
    "/bin",
    "/usr/bin",
    "/usr/local/bin",
    "/opt/homebrew/bin",
    "/opt/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/run/current-system/sw/bin",
];

/// The name of the shell that such a line starts, and the command inside.
pub fn in_shell(line: &str) -> Option<(String, String)> {
    // Codex writes the words of the command as a POSIX shell would read them.
    let words = shlex::split(line)?;
    let [shell, between @ .., flag, script] = words.as_slice() else { return None };
    // A program of the same name in some other folder is one that a person has to see.
    let (place, posix_name) = shell.rsplit_once('/').unwrap_or(("", shell));
    let name = shell.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    if matches!(posix_name, "sh" | "bash" | "zsh" | "fish")
        && (place.is_empty() || SHELLS.contains(&place))
        && between.is_empty()
        && matches!(flag.as_str(), "-c" | "-lc")
    {
        return Some((posix_name.to_owned(), script.clone()));
    }
    // Only flags that change nothing about the script: any other stays in view.
    let nothing = |flag: &String| {
        flag.eq_ignore_ascii_case("-nologo") || flag.eq_ignore_ascii_case("-noprofile")
    };
    let name = name.strip_suffix(".exe").filter(|name| matches!(*name, "pwsh" | "powershell"))?;
    (flag.eq_ignore_ascii_case("-command") && between.iter().all(nothing))
        .then(|| (name.to_owned(), script.clone()))
}

/// Whether all that it does to files is to delete them.
pub fn only_deletes(item: &Value) -> bool {
    let changes = item["changes"].as_array().filter(|changes| !changes.is_empty());
    changes.is_some_and(|changes| changes.iter().all(|change| change["kind"]["type"] == "delete"))
}

fn changes(id: &str, item: &Value, folder: &str) -> Vec<Row> {
    let status = state(&item["status"]);
    let changes = item["changes"].as_array().into_iter().flatten().enumerate();
    changes
        .filter_map(|(number, change)| {
            let path = change["path"].as_str()?;
            let id = format!("{id}/{number}");
            let kind = change["kind"]["type"].as_str().unwrap_or_default();
            let (what, whole) = if status == RunState::Good && kind != "delete" {
                let (diff, added, removed) = unified(kind, change["diff"].as_str()?);
                let created = kind == "add";
                (What::Edited { file: file_ref(path), created, added, removed, diff }, None)
            } else {
                let name =
                    path.strip_prefix(folder).map_or(path, |p| p.trim_start_matches(['/', '\\']));
                // There is no file left to open, only what was in it.
                let gone = change["diff"].as_str().filter(|_| status == RunState::Good);
                let does = if kind == "delete" { "Delete" } else { "Edit" };
                let title = format!("{does} {name}");
                tool("edit", title, String::new(), status, gone.unwrap_or_default(), item)
            };
            Some(Row { id, what, whole })
        })
        .collect()
}

/// A change as a unified diff. For a new or deleted file Codex gives its whole text.
pub fn diff(kind: &str, text: &str) -> String {
    match kind {
        "add" | "delete" => {
            let mark = if kind == "add" { '+' } else { '-' };
            let lines = text.lines().count();
            let range = if kind == "add" {
                format!("@@ -0,0 +1,{lines} @@")
            } else {
                format!("@@ -1,{lines} +0,0 @@")
            };
            std::iter::once(range)
                .chain(text.lines().map(|line| format!("{mark}{line}")))
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => text.to_owned(),
    }
}

/// The diff of a change as a conversation carries it, and how many lines it adds and removes.
pub fn unified(kind: &str, text: &str) -> (String, u32, u32) {
    let diff = diff(kind, text);
    let count = |mark: char, header: &str| {
        diff.lines().filter(|line| line.starts_with(mark) && !line.starts_with(header)).count()
            as u32
    };
    let (added, removed) = (count('+', "+++ "), count('-', "--- "));
    let diff = if diff.len() > DIFF {
        let mut end = DIFF;
        while !diff.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}\n...", &diff[..end])
    } else {
        diff
    };
    (diff, added, removed)
}

/// Addresses of web apps on this computer that a text names, so that `kr` needn't look through all
/// of it.
pub fn links(text: &str) -> Vec<&str> {
    let mut found: Vec<&str> = Vec::new();
    for (start, _) in text.match_indices("http") {
        let rest = &text[start..];
        let end = rest.find(|c: char| c.is_whitespace() || "\"'`<>)]}\x1b".contains(c));
        let address = rest[..end.unwrap_or(rest.len())].trim_end_matches(['.', ',', ':', ';']);
        let Some(host) = address.split_once("://").map(|(_, host)| host) else { continue };
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        let Some((name, port)) = host.rsplit_once(':') else { continue };
        let local = matches!(name, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]");
        if local && port.parse::<u16>().is_ok() && !found.contains(&address) {
            found.push(address);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn takes_the_shell_off_a_command() {
        assert_eq!(unwrapped("/bin/zsh -lc 'cargo test'"), "cargo test");
        assert_eq!(unwrapped("/bin/bash -lc 'echo '\\''a'\\'''"), "echo 'a'");
        assert_eq!(unwrapped("zsh -c ls"), "ls");
        // A project can bring a program of that name.
        assert_eq!(unwrapped("/w/tools/bash -lc ls"), "/w/tools/bash -lc ls");
        let power = r#""C:\\Program Files\\PowerShell\\7\\pwsh.exe" -NoProfile -Command 'ls'"#;
        assert_eq!(in_shell(power), Some(("pwsh".to_owned(), "ls".to_owned())));
        assert_eq!(unwrapped("git log -c"), "git log -c");
        let windows = r#""C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command 'New-Item a.txt'"#;
        assert_eq!(unwrapped(windows), "New-Item a.txt");
        assert_eq!(unwrapped("powershell.exe -NoProfile -Command ls"), "ls");
        let hidden = "powershell.exe -WindowStyle Hidden -Command ls";
        assert_eq!(unwrapped(hidden), hidden);
        // Quotes of both kinds and several lines, quoted in pieces.
        let script = "cat > e.html <<'EOF'\n<p class=\"a\">it's $HOME \\ # here</p>\nEOF";
        let line = shlex::try_join(["/bin/zsh", "-lc", script]).expect("a line");
        assert_eq!(unwrapped(&line), script);
        // As Codex's own release of shlex writes it: one word quoted in two ways.
        let line = r#"/bin/zsh -lc "python3 - <<'PY'
Path(\"tides.html\").write_text(\"\"\"<"'!doctype html>
<p class="a">
""")
PY'"#;
        let script = r#"python3 - <<'PY'
Path("tides.html").write_text("""<!doctype html>
<p class="a">
""")
PY"#;
        assert_eq!(unwrapped(line), script);
    }

    #[test]
    fn titles_a_command_by_its_first_line() {
        assert_eq!(headline("cargo test"), ("cargo test".into(), String::new()));
        let script = "cat > a <<'EOF'\none\nEOF\n";
        assert_eq!(headline(script), ("cat > a <<'EOF'".into(), "one\nEOF".into()));
        let long = "x".repeat(200);
        assert_eq!(headline(&long), (format!("{}…", "x".repeat(TITLE)), long));
    }

    #[test]
    fn counts_the_lines_of_a_change() {
        let (diff, added, removed) = unified("add", "a\nb\n");
        assert_eq!((diff.as_str(), added, removed), ("@@ -0,0 +1,2 @@\n+a\n+b", 2, 0));
        assert_eq!(unified("update", "@@ -1 +1 @@\n-a\n+b\n").1, 1);
    }

    #[test]
    fn finds_web_apps() {
        let found = links("Ready on http://0.0.0.0:5173/app. See https://example.com:443/x");
        assert_eq!(found, ["http://0.0.0.0:5173/app"]);
    }

    #[test]
    fn shows_a_tool_as_one_line() {
        let item = json!({
            "id": "c1", "type": "commandExecution", "status": "completed", "exitCode": 2,
            "command": "/bin/zsh -lc 'cat a.rs'", "cwd": "/w",
            "commandActions": [{ "type": "read", "name": "a.rs", "command": "cat a.rs", "path": "/w/a.rs" }],
            "aggregatedOutput": "x\n",
        });
        let shown = shown(&item, true, "/w");
        let [Row { id, what: What::Ran(ran), .. }] = &shown[..] else { panic!("{shown:?}") };
        let Ran { title, detail, state, folder, icon, .. } = ran;
        assert_eq!(icon, "file");
        assert_eq!((id.as_str(), title.as_str(), detail.as_str()), ("c1", "Read a.rs", "cat a.rs"));
        assert_eq!((*state, folder), (RunState::Failed, &None));
    }

    #[test]
    fn words_of_helpers_begin_at_their_top_and_go_to_their_end() {
        let long = |first: &str| format!("{first}\n\n{}The end.", "- A point.\n\n".repeat(900));
        let (order, report) = (long("Check the shop."), long("All is well."));
        let call = |tool: &str, prompt: Value, states: Value| {
            let item = json!({ "id": "h", "type": "collabAgentToolCall", "tool": tool,
                "status": "completed", "prompt": prompt, "agentsStates": states });
            let Row { what: What::Ran(ran), whole, .. } = shown(&item, true, "/w").remove(0) else {
                panic!()
            };
            assert!(ran.detail.is_empty());
            (ran, whole)
        };
        let reported = json!({ "h1": { "status": "completed", "message": report } });
        let begun = json!({ "h1": { "status": "running", "message": null } });
        for (tool, prompt, states, all) in [
            ("spawnAgent", json!(order), begun.clone(), &order),
            ("wait", Value::Null, reported, &report),
        ] {
            let (ran, whole) = call(tool, prompt, states);
            assert!(ran.words && ran.more && ran.output.ends_with("- A point."));
            assert!(all.starts_with(&ran.output));
            assert_eq!(whole.as_ref(), Some(all));
        }
        // A command that prints much can take the place of a long one, a short one takes none.
        let (ran, whole) = call("spawnAgent", json!("Go on."), begun);
        assert_eq!((ran.output.as_str(), ran.more, whole), ("Go on.", false, None));
        // Many a model says neither.
        let (ran, whole) = call("wait", Value::Null, json!({}));
        assert_eq!((ran.output.as_str(), ran.more, whole), ("", false, None));
    }

    #[test]
    fn a_file_that_goes_is_not_one_to_open() {
        let shown = |status: &str| {
            let change =
                json!({ "path": "/w/five.txt", "kind": { "type": "delete" }, "diff": "5" });
            let item = json!({ "type": "fileChange", "status": status, "changes": [change] });
            let What::Ran(ran) = changes("f", &item, "/w").remove(0).what else { panic!() };
            (ran.title, ran.output)
        };
        assert_eq!(shown("completed"), ("Delete five.txt".into(), "5".into()));
        assert_eq!(shown("declined"), ("Delete five.txt".into(), String::new()));
    }

    #[test]
    fn a_status_that_is_new_is_not_taken_for_a_good_one() {
        let ran = |status: &str| {
            let item = json!({
                "id": "c1", "type": "commandExecution", "status": status, "command": "make",
                "cwd": "/w", "commandActions": [], "aggregatedOutput": "",
            });
            match &shown(&item, true, "/w")[..] {
                [Row { what: What::Ran(Ran { state, .. }), .. }] => *state,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(ran("completed"), RunState::Good);
        assert_eq!(ran("timedOut"), RunState::Unknown);
    }

    #[test]
    fn reads_an_answer_to_a_question_as_words() {
        let text = format!(
            "{REPLY}\n[{{\"answer\":\"Pear\",\"question\":\"Which?\"}}]\n</send_user_message_question_reply>"
        );
        let item = json!({ "id": "u", "type": "userMessage", "content": [{ "type": "text", "text": text }] });
        assert_eq!(
            shown(&item, true, "/")[0].what,
            What::Said(Said { text: "Pear".into(), files: Vec::new() })
        );
    }
}

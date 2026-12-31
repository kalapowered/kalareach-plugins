// SPDX-License-Identifier: Apache-2.0

//! The tool calls of a turn that goes on, what a command prints while it runs, and which files all
//! of them may make.

use crate::api::Api;
use crate::follow::{Follow, News};
use crate::items::{self, Tool};
use kr_plugin::api::{Command, Made, Written};
use kr_plugin::path;
use kr_plugin::sync::mpsc;
use kr_plugin::task::AbortHandle;
use kr_plugin::time::{Duration, Instant, now, sleep};
use serde_json::{Value, json};

/// How often the output of a running command is read.
const OUTPUT_EVERY: Duration = Duration::from_millis(700);
/// The most of a running command's output that is kept.
const OUTPUT: usize = 256 * 1024;

/// A tool call that goes on.
pub struct Call {
    /// The id of its row.
    pub row: String,
    name: String,
    pub input: Value,
    pub metadata: Value,
    pub started: Option<Instant>,
    /// When it had its input and began to run, by the clock.
    began: u64,
    /// Reads its output while it runs.
    watch: Option<AbortHandle>,
}

impl Call {
    pub fn new(row: String, name: &str, began: u64) -> Call {
        let (input, metadata) = (Value::Null, Value::Null);
        Call { row, name: name.to_owned(), input, metadata, started: None, began, watch: None }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if let Some(watch) = self.watch.take() {
            watch.abort();
        }
    }
}

impl Follow {
    /// Puts a call as it stands.
    fn show(&self, id: &str, status: &str, content: &Value, error: &Value) {
        let folder = self.folder();
        let Some(call) = self.calls.get(id) else { return };
        let tool = Tool {
            id: &call.row,
            name: &call.name,
            input: &call.input,
            status,
            content,
            metadata: &call.metadata,
            error,
        };
        let took = call.started.map(|at| at.elapsed().as_millis() as u64);
        for (id, what) in items::tool(&tool, &folder, took) {
            self.cx.put(id, what);
        }
    }

    /// The call has its input, or says more about where it is.
    pub fn running(&mut self, kind: &str, data: &Value) {
        let id = data["id"].as_str().unwrap_or_default();
        let api = self.shared.api().map(|api| api.in_folder(&self.folder()));
        let Some(call) = self.calls.get_mut(id) else { return };
        if kind == "session.tool.called" {
            call.input = data["input"].clone();
            call.began = now();
            self.cx.line(items::doing(&call.name, &call.input));
        } else {
            call.metadata = data["metadata"].clone();
        }
        if let (Some(shell), Some(api), None) =
            (data["metadata"]["shellID"].as_str(), api, &call.watch)
        {
            let watch = watch(api, shell.to_owned(), id.to_owned(), self.news.clone());
            call.watch = Some(self.tasks.spawn(watch));
        }
        self.show(id, "running", &Value::Null, &Value::Null);
    }

    /// More output from a command that runs.
    pub fn output(&mut self, id: &str, output: String, new: &str) {
        self.look_for_links(new);
        let content = json!([{ "type": "text", "text": output }]);
        self.show(id, "running", &content, &Value::Null);
        if let Some(call) = self.calls.get(id) {
            self.shared.state().outputs.insert(call.row.clone(), output);
        }
    }

    /// Whatever runs has ended with its server, which says nothing of it any more.
    pub fn cut_off(&mut self) {
        let calls: Vec<_> =
            self.calls.iter().map(|(id, call)| (id.clone(), call.row.clone())).collect();
        for (id, row) in calls {
            let printed = self.shared.state().outputs.remove(&row).unwrap_or_default();
            let content = json!([{ "type": "text", "text": printed }]);
            self.show(&id, "error", &content, &json!({ "type": "aborted" }));
        }
        self.calls.clear();
    }

    pub fn ended(&mut self, data: &Value, status: &str) {
        let id = data["id"].as_str().unwrap_or_default();
        let Some(call) = self.calls.get_mut(id) else { return };
        if !data["metadata"].is_null() {
            call.metadata = data["metadata"].clone();
        }
        // A command that was turned down ran nothing. One that was stopped had output.
        if (status == "completed" || call.watch.is_some())
            && let Some(turn) = &mut self.making
        {
            name_files(turn, &call.name, &call.input, &call.metadata, call.began);
        }
        self.shared.state().outputs.remove(&call.row);
        self.look_for_links(&items::words(&data["content"]));
        self.show(id, status, &data["content"], &data["error"]);
        self.calls.remove(id);
    }
}

/// Reads what a running command has printed, as it prints it.
async fn watch(api: Api, shell: String, call: String, news: mpsc::UnboundedSender<News>) {
    let (mut output, mut cursor) = (String::new(), 0);
    loop {
        sleep(OUTPUT_EVERY).await;
        let path = format!("/api/shell/{shell}/output?cursor={cursor}");
        let Ok(more) = api.get_here(&path).await else { return };
        let text = more["output"].as_str().unwrap_or_default();
        cursor = more["cursor"].as_u64().unwrap_or(cursor);
        if text.is_empty() {
            continue;
        }
        // With the start of its first line, which can be that of an address.
        let from = output.rfind('\n').map_or(0, |end| end + 1);
        output.push_str(text);
        let new = output[from..].to_owned();
        if output.len() > OUTPUT {
            let mut cut = output.len() - OUTPUT;
            while !output.is_char_boundary(cut) {
                cut += 1;
            }
            output.drain(..cut);
        }
        let news = news.send(News::Output { call: call.clone(), output: output.clone(), new });
        if news.is_err() {
            return;
        }
    }
}

/// When a call of a conversation that is read began.
pub fn began(content: &Value) -> u64 {
    let time = &content["time"];
    time["ran"].as_u64().or_else(|| time["created"].as_u64()).unwrap_or_else(now)
}

/// A command, or a script that was written, may make the files that it names. What was written
/// shows already.
pub fn name_files(turn: &mut Made, tool: &str, input: &Value, metadata: &Value, at: u64) {
    let text = |key: &str| input[key].as_str();
    let folder = turn.folder.clone();
    let full = |path: &str| path::here().join(&folder, path);
    let mut wrote = |path: &str, text: String| {
        turn.has_written(Written { path: full(path), text, at });
        turn.shown.push(full(path));
    };
    match tool {
        "shell" => {
            let command = text("command").unwrap_or_default().to_owned();
            let folder = text("workdir").map_or_else(|| folder.clone(), full);
            turn.has_run(Command { command, shell: None, folder, at });
        }
        "write" => {
            let path = text("path").or_else(|| text("filePath")).unwrap_or_default();
            wrote(path, text("content").unwrap_or_default().to_owned());
        }
        _ => {
            for file in metadata["files"].as_array().into_iter().flatten() {
                let patch = file["patch"].as_str().unwrap_or_default();
                wrote(file["file"].as_str().unwrap_or_default(), added(patch));
            }
        }
    }
}

/// The lines that a patch adds.
fn added(patch: &str) -> String {
    let lines = patch.lines().filter(|line| !line.starts_with("+++"));
    lines.filter_map(|line| line.strip_prefix('+')).map(|line| format!("{line}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shapes that OpenCode 2 gives for its tools.
    #[test]
    fn a_turn_names_what_its_commands_and_scripts_make() {
        let _kr = crate::begun();
        let mut turn = Made { folder: "/w".into(), ..Made::default() };
        let write = json!({ "path": "/w/plot.py", "content": "savefig('chart.png')" });
        name_files(&mut turn, "write", &write, &Value::Null, 1);
        let patch =
            "--- plot.py\n+++ plot.py\n@@ -1 +1 @@\n-savefig('chart.png')\n+savefig('bars.png')";
        let files = json!({ "files": [{ "file": "plot.py", "patch": patch }] });
        name_files(&mut turn, "edit", &Value::Null, &files, 2);
        let shell = json!({ "command": "python3 ../plot.py a.pdf", "workdir": "out" });
        name_files(&mut turn, "shell", &shell, &Value::Null, 3);
        let wrote: Vec<_> =
            turn.wrote.iter().map(|one| (one.path.as_str(), one.text.as_str(), one.at)).collect();
        let (first, second) = ("savefig('chart.png')", "savefig('bars.png')\n");
        assert_eq!(wrote, [("/w/plot.py", first, 1), ("/w/plot.py", second, 2)]);
        let ran = &turn.ran[0];
        assert_eq!((ran.command.as_str(), ran.at), ("python3 ../plot.py a.pdf", 3));
        assert_eq!(ran.folder, "/w/out");
        assert_eq!(turn.shown, ["/w/plot.py", "/w/plot.py"]);
        assert_eq!(began(&json!({ "time": { "ran": 1000, "completed": 2000 } })), 1000);
    }
}

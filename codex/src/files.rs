// SPDX-License-Identifier: Apache-2.0

//! What a turn wrote, ran and showed, as far as the files go that it made. `kr` finds them in it.

use crate::items;
use kr_plugin::api::{Command, Made, Written};
use serde_json::Value;
use std::collections::HashMap;

/// A turn that goes on, or that is over.
#[derive(Default)]
pub struct Turn {
    /// When it was seen to begin, in milliseconds, or 0 where it wasn't.
    pub since: u64,
    pub made: Made,
    /// When each item began that isn't over, by its id.
    pub began: HashMap<String, u64>,
}

impl Turn {
    pub fn completed(&mut self, item: &Value, folder: &str) {
        let began = item["id"].as_str().and_then(|id| self.began.remove(id));
        note(&mut self.made, item, folder, began);
    }
}

/// `began`: when the item did. Without that, a file that it made can't be told from one that it
/// read, so what it names doesn't count.
pub fn note(made: &mut Made, item: &Value, folder: &str, began: Option<u64>) {
    match item["type"].as_str().unwrap_or_default() {
        "agentMessage" => {
            made.reply.push_str(item["text"].as_str().unwrap_or_default());
            made.reply.push('\n');
        }
        // One that failed shows nothing, so a command may still make the file.
        "fileChange" if item["status"] == "completed" => {
            for change in item["changes"].as_array().into_iter().flatten() {
                let Some(path) = change["path"].as_str().map(str::to_owned) else { continue };
                if let (Some(text), Some(at)) = (change["diff"].as_str(), began) {
                    let kind = change["kind"]["type"].as_str().unwrap_or_default();
                    let text = added(&items::diff(kind, text));
                    made.wrote.push(Written { path: path.clone(), text, at });
                }
                made.shown.push(path);
            }
        }
        "commandExecution" => {
            let folder = item["cwd"].as_str().unwrap_or(folder).to_owned();
            if let (Some(line), Some(at)) = (item["command"].as_str(), began) {
                let (shell, command) = items::in_shell(line).unzip();
                let command = command.unwrap_or_else(|| line.to_owned());
                made.ran.push(Command { command, shell, folder, at });
            }
        }
        "imageView" => made.shown.extend(item["path"].as_str().map(str::to_owned)),
        "imageGeneration" => made.shown.extend(item["savedPath"].as_str().map(str::to_owned)),
        _ => {}
    }
}

/// The lines that a unified diff adds.
fn added(diff: &str) -> String {
    let added = diff.lines().filter(|line| !line.starts_with("+++ "));
    added.filter_map(|line| line.strip_prefix('+')).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_turn_names_what_its_commands_and_scripts_make() {
        let change = |kind: &str, diff: &str| {
            let change = json!({ "path": "/w/plot.py", "kind": { "type": kind }, "diff": diff });
            json!({ "type": "fileChange", "status": "completed", "changes": [change] })
        };
        let items = [
            change("add", "savefig('chart.png')\n"),
            change("update", "@@ -1 +1 @@\n-savefig('chart.png')\n+savefig('bars.png')\n"),
            change("delete", "savefig('gone.png')\n"),
            // As Codex writes it where the script has both kinds of quotes.
            json!({ "type": "commandExecution", "cwd": "/w/out",
                    "command": "/bin/zsh -lc \"cat > p.py <<'PY'\nsave(\\\"a.pdf\\\")\nPY\npython3 ../plot.py\"" }),
        ];
        let mut made = Made::default();
        items.iter().for_each(|item| note(&mut made, item, "/w", Some(1000)));
        let wrote: Vec<_> = made.wrote.iter().map(|one| (&*one.path, &*one.text)).collect();
        let (first, second) = ("savefig('chart.png')", "savefig('bars.png')");
        assert_eq!(wrote, [("/w/plot.py", first), ("/w/plot.py", second), ("/w/plot.py", "")]);
        let ran = &made.ran[0];
        let script = "cat > p.py <<'PY'\nsave(\"a.pdf\")\nPY\npython3 ../plot.py";
        assert_eq!((&*ran.command, &*ran.folder, ran.at), (script, "/w/out", 1000));
        assert_eq!(ran.shell.as_deref(), Some("zsh"));
        // Without its time, what a command names may have been there before.
        let mut made = Made::default();
        note(&mut made, &items[3], "/w", None);
        assert!(made.ran.is_empty());
    }
}

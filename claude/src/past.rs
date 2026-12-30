// SPDX-License-Identifier: Apache-2.0

//! The earlier conversations in the same folder, for "Resume": the other transcripts beside the
//! one that is followed.

use kr_plugin::api::talk::Choice;
use kr_plugin::text::short;
use kr_plugin::time::now;
use kr_plugin::{fs, path};
use serde_json::Value;

const MOST: usize = 15;
/// How much of each end of a transcript is read for its title.
const END: u32 = 32 * 1024;

pub async fn conversations(current: &str) -> Vec<Choice> {
    let paths = path::here();
    let Some(folder) = paths.parent(current) else { return Vec::new() };
    let mut found = fs::list(folder).await.unwrap_or_default();
    let name = paths.name(current);
    found.retain(|file| {
        paths.extension(&file.name) == Some("jsonl") && Some(file.name.as_str()) != name
    });
    found.sort_unstable_by(|a, b| (b.changed, &b.name).cmp(&(a.changed, &a.name)));
    let mut past = Vec::new();
    for file in found {
        if past.len() == MOST {
            break;
        }
        let Some(id) = paths.stem(&file.name) else { continue };
        if let Some(name) = title(&paths.join(folder, &file.name), file.size).await {
            past.push(Choice { id: id.to_owned(), name, detail: ago(file.changed) });
        }
    }
    past
}

/// The name that the person or Claude Code gave it, or else its first message.
async fn title(path: &str, length: u64) -> Option<String> {
    let last = records(path, length.saturating_sub(END.into())).await?;
    for (kind, field) in [("custom-title", "customTitle"), ("ai-title", "aiTitle")] {
        let named = last.iter().rev().find(|record| record["type"] == kind);
        if let Some(name) = named.and_then(|record| record[field].as_str()) {
            return Some(short(name, 80));
        }
    }
    let first = records(path, 0).await?.into_iter().find_map(|record| {
        let typed = record["type"] == "user" && record["isMeta"] != true;
        let text = record["message"]["content"].as_str().filter(|_| typed)?;
        (!text.starts_with('<') && !text.starts_with('[')).then(|| short(text, 80))
    });
    first.filter(|text| !text.is_empty())
}

/// The records in a piece of a transcript, without those that are cut by its ends.
async fn records(path: &str, from: u64) -> Option<Vec<Value>> {
    let (_, bytes) = fs::read_part(path, from, END).await.ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
}

fn ago(at: u64) -> String {
    let minutes = now().saturating_sub(at) / 60_000;
    match minutes {
        0..=1 => "just now".to_owned(),
        2..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        1440..=2879 => "yesterday".to_owned(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

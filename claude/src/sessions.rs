// SPDX-License-Identifier: Apache-2.0

//! What each Claude Code process writes down about itself, in `sessions/<pid>.json` of its settings
//! folder. It is how the two halves of a conversation that moved into the background are told to
//! belong together. A version that writes it otherwise is left alone.

use kr_plugin::{fs, path};
use serde::Deserialize;

/// It has a few hundred bytes.
const MOST: u64 = 64 * 1024;

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Process {
    /// The background job that it runs.
    pub job_id: Option<String>,
    /// The background job that its conversation moved into. It stays to show it.
    pub parked_job_id: Option<String>,
    /// What the conversation is called, in the list and on the line above the prompt.
    pub name: Option<String>,
    /// "busy", "waiting", "shell" for a command in the background, or "idle". It is "busy" at rest
    /// too while a subagent works in the background.
    pub status: Option<String>,
    /// The folder that it works in.
    pub cwd: Option<String>,
    /// The conversation that it is in.
    pub session_id: Option<String>,
}

pub async fn of(config: &str, pid: u32) -> Option<Process> {
    let paths = path::here();
    let file = paths.join(&paths.join(config, "sessions"), &format!("{pid}.json"));
    serde_json::from_slice(&fs::read(&file, MOST).await.ok()?).ok()
}

// SPDX-License-Identifier: Apache-2.0

//! Codex's sandbox on Windows. Until it is set up, Codex asks before every change. Its screen offers
//! the setup only with a server of its own, which ours isn't, so a phone offers it here.

use crate::shared::{Refused, Shared};
use kr_plugin::api::talk::{AskWhat, Choice, Question};
use kr_plugin::api::{On, Os};
use kr_plugin::path;
use serde_json::{Value, json};

/// The card's key and its question.
pub const ID: &str = "sandbox";
/// The two answers, by the ids that a phone sends back.
pub const SET_UP: &str = "set-up";
pub const NOT_NOW: &str = "not-now";

/// Kept after "Not now": the card isn't shown again, on this computer.
const DECLINED: &str = "sandbox-not-now";

pub fn decline(shared: &Shared) {
    shared.cx.keep(DECLINED, Some("yes".to_owned()));
}

/// How the sandbox can be set up, where it isn't.
#[derive(Clone, Copy, PartialEq)]
pub struct Missing {
    /// Only the way with an administrator is allowed: Windows asks at the computer.
    pub admin: bool,
}

/// Whether Codex's sandbox isn't set up, for a conversation that would use one. Only Windows has one
/// that has to be.
pub async fn missing(shared: &Shared, settings: &Value, folder: &str) -> Option<Missing> {
    // A person who took the sandbox away chose so. A later change arrives as "sandboxPolicy".
    let now = settings["sandboxPolicy"]["type"].as_str().or(settings["sandbox"]["type"].as_str());
    if path::here().0 != Os::Windows || now == Some("dangerFullAccess") {
        return None;
    }
    let ready = shared.read("windowsSandbox/readiness", Value::Null).await.ok()?;
    if ready["status"] != "notConfigured" {
        return None;
    }
    // The server says how things were when it started. Set up since, here or at the desk, it is
    // in the config.
    let read = shared.read("config/read", json!({ "cwd": folder })).await.ok()?;
    if !read["config"]["windows"]["sandbox"].is_null() {
        return None;
    }
    let allowed = shared.read("configRequirements/read", Value::Null).await.unwrap_or_default();
    let allowed = &allowed["requirements"]["allowedWindowsSandboxImplementations"];
    let admin = allowed.as_array().is_some_and(|ways| !ways.iter().any(|way| way == "unelevated"));
    Some(Missing { admin })
}

/// What a person agrees to, said before they do, on the card and at the button.
pub fn explanation(missing: Missing) -> String {
    let way = if missing.admin {
        "Windows may ask at the computer."
    } else {
        "This sets up the one without an administrator, which protects less."
    };
    format!(
        "Codex asks before every change until its sandbox is set up. {way} Codex can then change \
         project files and run commands in the sandbox without asking, also in later \
         conversations at this computer."
    )
}

/// The card, unless the person said "Not now" before.
pub async fn card(shared: &Shared, missing: Missing) -> Option<AskWhat> {
    if shared.cx.kept(DECLINED).await.is_some() {
        return None;
    }
    let choice =
        |id: &str, name: &str| Choice { id: id.into(), name: name.into(), detail: String::new() };
    let question = Question {
        id: ID.into(),
        text: explanation(missing),
        choices: vec![choice(SET_UP, "Set up"), choice(NOT_NOW, "Not now")],
        many: false,
        free: false,
        secret: false,
    };
    Some(AskWhat::Question { questions: vec![question] })
}

/// Has Codex set its sandbox up, in the folder of the conversation that is on the screen now. It
/// says later how that went.
pub async fn set_up(shared: &Shared, on: On, missing: Missing) -> Result<(), Refused> {
    let folder = {
        let mut state = shared.state();
        // A second tap while it is at it.
        if std::mem::replace(&mut state.setting_up, true) {
            return Ok(());
        }
        let thread = state.thread.as_ref();
        thread.and_then(|thread| thread.settings["cwd"].as_str()).unwrap_or_default().to_owned()
    };
    let mode = if missing.admin { "elevated" } else { "unelevated" };
    let params = json!({ "mode": mode, "cwd": folder });
    let started = shared.call(on, "windowsSandbox/setupStart", params).await.map(drop);
    // Codex says how it went, also where its reply was lost.
    if started.as_ref().is_err_and(|refused| !refused.unsure()) {
        shared.state().setting_up = false;
    }
    started
}

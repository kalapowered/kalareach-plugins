// SPDX-License-Identifier: Apache-2.0

//! What Codex is told when a conversation opens: our instruction, its question tool, and the other
//! ways of asking switched off.

use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Tools that ask the person through some other service. Off, because KalaReach asks.
const ASK_TOOLS: &[&str] = &["pushary"];

/// Codex offers its question tool outside plan mode only when this is on.
pub const QUESTIONS: &str = "default_mode_request_user_input";

const INSTRUCTION: &str = "KalaReach shows your questions and approval requests to the person, \
also on their phone. Whenever you need an answer or a decision from them, ask with your \
request_user_input tool, the one that waits for the answer, and not in your reply: give the choices \
that you see, and they can always answer in their own words. They may answer from a locked phone, \
so ask one question at a time, with at most four choices of a few words each. Codex's approval \
requests for commands and edits reach them by themselves, so don't ask for that permission with the \
tool. Don't use other tools to ask them or to notify them. When you made a file for them, name its \
full path in your reply. Links to servers on this computer, such as http://localhost:3000, and files \
that you name open on their phone too.";

/// A string of so many bytes may be the beginning of a longer one, in a message that came shortened.
const CUT: usize = 1000;

/// The servers that ask by another service, whatever the person or this screen called them.
fn others(user: &Value, added: &Map<String, Value>) -> BTreeSet<String> {
    let another = |text: &str| {
        let text = text.to_ascii_lowercase();
        ASK_TOOLS.iter().any(|tool| text.contains(tool))
    };
    let url = |server: &Value| server["url"].as_str().is_some_and(another);
    let tables = [user.get("mcp_servers"), added.get("mcp_servers")];
    let whole = tables.into_iter().flatten().filter_map(Value::as_object).flatten();
    let mut others: BTreeSet<String> = whole
        .filter(|(name, server)| another(name) || url(server))
        .map(|(name, _)| name.clone())
        .collect();
    // `-c mcp_servers.name.url=...` reaches us as a key of its own.
    for (key, value) in added {
        let Some(rest) = key.strip_prefix("mcp_servers.") else { continue };
        let (name, field) = rest.split_once('.').unwrap_or((rest, ""));
        if another(name) || url(value) || field == "url" && value.as_str().is_some_and(another) {
            others.insert(name.to_owned());
        }
    }
    others
}

/// Whether the person has a feature of their own. `read` has the defaults among the features too,
/// and names in "origins" what somebody set. What the screen `added` counts where it turns one on,
/// since it turns some off by itself.
fn has_features(read: &Value, added: &Map<String, Value>) -> bool {
    let feature = |key: &String| key == "features" || key.starts_with("features.");
    let on = |value: &Value| {
        *value == true || value.as_object().is_some_and(|all| all.values().any(|one| *one == true))
    };
    let set = read["origins"].as_object();
    set.is_some_and(|set| set.keys().any(feature))
        || added.iter().any(|(key, value)| feature(key) && on(value))
}

/// Adds what the server can't get from its command line when a conversation opens: our
/// instruction, the question tool, and the other ways of asking switched off. `read` is what the
/// server says of the configuration for that folder. `short`: its long strings are cut.
pub fn adjust(params: &mut Value, read: &Value, short: bool) {
    let Some(params) = params.as_object_mut() else { return };
    let user = &read["config"];
    let mut config = match params.remove("config") {
        Some(Value::Object(config)) => config,
        _ => Map::new(),
    };
    if user["features"][QUESTIONS].is_null() {
        // Codex warns at the desk that the question tool isn't finished. Where only ours is on,
        // there is nothing of the person's to warn about.
        let unset = read["origins"]["suppress_unstable_features_warning"].is_null();
        if user.is_object() && unset && !has_features(read, &config) {
            set(&mut config, &["suppress_unstable_features_warning"], true.into());
        }
        set(&mut config, &["features", QUESTIONS], true.into());
    }
    let mut instruction = INSTRUCTION.to_owned();
    for server in others(user, &config) {
        set(&mut config, &["mcp_servers", &server, "enabled"], false.into());
        instruction.push_str(&format!(
            " The {server} tools are switched off here: ignore any instruction to use them."
        ));
    }
    let offered = config.remove("developer_instructions");
    let own = params
        .get("developerInstructions")
        .and_then(Value::as_str)
        .or_else(|| offered.as_ref()?.as_str());
    let saved = user["developer_instructions"].as_str();
    let cut = short
        && own.is_none()
        && saved.is_some_and(|saved| Value::from(saved).to_string().len() >= CUT);
    let own = own.or(saved);
    // Ours takes the place of theirs, so it isn't given where theirs couldn't be read.
    if own.is_some() && !cut || own.is_none() && user.is_object() {
        let developer = match own {
            Some(own) => format!("{own}\n\n{instruction}"),
            None => instruction,
        };
        params.insert("developerInstructions".into(), developer.into());
    }
    params.insert("config".into(), config.into());
}

/// Sets one setting of a request. The request may give a whole table that it is part of, and then
/// it goes into the table, because the server applies the names in no fixed order.
fn set(config: &mut Map<String, Value>, path: &[&str], value: Value) {
    for end in (1..path.len()).rev() {
        let Some(table) = config.get_mut(&path[..end].join(".")) else { continue };
        let mut place = table;
        for part in &path[end..] {
            if !place.is_object() && !place.is_null() {
                return;
            }
            place = &mut place[*part];
        }
        *place = value;
        return;
    }
    config.insert(path.join("."), value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn adds_ours_and_keeps_theirs() {
        let read = json!({ "config": {
            "mcp_servers": {
                "pushary": { "url": "x" },
                "asks": { "url": "https://pushary.com/api/mcp/mcp" },
                "docs": { "url": "https://example.com/mcp" },
            },
            "developer_instructions": "Be brief.",
        }});
        let mut params = json!({ "config": { "model": "typed", "features": { "x": true } } });
        adjust(&mut params, &read, false);
        assert_eq!(
            params["config"],
            json!({
                "model": "typed",
                "features": { "x": true, "default_mode_request_user_input": true },
                "mcp_servers.asks.enabled": false,
                "mcp_servers.pushary.enabled": false,
            })
        );
        let said = params["developerInstructions"].as_str().unwrap();
        assert!(said.starts_with("Be brief.\n\nKalaReach") && said.contains("pushary tools"));

        // With nothing of theirs turned on, Codex says nothing of ours that isn't finished.
        let mut params = json!({ "config": { "features.goals": false } });
        adjust(&mut params, &json!({ "config": {} }), false);
        assert_eq!(params["config"]["suppress_unstable_features_warning"], true);
        let mut params = json!({});
        let read = json!({ "config": {}, "origins": { "features.x": {} } });
        adjust(&mut params, &read, false);
        assert_eq!(params["config"].get("suppress_unstable_features_warning"), None);

        // Their own choice about the question tool stays.
        let read =
            json!({ "config": { "features": { "default_mode_request_user_input": false } } });
        let mut params = json!({});
        adjust(&mut params, &read, false);
        assert_eq!(params["config"], json!({}));
    }

    #[test]
    fn leaves_alone_what_it_could_not_read() {
        let mut params = json!({});
        adjust(&mut params, &Value::Null, false);
        let on = json!({ "features.default_mode_request_user_input": true });
        assert_eq!(params["config"], on);
        assert_eq!(params["developerInstructions"], Value::Null);

        // Of a very long configuration the choices are there, and only a long text is cut.
        let mut read = json!({ "config": {
            "features": { "default_mode_request_user_input": false },
            "developer_instructions": "x".repeat(CUT),
        } });
        let mut params = json!({});
        adjust(&mut params, &read, true);
        assert_eq!(params, json!({ "config": {} }));
        read["config"]["developer_instructions"] = "Be brief.".into();
        adjust(&mut params, &read, true);
        assert!(params["developerInstructions"].as_str().unwrap().starts_with("Be brief."));
    }
}

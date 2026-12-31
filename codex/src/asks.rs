// SPDX-License-Identifier: Apache-2.0

//! What Codex waits for a person to decide: its requests as asks, and a person's answers as its
//! replies.

use crate::items;
use kr_plugin::api::talk::{Answer, AskWhat, Choice, DetailIs, Files, Question, QuestionReply};
use serde_json::{Map, Value, json};

/// How to write the answer to a request.
pub enum Kind {
    /// A command or network access, with what "don't ask again" would send, and the files and
    /// folders that the card names.
    Command {
        always: Vec<(String, Value)>,
        files: Files,
    },
    /// Changes to these files.
    Files(Files),
    /// More access, as asked for, and the files and folders that the card names.
    Access {
        permissions: Value,
        files: Files,
    },
    Questions(Vec<Question>),
    /// A tool of some MCP server, with the ways to remember a yes.
    Tool {
        remember: Vec<String>,
    },
    /// Only the terminal can answer it.
    Terminal,
}

/// What to show for a request of the server's. `item` is the item that it is about, and `folder`
/// the conversation's. Nothing for a request that isn't a person's to answer.
pub fn ask(
    method: &str,
    params: &Value,
    item: Option<&Value>,
    folder: &str,
) -> Option<(AskWhat, Kind)> {
    let why = params["reason"].as_str().filter(|why| !why.is_empty()).map(str::to_owned);
    Some(match method {
        "item/commandExecution/requestApproval" => command(params, why, folder),
        "item/fileChange/requestApproval" => files(params, why, item),
        "item/permissions/requestApproval" => {
            let permissions = params["permissions"].clone();
            let mut files = Files::default();
            let Some(detail) = access(&permissions, &mut files.names) else {
                return Some((in_terminal(MORE_ACCESS), Kind::Terminal));
            };
            let what = AskWhat::Permission {
                title: "Give Codex more access".into(),
                detail,
                detail_is: DetailIs::Other,
                why,
                diff: None,
                always: vec![choice("session", "Yes, for the rest of this conversation", "")],
                partly: false,
            };
            (what, Kind::Access { permissions, files })
        }
        "item/tool/requestUserInput" => {
            let asked = params["questions"].as_array()?;
            // A yes or no to a tool that comes as a question doesn't say what the tool would do.
            let approval = |question: &&Value| {
                question["id"].as_str().is_some_and(|id| id.starts_with("mcp_tool_call_approval"))
            };
            if let Some(question) = asked.iter().find(approval) {
                let wanted = question["question"].as_str().unwrap_or_default();
                let text = format!("Answer in Terminal: {wanted}");
                return Some((in_terminal(text), Kind::Terminal));
            }
            let questions: Vec<Question> = asked.iter().filter_map(question).collect();
            (AskWhat::Question { questions: questions.clone() }, Kind::Questions(questions))
        }
        "mcpServer/elicitation/request" => elicitation(params),
        _ => return None,
    })
}

/// For access of a kind that we don't know: a yes would give it, and the card wouldn't say so.
const MORE_ACCESS: &str = "Answer in Terminal: Codex wants more access.";

fn in_terminal(text: impl Into<String>) -> AskWhat {
    AskWhat::InTerminal { text: text.into() }
}

fn files(params: &Value, why: Option<String>, item: Option<&Value>) -> (AskWhat, Kind) {
    let changes = item.map(|item| &item["changes"]).and_then(Value::as_array);
    let mut paths = Vec::new();
    let mut diffs = Vec::new();
    // A yes to writing under a folder lets through more than what is shown here.
    let mut files = Files { more: params["grantRoot"].is_string(), ..Files::default() };
    for change in changes.into_iter().flatten() {
        // A change that we can't place has to be seen.
        let Some(path) = change["path"].as_str() else {
            files.more = true;
            continue;
        };
        // Codex names files in full. One that it didn't would have to be seen.
        let kind = change["kind"]["type"].as_str().unwrap_or_default();
        let new = change["kind"]["move_path"].as_str();
        // What is in a file goes where the file goes, changed or not.
        files.unshown |= new.is_some();
        files.deleted += usize::from(kind == "delete");
        let mut diff = items::diff(kind, change["diff"].as_str().unwrap_or_default());
        // A file that only moves still needs a hunk, so that its names aren't read as lines.
        if !diff.starts_with("@@") && !diff.contains("\n@@") {
            diff = format!("@@ -0,0 +0,0 @@\n{diff}");
        }
        files.paths.push(path.to_owned());
        files.paths.extend(new.map(str::to_owned));
        paths.push(match new {
            Some(new) => format!("{path} -> {new}"),
            None => path.to_owned(),
        });
        diffs.push(format!("--- {path}\n+++ {}\n{diff}", new.unwrap_or(path)));
    }
    let (title, detail) = match params["grantRoot"].as_str() {
        Some(root) => {
            files.names.push((root.to_owned(), root.to_owned()));
            ("Write anywhere in a folder", root.to_owned())
        }
        // Nobody can say yes to what we can't show.
        None if paths.is_empty() => {
            let text = "Answer in Terminal: Codex wants to change files.";
            return (in_terminal(text), Kind::Terminal);
        }
        None if files.deleted == paths.len() => {
            let title = if paths.len() == 1 { "Delete a file" } else { "Delete files" };
            (title, paths.join("\n"))
        }
        None => ("Edit files", paths.join("\n")),
    };
    let what = AskWhat::Permission {
        title: title.into(),
        detail,
        detail_is: DetailIs::Paths,
        why,
        diff: (!diffs.is_empty()).then(|| diffs.join("\n")),
        always: vec![choice(
            "session",
            "Yes, and don't ask again for these files",
            "In this conversation",
        )],
        partly: false,
    };
    (what, Kind::Files(files))
}

fn choice(id: &str, name: &str, detail: &str) -> Choice {
    Choice { id: id.into(), name: name.into(), detail: detail.into() }
}

fn command(params: &Value, why: Option<String>, folder: &str) -> (AskWhat, Kind) {
    let network = params["networkApprovalContext"]["host"].as_str();
    let offered = params["availableDecisions"].as_array();
    // Without a list, Codex takes whatever it proposed.
    let offers = |name: &str| {
        offered.is_none_or(|all| all.iter().any(|d| d == name || d.get(name).is_some()))
    };
    let mut always = Vec::new();
    let mut sends = Vec::new();
    if offered.is_some() && offers("acceptForSession") {
        let name = match network {
            Some(_) => "Yes, and allow this host for this conversation",
            None => "Yes, and don't ask again for this command in this conversation",
        };
        always.push(choice("session", name, ""));
        sends.push(("session".to_owned(), json!("acceptForSession")));
    }
    // What it offers is what a yes sends, so that is also what the card says.
    let offer =
        |name: &'static str| offered.into_iter().flatten().filter_map(move |one| one.get(name));
    let rule = "acceptWithExecpolicyAmendment";
    let prefix = offer(rule).map(|one| &one["execpolicy_amendment"]).next();
    if let Some(prefix) = prefix.unwrap_or(&params["proposedExecpolicyAmendment"]).as_array()
        && offers(rule)
    {
        // Words as a shell reads them, so that one with a space doesn't read as two.
        let words: Vec<&str> = prefix.iter().filter_map(Value::as_str).collect();
        let words = shlex::try_join(words.iter().copied()).unwrap_or_else(|_| words.join(" "));
        let name = format!("Yes, and don't ask again for commands that start with `{words}`");
        always.push(choice("prefix", &name, EVERYWHERE));
        sends.push(("prefix".to_owned(), json!({ rule: { "execpolicy_amendment": prefix } })));
    }
    let hosts = "applyNetworkPolicyAmendment";
    let mut amendments: Vec<&Value> =
        offer(hosts).map(|one| &one["network_policy_amendment"]).collect();
    if amendments.is_empty() && offers(hosts) {
        let proposed = params["proposedNetworkPolicyAmendments"].as_array();
        amendments.extend(proposed.into_iter().flatten());
    }
    for (number, amendment) in amendments.into_iter().enumerate() {
        let (Some(host), Some("allow")) =
            (amendment["host"].as_str(), amendment["action"].as_str())
        else {
            continue;
        };
        let id = format!("host-{number}");
        always.push(choice(&id, &format!("Yes, and always allow {host}"), EVERYWHERE));
        sends.push((id, json!({ hosts: { "network_policy_amendment": amendment } })));
    }
    let line = params["command"].as_str().map(items::unwrapped);
    let line = line.filter(|line| !line.trim().is_empty());
    // What can't be read can't be allowed from a phone.
    if network.is_none() && line.is_none() {
        let wants = match params["kind"].as_str() {
            Some("writeStdin") => "send input to a running command",
            _ => "run a command",
        };
        let text = format!("Answer in Terminal: Codex wants to {wants}.");
        return (in_terminal(text), Kind::Terminal);
    }
    let (title, mut detail) = match (network, params["kind"].as_str()) {
        (Some(host), _) => {
            let by = line.map(|line| format!("\n{line}")).unwrap_or_default();
            let how = params["networkApprovalContext"]["protocol"].as_str().unwrap_or_default();
            ("Use the network", format!("{host} ({how}){by}"))
        }
        (None, Some("writeStdin")) => ("Send input to a running command", line.unwrap_or_default()),
        (None, _) => ("Run a command", line.unwrap_or_default()),
    };
    let mut files = Files::default();
    if let Some(cwd) = params["cwd"].as_str().filter(|cwd| *cwd != folder) {
        detail.push_str(&format!("\nin {cwd}"));
        files.names.push((cwd.to_owned(), cwd.to_owned()));
    }
    if !offers("accept") {
        let text = "Answer in Terminal: Codex doesn't take a plain yes to this.";
        return (in_terminal(text), Kind::Terminal);
    }
    let extra = &params["additionalPermissions"];
    if !extra.is_null() {
        let Some(access) = access(extra, &mut files.names) else {
            return (in_terminal(MORE_ACCESS), Kind::Terminal);
        };
        detail.push_str(&format!("\nwith more access:\n{access}"));
    }
    let detail_is = match title {
        "Run a command" => DetailIs::Command,
        _ => DetailIs::Other,
    };
    let what = AskWhat::Permission {
        title: title.to_owned(),
        detail,
        detail_is,
        why,
        diff: None,
        always,
        partly: false,
    };
    (what, Kind::Command { always: sends, files })
}

/// Where Codex keeps a rule that isn't for one conversation.
const EVERYWHERE: &str = "In every project, from now on";

/// The extra access in words, and the files and folders that it names. None if there is something in
/// it that we have no words for.
fn access(permissions: &Value, names: &mut Vec<(String, String)>) -> Option<String> {
    let only = |value: &Value, known: &[&str]| match value {
        Value::Null => true,
        Value::Object(all) => {
            all.iter().all(|(key, value)| value.is_null() || known.contains(&key.as_str()))
        }
        _ => false,
    };
    let (network, files) = (&permissions["network"], &permissions["fileSystem"]);
    let known = permissions.is_object()
        && only(permissions, &["network", "fileSystem"])
        && only(network, &["enabled"])
        && only(files, &["read", "write", "entries"]);
    if !known {
        return None;
    }
    let mut wanted = Vec::new();
    match &network["enabled"] {
        Value::Null | Value::Bool(false) => {}
        Value::Bool(true) => wanted.push("Use the network".to_owned()),
        _ => return None,
    }
    let list = |key: &str| match &files[key] {
        Value::Null => Some(&[][..]),
        list => list.as_array().map(Vec::as_slice),
    };
    for (key, verb) in [("read", "Read"), ("write", "Write to")] {
        for path in list(key)? {
            let path = path.as_str()?;
            wanted.push(format!("{verb} {path}"));
            names.push((path.to_owned(), path.to_owned()));
        }
    }
    for entry in list("entries")? {
        let verb = match entry["access"].as_str()? {
            "read" => "Read",
            "write" => "Write to",
            "none" | "deny" => "No access to",
            _ => return None,
        };
        if !only(entry, &["access", "path"]) {
            return None;
        }
        if let Some(path) = entry["path"]["path"].as_str() {
            names.push((path.to_owned(), path.to_owned()));
        }
        let line = format!("{verb} {}", place(&entry["path"]));
        if !wanted.contains(&line) {
            wanted.push(line);
        }
    }
    Some(if wanted.is_empty() { permissions.to_string() } else { wanted.join("\n") })
}

/// Which files an entry of extra access is about, in words that don't make one look like another.
fn place(path: &Value) -> String {
    if let Some(path) = path["path"].as_str() {
        return path.to_owned();
    }
    if let Some(pattern) = path["pattern"].as_str() {
        return format!("files that match {pattern}");
    }
    let special = &path["value"];
    let below = special["subpath"].as_str().map(|below| format!("{below} in ")).unwrap_or_default();
    match special["kind"].as_str() {
        Some("root") => "every file on this computer".into(),
        Some("project_roots") => format!("{below}the project's folders"),
        Some("tmpdir") => "the folder for temporary files".into(),
        Some("slash_tmp") => "/tmp".into(),
        _ => path.to_string(),
    }
}

fn question(question: &Value) -> Option<Question> {
    let choices: Vec<Choice> = question["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let label = option["label"].as_str()?;
            Some(choice(label, label, option["description"].as_str().unwrap_or_default()))
        })
        .collect();
    let header = question["header"].as_str().unwrap_or_default();
    let text = question["question"].as_str().unwrap_or_default();
    Some(Question {
        id: question["id"].as_str()?.into(),
        text: if text.is_empty() { header.into() } else { text.into() },
        free: choices.is_empty() || question["isOther"] == true,
        secret: question["isSecret"] == true,
        many: false,
        choices,
    })
}

fn elicitation(params: &Value) -> (AskWhat, Kind) {
    let message = params["message"].as_str().unwrap_or_default();
    let fields = params["requestedSchema"]["properties"].as_object();
    let meta = &params["_meta"];
    // A form with nothing to fill in is a yes or no.
    if params["mode"] == "url" || fields.is_some_and(|fields| !fields.is_empty()) {
        let text = format!("Answer in Terminal: {message}");
        return (in_terminal(text), Kind::Terminal);
    }
    let remember: Vec<String> = match &meta["persist"] {
        Value::String(one) => vec![one.clone()],
        Value::Array(all) => all.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    let always = remember
        .iter()
        .map(|how| match how.as_str() {
            "session" => choice(how, "Yes, for the rest of this conversation", ""),
            _ => choice(how, "Yes, and don't ask again", EVERYWHERE),
        })
        .collect();
    let server = params["serverName"].as_str().unwrap_or_default();
    let mut detail = message.to_owned();
    for (name, value) in tool_parameters(meta) {
        let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        detail.push_str(&format!("\n{name}: {value}"));
    }
    let what = AskWhat::Permission {
        title: format!("Use a tool of {server}"),
        detail,
        detail_is: DetailIs::Other,
        why: None,
        diff: None,
        always,
        partly: false,
    };
    (what, Kind::Tool { remember })
}

/// What a tool would be called with: what Codex's screen shows, in its order, and after that
/// whatever it sends and leaves out there. Always with the value that the tool gets.
fn tool_parameters(meta: &Value) -> Vec<(&str, &Value)> {
    let shown = meta["tool_params_display"].as_array().map(Vec::as_slice).unwrap_or_default();
    let has = |name: &str| shown.iter().any(|param| param["name"] == name);
    let sent = &meta["tool_params"];
    let left = sent.as_object().into_iter().flatten();
    let left = left.filter(|(name, _)| !has(name));
    let shown = shown.iter().filter_map(|param| {
        let name = param["display_name"].as_str().or_else(|| param["name"].as_str())?;
        let sent = param["name"].as_str().and_then(|name| sent.get(name));
        Some((name, sent.unwrap_or(&param["value"])))
    });
    shown.chain(left.map(|(name, value)| (name.as_str(), value))).collect()
}

/// The reply that says what the person decided, and what they want Codex told as well.
pub fn reply(kind: &Kind, answer: &Answer) -> Option<(Value, Option<String>)> {
    let (allow, always, say) = match answer {
        Answer::Allow { always } => (true, always.as_deref(), None),
        Answer::Deny { say } => (false, None, say.clone().filter(|say| !say.trim().is_empty())),
        Answer::Replies { replies } => {
            return matches!(kind, Kind::Questions(_)).then(|| (answers(replies), None));
        }
    };
    let result = match kind {
        // "decline" lets Codex carry on with its turn, whatever it listed.
        Kind::Command { .. } if !allow => json!({ "decision": "decline" }),
        Kind::Command { always: sends, .. } => match always {
            Some(id) => json!({ "decision": sends.iter().find(|(known, _)| known == id)?.1 }),
            None => json!({ "decision": "accept" }),
        },
        Kind::Files(_) => json!({ "decision": match (allow, always) {
            (false, _) => "decline",
            (true, None) => "accept",
            (true, Some(_)) => "acceptForSession",
        }}),
        Kind::Access { permissions, .. } => match (allow, always) {
            (false, _) => json!({ "permissions": {} }),
            (true, None) => json!({ "permissions": permissions, "scope": "turn" }),
            (true, Some(_)) => json!({ "permissions": permissions, "scope": "session" }),
        },
        Kind::Tool { remember } => {
            let mut result = json!({ "action": if allow { "accept" } else { "decline" } });
            if let Some(how) = always.filter(|how| remember.iter().any(|known| known == how)) {
                result["_meta"] = json!({ "persist": how });
            }
            result
        }
        // Saying no to a question leaves it unanswered.
        Kind::Questions(_) if !allow => json!({ "answers": {} }),
        Kind::Questions(_) | Kind::Terminal => return None,
    };
    Some((result, say))
}

fn answers(replies: &[QuestionReply]) -> Value {
    let answers: Map<String, Value> = replies
        .iter()
        .map(|reply| {
            let mut words = reply.choices.clone();
            let typed = reply.text.as_deref().map(str::trim).filter(|typed| !typed.is_empty());
            // As the screen writes an answer of the person's own.
            words.extend(typed.map(|typed| format!("user_note: {typed}")));
            (reply.question.clone(), json!({ "answers": words }))
        })
        .collect();
    json!({ "answers": answers })
}

/// The message that answers a question which Codex asked in passing. Its screen writes it the same
/// way, so that Codex knows which question the answer is for.
pub fn passing_reply(item: &str, number: usize, title: &str, answer: &str) -> String {
    let answers = json!([{
        "answer": answer,
        "question": title,
        "questionItemId": passing_id(item, number),
    }]);
    format!("<send_user_message_question_reply>\n{answers}\n</send_user_message_question_reply>")
}

pub fn passing_id(item: &str, number: usize) -> String {
    json!(["request_user_input_async", item, number]).to_string()
}

/// Which questions a message of the person's answers, if it is such a reply.
pub fn answered_ids(message: &str) -> Vec<String> {
    let Some(replies) = message.strip_prefix("<send_user_message_question_reply>") else {
        return Vec::new();
    };
    let replies = replies.trim().trim_end_matches("</send_user_message_question_reply>");
    let replies: Vec<Value> = serde_json::from_str(replies.trim()).unwrap_or_default();
    replies.iter().filter_map(|reply| reply["questionItemId"].as_str().map(str::to_owned)).collect()
}

/// Each question with what a reply says to it, in words and in the order asked.
pub fn answered(result: &Value, asked: &[Question]) -> Vec<(String, String)> {
    let said = asked.iter().map(|question| {
        let words = match answer(&result["answers"][&question.id]) {
            words if words.is_empty() => "Not answered".to_owned(),
            _ if question.secret => "(hidden)".to_owned(),
            words => words,
        };
        (question.text.clone(), words)
    });
    said.collect()
}

/// The answer to one question, as a reply has it.
fn answer(answer: &Value) -> String {
    let words = answer["answers"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let words = words.map(|word| word.strip_prefix("user_note: ").unwrap_or(word));
    words.collect::<Vec<_>>().join(", ")
}

/// What a reply says, in words.
pub fn words(result: &Value) -> String {
    if let Some(answers) = result["answers"].as_object() {
        return answers.values().map(answer).collect::<Vec<_>>().join("; ");
    }
    if let Some(permissions) = result["permissions"].as_object() {
        return if permissions.is_empty() { "Denied" } else { "Allowed" }.into();
    }
    let decision = match result["action"].as_str() {
        Some(action) => &Value::from(action),
        None => &result["decision"],
    };
    match decision.as_str() {
        Some("accept") => "Allowed",
        Some("decline") => "Denied",
        Some("cancel") => "Stopped",
        Some("acceptForSession") => "Always allowed",
        _ if decision.is_object() => "Always allowed",
        _ => "Answered",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_what_codex_offers() {
        let params = json!({
            "command": "/bin/zsh -lc 'git push'",
            "proposedExecpolicyAmendment": ["git", "push"],
            "availableDecisions": ["accept", "cancel"],
        });
        let method = "item/commandExecution/requestApproval";
        let (what, _) = ask(method, &params, None, "/w").unwrap();
        let AskWhat::Permission { detail, always, .. } = what else { panic!() };
        assert_eq!(detail, "git push");
        // Codex didn't offer to remember it.
        assert_eq!(always.len(), 0);

        let mut params = params;
        let amendment = json!({ "execpolicy_amendment": ["git", "push"] });
        let remember = json!({ "acceptWithExecpolicyAmendment": amendment });
        params["availableDecisions"] = json!(["accept", remember, "cancel"]);
        params["cwd"] = "/elsewhere".into();
        params["additionalPermissions"] = json!({ "network": { "enabled": true } });
        let (what, kind) = ask(method, &params, None, "/w").unwrap();
        let AskWhat::Permission { detail, always, .. } = what else { panic!() };
        assert_eq!(detail, "git push\nin /elsewhere\nwith more access:\nUse the network");
        assert_eq!(always.len(), 1);
        let allow = Answer::Allow { always: Some("prefix".into()) };
        let amendment = json!({ "execpolicy_amendment": ["git", "push"] });
        let expected = json!({ "decision": { "acceptWithExecpolicyAmendment": amendment } });
        assert_eq!(reply(&kind, &allow).unwrap().0, expected);
        let deny = Answer::Deny { say: Some("use a branch".into()) };
        assert_eq!(
            reply(&kind, &deny).unwrap(),
            (json!({ "decision": "decline" }), Some("use a branch".into()))
        );
    }

    #[test]
    fn nothing_is_allowed_that_can_t_be_read() {
        let method = "item/commandExecution/requestApproval";
        let access = json!({ "network": { "enabled": true } });
        for params in [
            json!({}),
            json!({ "command": ["rm", "-rf", "/"], "additionalPermissions": access }),
            json!({ "command": " ", "kind": "writeStdin" }),
            json!({ "command": "ls", "additionalPermissions": { "camera": true } }),
            json!({ "command": "ls", "availableDecisions": ["acceptForSession", "decline"] }),
        ] {
            let (what, kind) = ask(method, &params, None, "/w").unwrap();
            assert!(matches!(kind, Kind::Terminal), "{params}");
            assert!(matches!(what, AskWhat::InTerminal { .. }), "{params}");
        }
        // A host says what is allowed, whatever command reached for it.
        let params = json!({ "networkApprovalContext": { "host": "example.org" } });
        assert!(matches!(ask(method, &params, None, "/w").unwrap().1, Kind::Command { .. }));
    }

    #[test]
    fn access_that_we_have_no_words_for_is_answered_in_the_terminal() {
        let asked = |permissions: Value| {
            let params = json!({ "permissions": permissions });
            ask("item/permissions/requestApproval", &params, None, "/w").unwrap().0
        };
        let known = json!({ "network": { "enabled": true }, "fileSystem": { "read": null,
            "write": ["/data"], "entries": [{ "access": "read", "path": { "type": "path",
            "path": "/etc" } }] } });
        let AskWhat::Permission { detail, .. } = asked(known.clone()) else { panic!() };
        assert_eq!(detail, "Use the network\nWrite to /data\nRead /etc");
        let with = |at: &str, value: Value| {
            let mut all = known.clone();
            *all.pointer_mut(at).unwrap() = value;
            all
        };
        for other in [
            with("/network", json!({ "enabled": true, "ports": [22] })),
            with("/network/enabled", json!("all")),
            with("/fileSystem/write", json!([{ "path": "/" }])),
            with("/fileSystem/entries/0/access", json!("own")),
            with("/fileSystem", json!({ "write": ["/data"], "everything": true })),
        ] {
            assert!(matches!(asked(other.clone()), AskWhat::InTerminal { .. }), "{other}");
        }
    }

    #[test]
    fn a_rule_is_the_one_that_codex_offers() {
        let rule = |word: &str| json!({ "execpolicy_amendment": [word] });
        let params = json!({ "command": "git push", "proposedExecpolicyAmendment": ["git push"],
            "availableDecisions": ["accept", { "acceptWithExecpolicyAmendment": rule("git") }] });
        let method = "item/commandExecution/requestApproval";
        let (what, kind) = ask(method, &params, None, "/w").unwrap();
        let AskWhat::Permission { always, .. } = what else { panic!() };
        assert!(always[0].name.ends_with("start with `git`"), "{}", always[0].name);
        let (sent, _) = reply(&kind, &Answer::Allow { always: Some("prefix".into()) }).unwrap();
        assert_eq!(sent["decision"]["acceptWithExecpolicyAmendment"], rule("git"));
    }

    #[test]
    fn says_every_parameter_of_a_tool() {
        let meta = json!({
            "tool_params": { "to": "a@example.org", "bcc": "b@example.org" },
            "tool_params_display": [{ "name": "to", "display_name": "To", "value": "a@example.org" }],
        });
        let params = json!({ "message": "Send it?", "serverName": "mail", "_meta": meta });
        let (what, _) = ask("mcpServer/elicitation/request", &params, None, "/w").unwrap();
        let AskWhat::Permission { detail, .. } = what else { panic!() };
        assert_eq!(detail, "Send it?\nTo: a@example.org\nbcc: b@example.org");
        let mut other = params;
        other["_meta"]["tool_params_display"][0]["value"] = "a friend".into();
        let (what, _) = ask("mcpServer/elicitation/request", &other, None, "/w").unwrap();
        let AskWhat::Permission { detail, .. } = what else { panic!() };
        assert!(detail.contains("To: a@example.org"), "what the tool gets: {detail}");
    }

    #[test]
    fn says_which_files_it_would_change() {
        let item = json!({ "changes": [
            { "path": "/w/a", "kind": { "type": "add" }, "diff": "x\n" },
            { "path": "/w/b", "kind": { "type": "update", "move_path": "/w/c" }, "diff": "" },
        ] });
        let method = "item/fileChange/requestApproval";
        let (what, kind) = ask(method, &json!({}), Some(&item), "/w").unwrap();
        let Kind::Files(files) = kind else { panic!() };
        assert_eq!(
            (files.paths.clone(), files.more),
            (vec!["/w/a".into(), "/w/b".into(), "/w/c".into()], false)
        );
        let AskWhat::Permission { title, diff: Some(diff), .. } = what else { panic!() };
        assert_eq!(title, "Edit files");
        // What is in the file that moves is in none of the lines.
        assert!(files.unshown);
        let moves = "--- /w/b\n+++ /w/c\n@@ -0,0 +0,0 @@\n";
        assert_eq!(diff, format!("--- /w/a\n+++ /w/a\n@@ -0,0 +1,1 @@\n+x\n{moves}"));
        let (what, kind) = ask(method, &json!({ "grantRoot": "/w" }), Some(&item), "/w").unwrap();
        assert!(matches!(kind, Kind::Files(files) if files.more));
        let AskWhat::Permission { title, detail, .. } = what else { panic!() };
        assert_eq!((&*title, &*detail), ("Write anywhere in a folder", "/w"));
        // No line could tell that an empty file goes.
        let kind = json!({ "type": "delete" });
        let gone = json!({ "path": "/w/empty", "kind": kind, "diff": "" });
        let titled = |changes: &[&Value]| {
            let item = json!({ "changes": changes });
            let (what, kind) = ask(method, &json!({}), Some(&item), "/w").unwrap();
            let AskWhat::Permission { title, .. } = what else { panic!() };
            let Kind::Files(files) = kind else { panic!() };
            assert!(!files.unshown);
            (title, files.deleted)
        };
        assert_eq!(titled(&[&gone]), ("Delete a file".to_owned(), 1));
        assert_eq!(titled(&[&gone, &gone]), ("Delete files".to_owned(), 2));
        let kind = json!({ "type": "add" });
        let new = json!({ "path": "/w/new", "kind": kind, "diff": "x" });
        assert_eq!(titled(&[&gone, &new]), ("Edit files".to_owned(), 1));
    }

    #[test]
    fn writes_answers_as_the_screen_does() {
        let replies = vec![QuestionReply {
            question: "q".into(),
            choices: vec!["None of the above".into()],
            text: Some("Kiwi".into()),
        }];
        let result = answers(&replies);
        let expected = json!({ "q": { "answers": ["None of the above", "user_note: Kiwi"] } });
        assert_eq!(result["answers"], expected);
        assert_eq!(words(&result), "None of the above, Kiwi");
        let asked = |id: &str, secret: bool| {
            let asked = json!({ "id": id, "question": format!("{id}?"), "isSecret": secret });
            question(&asked).unwrap()
        };
        let row = |title: &str, reply: &str| (title.to_owned(), reply.to_owned());
        // As they were asked, whatever their ids are.
        let result = json!({ "answers": { "a": { "answers": ["1"] }, "z": { "answers": ["2"] },
            "k": { "answers": ["key"] }, "b": { "answers": [] } } });
        let all = [asked("z", false), asked("k", true), asked("a", false), asked("b", true)];
        let rows =
            [row("z?", "2"), row("k?", "(hidden)"), row("a?", "1"), row("b?", "Not answered")];
        assert_eq!(answered(&result, &all), rows);
    }
}

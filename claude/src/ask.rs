// SPDX-License-Identifier: Apache-2.0

//! What Claude Code waits for, and what its hook prints when a person has decided.

use crate::fields;
use crate::screen::{self, Call};
use crate::tools;
use kr_plugin::api::diff;
use kr_plugin::api::talk::{Answer, AskWhat, Choice, DetailIs, Edit, Files, Question};
use kr_plugin::path;
use kr_plugin::text::short;
use serde_json::{Value, json};
use std::borrow::Borrow;

/// The most of a command or a plan that stays in the conversation. The ask itself has more.
const LINE: usize = 16 * 1024;
/// A plan can be approved with edits going through from then on.
const EDITS: &str = "edits";
/// What Claude Code's "accept edits" lets it do without asking.
const EDITING: &str =
    "Then it changes files without asking, also with rm, mv and cp in this folder.";

/// What a plain Allow on a plan leads to, from the mode that was on before it. Auto can't be set
/// by a hook: Claude Code then takes a yes for "accept edits".
pub fn after_plan(back: &str) -> &'static str {
    match back {
        "acceptEdits" | "auto" => "Allow: then it changes files without asking.",
        "bypassPermissions" => "Allow: then it does everything without asking.",
        _ => "Allow: then it asks before each change.",
    }
}

/// What the person is asked. `folder`: where Claude Code is now, which a `cd` can have moved.
pub fn what(tool: &str, input: &Value, suggestions: &Value, folder: &str) -> AskWhat {
    if tool == "AskUserQuestion" {
        return AskWhat::Question { questions: questions(input) };
    }
    let field = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
    let file = |key: &str| path::here().resolved(&field(key), folder);
    let mut why = None;
    let mut diff = None;
    let (title, detail) = match tool {
        _ if tools::runs_a_command(tool, input) => {
            why = input["description"].as_str().map(str::to_owned);
            // In the title, which every view shows and none cuts: a yes gives this command the
            // whole computer.
            let title = match input["dangerouslyDisableSandbox"] == true {
                true => "Run a command outside the sandbox",
                false if tool == "Monitor" => "Run a command and watch it",
                false => "Run a command",
            };
            (title.to_owned(), field("command"))
        }
        "Edit" => {
            // `kr` shows the whole lines that it changes, by what `files` says.
            ("Change a file".to_owned(), file("file_path"))
        }
        "Write" => {
            diff = Some(diff::change("", &field("content")));
            ("Write a file".to_owned(), file("file_path"))
        }
        "NotebookEdit" => {
            diff = input["new_source"]
                .as_str()
                .filter(|_| input["edit_mode"] != "delete")
                .map(|source| diff::change("", source));
            ("Change a notebook".to_owned(), file("notebook_path"))
        }
        "Read" => ("Read a file".to_owned(), file("file_path")),
        "Glob" | "Grep" => {
            let detail = format!("{} {}", field("pattern"), field("path"));
            ("Look through files".to_owned(), detail.trim_end().to_owned())
        }
        "WebFetch" => ("Open a web page".to_owned(), field("url")),
        "WebSearch" => ("Search the web".to_owned(), field("query")),
        "ExitPlanMode" => ("Start on this plan".to_owned(), field("plan")),
        _ => match tools::mcp(tool) {
            Some((server, name)) => {
                (format!("Use {server}"), format!("{name}\n{}", fields::lines(input)))
            }
            None => (tools::title(tool, input).0, fields::lines(input)),
        },
    };
    let always = match tool {
        "ExitPlanMode" => vec![Choice {
            id: EDITS.to_owned(),
            name: "Yes, and accept edits".to_owned(),
            detail: EDITING.to_owned(),
        }],
        _ => always(suggestions),
    };
    let detail_is = match tool {
        _ if tools::runs_a_command(tool, input) => DetailIs::Command,
        "Edit" | "Write" | "NotebookEdit" | "Read" => DetailIs::Paths,
        "ExitPlanMode" => DetailIs::Text,
        _ => DetailIs::Other,
    };
    AskWhat::Permission { title, detail, detail_is, why, diff, always, partly: false }
}

/// Whether the desk may show a reason beside this request that only its screen tells.
pub fn has_reason(event: &Value) -> bool {
    !matches!(event["tool_name"].as_str(), Some("AskUserQuestion" | "ExitPlanMode"))
}

/// What the desk's dialog for this call says about why Claude Code asks. Empty where that is
/// nothing, and `None` where the dialog isn't there to be read.
pub fn reason(rows: &[String], tool: &str, input: &Value) -> Option<String> {
    let field = |key: &str| input[key].as_str().filter(|field| !field.is_empty());
    let call = match tool {
        _ if tools::runs_a_command(tool, input) => Call::Command(field("command")?),
        "WebFetch" => Call::Box(format!("url: {}", field("url")?)),
        "Read" => Call::Box(format!("Read({})", field("file_path")?)),
        "Edit" | "Write" => Call::File(field("file_path")?),
        "NotebookEdit" => Call::File(field("notebook_path")?),
        // `mcp__probe__deploy_it` is headed "probe — Deploy It Tool".
        _ => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((_, name)) => Call::Named(format!("{} Tool", name.replace(['_', '-'], " "))),
            None => Call::Box(format!("{tool}(")),
        },
    };
    screen::reason(rows, &call)
}

/// Why this is asked, for the card. `read` is what the desk's dialog said, if it could be read.
pub fn why(event: &Value, read: Option<&str>) -> Option<String> {
    // It stands below the command itself, in the same letters.
    if let Some(read) = read.filter(|read| !read.is_empty()) {
        return Some(format!("Claude Code says: {read}"));
    }
    // With an ordinary question come the ways to say "and don't ask again". Without that list, a
    // hook or a rule of the person's wants this asked. An empty one is Claude Code's own caution.
    let missing = has_reason(event)
        && match event["permission_suggestions"].as_array() {
            None => true,
            Some(ways) => ways.is_empty() && read.is_none(),
        };
    // Nor does the desk while a subagent in the background waits for a phone.
    let says = match event["agent_id"].is_string() {
        true => "A hook, a rule or a check of Claude Code wants this asked. It doesn't say why.",
        false => "The computer shows why it asks.",
    };
    missing.then(|| says.to_owned())
}

/// The files that a yes changes or names, for a tool that works in the folder `from`.
pub fn files(tool: &str, input: &Value, from: &str) -> Files {
    let full = |path: &str| path::here().resolved(path, from);
    let field = |key: &str| input[key].as_str();
    let mut files = Files::default();
    match tool {
        "Edit" => {
            let path = field("file_path").map(full);
            files.edits = path.clone().into_iter().map(|path| edit(path, input)).collect();
            files.paths = path.into_iter().collect();
        }
        "Write" => {
            files.paths = field("file_path").map(full).into_iter().collect();
            files.whole = Some("file".to_owned());
        }
        "NotebookEdit" => {
            files.paths = field("notebook_path").map(full).into_iter().collect();
            // A cell that is replaced or deleted goes, and nothing here says what was in it.
            files.unshown = input["edit_mode"] != "insert";
            files.whole = files.unshown.then(|| "cell".to_owned());
        }
        // What the card names to be read is looked at too: a link can lead it anywhere.
        "Read" | "Glob" | "Grep" => {
            let path = field(if tool == "Read" { "file_path" } else { "path" });
            files.names = path.map(|path| (path.to_owned(), full(path))).into_iter().collect();
            return files;
        }
        _ => return files,
    }
    // One that doesn't name its file can't be placed.
    files.more = files.paths.is_empty();
    files
}

fn edit(path: String, input: &Value) -> Edit {
    let text = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
    let every_place = input["replace_all"] == true;
    Edit { path, old: text("old_string"), new: text("new_string"), every_place }
}

/// The ask as a line of the conversation.
pub fn headline(what: &AskWhat) -> (String, String) {
    match what {
        // A plan is an item of its own, which stands above this line.
        AskWhat::Permission { title, detail_is: DetailIs::Text, .. } => {
            (title.clone(), String::new())
        }
        AskWhat::Permission { title, detail, .. } => (title.clone(), short(detail, LINE)),
        AskWhat::Question { questions } => {
            let first = questions.first().map(|question| question.text.as_str());
            (short(first.unwrap_or_default(), 120), String::new())
        }
        AskWhat::InTerminal { text } => (text.clone(), String::new()),
    }
}

fn questions(input: &Value) -> Vec<Question> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let questions = input["questions"].as_array().into_iter().flatten().enumerate();
    questions
        .map(|(number, question)| {
            let options = question["options"].as_array().into_iter().flatten();
            let choices = options
                .map(|option| Choice {
                    id: text(&option["label"]),
                    name: text(&option["label"]),
                    detail: text(&option["description"]),
                })
                .collect();
            Question {
                id: number.to_string(),
                text: text(&question["question"]),
                choices,
                many: question["multiSelect"] == true,
                free: true,
                secret: false,
            }
        })
        .collect()
}

/// The ways of "and don't ask again" that Claude Code offers. A choice's id is its place in the
/// list.
/// The words of a choice, if they fit on its button. A yes takes all of a list, so a choice that
/// shows a part of it isn't offered.
fn whole(each: &[impl Borrow<str>]) -> Option<String> {
    let words = each.join(", ");
    (!words.is_empty() && words.chars().count() <= 80).then_some(words)
}

/// The folders that a yes would let Claude Code work in, where a button offers that.
pub fn offered_folders(suggestions: &Value) -> Vec<String> {
    let each = suggestions.as_array().into_iter().flatten();
    let offered = each.filter(|one| !always(&json!([one])).is_empty());
    let folders = offered.filter(|one| one["type"] == "addDirectories");
    let folders = folders.flat_map(|one| one["directories"].as_array().into_iter().flatten());
    folders.filter_map(Value::as_str).map(str::to_owned).collect()
}

fn always(suggestions: &Value) -> Vec<Choice> {
    let suggestions = suggestions.as_array().into_iter().flatten().enumerate();
    suggestions
        .filter_map(|(number, suggestion)| {
            let each = |key: &str| {
                let list = suggestion[key].as_array().into_iter().flatten();
                list.cloned().collect::<Vec<_>>()
            };
            let name = match suggestion["type"].as_str()? {
                "addRules" if suggestion["behavior"] == "allow" => {
                    let rules: Vec<_> = each("rules").iter().map(covers).collect();
                    format!("Always allow {}", whole(&rules)?)
                }
                "setMode" if suggestion["mode"] == "acceptEdits" => "Allow all edits".to_owned(),
                "addDirectories" => {
                    let folders = each("directories");
                    let folders: Vec<_> = folders.iter().filter_map(Value::as_str).collect();
                    format!("Allow the folder {}", whole(&folders)?)
                }
                _ => return None,
            };
            let how_long = match suggestion["destination"].as_str() {
                Some("session") => "Until Claude Code quits",
                Some("localSettings") => "In this project, for you",
                Some("projectSettings") => "In this project, for everybody",
                Some("userSettings") => "Everywhere",
                _ => "",
            };
            let detail = match suggestion["type"] == "setMode" {
                true => format!("{EDITING} {how_long}").trim_end().to_owned(),
                false => how_long.to_owned(),
            };
            Some(Choice { id: number.to_string(), name, detail })
        })
        .collect()
}

/// All that a rule of Claude Code's lets through, in words.
fn covers(rule: &Value) -> String {
    let tool = rule["toolName"].as_str().unwrap_or_default();
    let shell = matches!(tool, "Bash" | "PowerShell");
    match rule["ruleContent"].as_str() {
        None if shell => "every command".to_owned(),
        None if tool == "WebSearch" => "searching the web".to_owned(),
        None if tool == "WebFetch" => "opening web pages".to_owned(),
        None => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, name)) => format!("{name} of {server}"),
            None => tool.to_owned(),
        },
        Some(start) if shell => match start.strip_suffix(":*").or(start.strip_suffix(" *")) {
            Some(start) => format!("commands that start with `{start}`"),
            None => start.to_owned(),
        },
        Some(content) => match (tool, content.strip_prefix("domain:")) {
            ("WebFetch", Some(host)) => format!("pages of {host}"),
            ("Read", _) => format!("reading {}", files_of(content)),
            ("Edit", _) => format!("changing {}", files_of(content)),
            _ => format!("{tool} {content}"),
        },
    }
}

/// The files that a rule names. Two slashes begin a path from the top of the disk, and one begins a
/// path in the project.
fn files_of(rule: &str) -> String {
    let path = match (rule.strip_prefix("//"), rule.strip_prefix('/')) {
        (Some(path), _) => format!("/{path}"),
        (None, Some(path)) => path.to_owned(),
        (None, None) => rule.to_owned(),
    };
    match path.strip_suffix("/**") {
        Some(folder) => format!("all files in {folder}"),
        None => path,
    }
}

fn set_mode(mode: &str) -> Value {
    json!({ "type": "setMode", "mode": mode, "destination": "session" })
}

/// What the `PermissionRequest` hook prints for this answer. `back`: the mode before a plan. `helper`:
/// a subagent asks.
pub fn output(
    answer: &Answer,
    tool: &str,
    input: &Value,
    suggestions: &Value,
    back: &str,
    helper: bool,
) -> Value {
    let decision = match answer {
        Answer::Allow { always } => {
            let mut decision = json!({ "behavior": "allow" });
            // For these two, Claude Code takes a yes only with the input beside it.
            if matches!(tool, "ExitPlanMode" | "AskUserQuestion") {
                decision["updatedInput"] = input.clone();
            }
            let also = match always.as_deref() {
                // After a plan, Claude Code takes a plain yes for "and accept edits": say which
                // mode follows. A hook can't set auto, and accept edits is the nearest to it.
                None if tool == "ExitPlanMode" && back != "auto" => {
                    Some(set_mode(if back.is_empty() { "default" } else { back }))
                }
                Some(EDITS) if tool == "ExitPlanMode" => Some(set_mode("acceptEdits")),
                Some(id) => id.parse::<usize>().ok().and_then(|at| suggestions.get(at)).cloned(),
                None => None,
            };
            if let Some(also) = also {
                decision["updatedPermissions"] = json!([also]);
            }
            decision
        }
        Answer::Deny { say } => match say.as_deref().map(str::trim).filter(|say| !say.is_empty()) {
            Some(say) => json!({
                "behavior": "deny",
                "message": format!("The person said no, and wrote: {say}"),
            }),
            // Like "No" at the desk: Claude Code stops and waits to be told something. A subagent
            // hears it and goes on, and to stop one would end it.
            None => {
                let mut no = json!({ "behavior": "deny", "message": "The person said no." });
                if !helper {
                    no["interrupt"] = true.into();
                }
                no
            }
        },
        Answer::Replies { replies } => {
            let questions = questions(input);
            let answers: serde_json::Map<String, Value> = replies
                .iter()
                .filter_map(|reply| {
                    let question = questions.iter().find(|one| one.id == reply.question)?;
                    let said = reply.choices.iter().chain(&reply.text);
                    let said: Vec<_> = said.filter(|one| !one.is_empty()).cloned().collect();
                    Some((question.text.clone(), Value::String(said.join(", "))))
                })
                .collect();
            let mut updated = input.clone();
            updated["answers"] = Value::Object(answers);
            json!({ "behavior": "allow", "updatedInput": updated })
        }
    };
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
}

/// The answer as a few words for the conversation.
pub fn in_words(answer: &Answer) -> String {
    match answer {
        Answer::Allow { always: None } => "Allowed".to_owned(),
        Answer::Allow { always: Some(_) } => "Always allowed".to_owned(),
        Answer::Deny { say: Some(say) } if !say.trim().is_empty() => format!("Denied: {say}"),
        Answer::Deny { .. } => "Denied".to_owned(),
        Answer::Replies { replies } => {
            let said = replies.iter().flat_map(|reply| reply.choices.iter().chain(&reply.text));
            said.cloned().collect::<Vec<_>>().join(", ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_yes_to_a_plan_goes_back_to_the_mode_before_it() {
        let mode = |always: Option<&str>, back| {
            let answer = Answer::Allow { always: always.map(str::to_owned) };
            let out = output(&answer, "ExitPlanMode", &json!({}), &Value::Null, back, false);
            out["hookSpecificOutput"]["decision"]["updatedPermissions"][0]["mode"].clone()
        };
        assert_eq!(mode(None, "auto"), Value::Null);
        assert!(after_plan("auto").contains("without asking"));
        assert!(after_plan("").contains("asks before"));
        assert_eq!(mode(None, ""), "default");
        assert_eq!(mode(None, "default"), "default");
        assert_eq!(mode(Some("edits"), "default"), "acceptEdits");
    }

    #[test]
    fn says_when_a_command_would_run_outside_the_sandbox() {
        let title = |input: Value| headline(&what("Bash", &input, &Value::Null, "/w")).0;
        assert_eq!(title(json!({ "command": "make" })), "Run a command");
        let input = json!({ "command": "make", "dangerouslyDisableSandbox": true });
        assert_eq!(title(input), "Run a command outside the sandbox");
        let input = json!({ "command": "make", "dangerouslyDisableSandbox": false });
        assert_eq!(title(input), "Run a command");
    }

    #[test]
    fn a_command_that_is_watched_is_shown_and_read_as_a_command() {
        // The call and the dialog of Claude Code 2.1.358.
        let command = "touch made.txt && for i in 1 2; do echo tick; sleep 2; done";
        let input = json!({ "command": command, "description": "ticks of a clock",
            "timeout_ms": 60000 });
        let AskWhat::Permission { title, detail, detail_is, why, .. } =
            what("Monitor", &input, &Value::Null, "/w")
        else {
            panic!("not a permission")
        };
        assert_eq!((title.as_str(), detail.as_str()), ("Run a command and watch it", command));
        assert_eq!((detail_is, why.as_deref()), (DetailIs::Command, Some("ticks of a clock")));
        let (rule, dashes) = ("─".repeat(80), "╌".repeat(80));
        let dialog = format!(
            "{rule}\n Monitor\n ticks of a clock\n{dashes}\n {command}\n{dashes}\n\n \
             Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n tab to amend · esc to cancel"
        );
        let rows: Vec<String> = dialog.lines().map(str::to_owned).collect();
        assert_eq!(reason(&rows, "Monitor", &input).as_deref(), Some(""));
        let other = json!({ "command": "rm -r made" });
        assert_eq!(reason(&rows, "Monitor", &other), None);
        // It can listen to an address too, which is no command.
        let input = json!({ "ws": { "url": "wss://example.com" }, "description": "news" });
        let shown = what("Monitor", &input, &Value::Null, "/w");
        assert!(matches!(shown, AskWhat::Permission { detail_is: DetailIs::Other, .. }));
    }

    #[test]
    fn a_card_says_in_words_what_a_tool_does_and_shows_all_that_it_is_given() {
        let card = |tool: &str, input: Value| match what(tool, &input, &Value::Null, "/w") {
            AskWhat::Permission { title, detail, .. } => (title, detail),
            _ => panic!("not a permission"),
        };
        let given = json!({ "id": 7, "to": { "name": "Ann" } });
        let shown = "send mail\nid: 7\nto:\n  name: Ann";
        let mail = card("mcp__claude_ai_Gmail__send_mail", given);
        assert_eq!(mail, ("Use Gmail".to_owned(), shown.to_owned()));
        let skill = card("Skill", json!({ "skill": "notes", "args": "a" }));
        assert_eq!(skill, ("Use the skill notes".to_owned(), "args: a\nskill: notes".to_owned()));
        assert_eq!(card("EnterWorktree", json!({})).0, "Enter worktree");
    }

    #[test]
    fn says_that_there_is_a_reason_where_it_cannot_be_read() {
        let ask = |ways: Value| {
            let mut event = json!({ "tool_name": "Bash", "tool_input": { "command": "make" } });
            if !ways.is_null() {
                event["permission_suggestions"] = ways;
            }
            event
        };
        let there = Some("The computer shows why it asks.".to_owned());
        assert_eq!(why(&ask(Value::Null), None), there);
        assert_eq!(why(&ask(Value::Null), Some("")), there);
        let says = why(&ask(Value::Null), Some("It is live."));
        assert_eq!(says.as_deref(), Some("Claude Code says: It is live."));
        assert_eq!(why(&ask(json!([])), None), there);
        assert_eq!(why(&ask(json!([])), Some("")), None);
        assert_eq!(why(&ask(json!([{ "type": "addRules" }])), None), None);
        assert_eq!(why(&json!({ "tool_name": "AskUserQuestion" }), None), None);
        let mut subagent = ask(Value::Null);
        subagent["agent_id"] = "a1".into();
        assert!(why(&subagent, None).unwrap().ends_with("It doesn't say why."));
    }

    #[test]
    fn a_card_says_what_its_yes_covers() {
        let input = json!({ "command": "curl x", "dangerouslyDisableSandbox": true });
        let rules = json!([{ "type": "addRules", "behavior": "allow", "destination": "localSettings",
            "rules": [{ "toolName": "Bash", "ruleContent": "curl:*" },
                      { "toolName": "Read", "ruleContent": "//etc/**" }] },
            { "type": "setMode", "mode": "acceptEdits", "destination": "session" }]);
        let AskWhat::Permission { title, always, .. } = what("Bash", &input, &rules, "/w") else {
            panic!("not a permission")
        };
        assert_eq!(title, "Run a command outside the sandbox");
        let names = "Always allow commands that start with `curl`, reading all files in /etc";
        assert_eq!(always[0].name, names);
        assert!(always[1].detail.contains("rm, mv and cp"));
        for (rule, name) in [
            (
                json!({ "toolName": "WebFetch", "ruleContent": "domain:example.com" }),
                "pages of example.com",
            ),
            (json!({ "toolName": "WebSearch" }), "searching the web"),
            (json!({ "toolName": "mcp__shop__list_orders" }), "list_orders of shop"),
            (
                json!({ "toolName": "Edit", "ruleContent": "/docs/**" }),
                "changing all files in docs",
            ),
            (json!({ "toolName": "Skill", "ruleContent": "notes" }), "Skill notes"),
        ] {
            assert_eq!(covers(&rule), name);
        }
    }
}

// SPDX-License-Identifier: Apache-2.0

//! The requests that the server understands. What needs no thought gets the recorded answer.

use super::server::{Server, refused};
use super::thread::{Thread, page};
use super::turn::{About, Message, Nudge, begin, begin_queued};
use crate::now;
use crate::recorded::with;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub fn handle(server: &Arc<Server>, name: &str, id: &Value, params: &Value) {
    let answer = match name {
        "initialize" => {
            server.answer(name, id, recorded(server, name, params));
            server.say(
                "remoteControl/status/changed",
                server.shapes.says("remoteControl/status/changed"),
            );
            return;
        }
        "thread/start" => return start(server, id, params),
        "thread/loaded/list" => {
            let ids: Vec<String> = server.opened().into_iter().map(|thread| thread.id).collect();
            Ok(json!({ "data": ids, "nextCursor": null }))
        }
        "thread/list" => Ok(list(server, params)),
        _ if params["threadId"].is_string() => return about(server, name, id, params),
        _ => recorded(server, name, params),
    };
    server.answer(name, id, answer);
}

fn recorded(server: &Server, name: &str, params: &Value) -> Result<Value, Value> {
    let here = std::env::current_dir().unwrap_or_default();
    let folder = params["cwd"].as_str().or(params["cwds"][0].as_str());
    let folder = folder.map_or(here, |folder| Path::new(folder).to_owned());
    server.shapes.answer(name, &folder).unwrap_or_else(|| {
        eprintln!("never recorded: {name}");
        Err(refused(&format!("Invalid request: unknown variant `{name}`")))
    })
}

/// Requests about one conversation.
fn about(server: &Arc<Server>, name: &str, id: &Value, params: &Value) {
    let shapes = &server.shapes;
    let thread = params["threadId"].as_str().unwrap_or_default();
    let open = match name {
        "thread/resume" | "thread/fork" | "thread/read" => server.find(thread),
        _ => server.is_open(thread),
    };
    if !open {
        let answer = match name {
            "thread/items/list" => {
                Err(json!({ "code": -32601, "message": "thread/items/list is not supported yet" }))
            }
            "thread/resume" | "thread/fork" => {
                Err(refused(&format!("no rollout found for thread id {thread}")))
            }
            "thread/read" => Err(refused(&format!("thread not loaded: {thread}"))),
            _ => Err(refused(&format!("thread not found: {thread}"))),
        };
        return server.answer(name, id, answer);
    }
    let answer = match name {
        "thread/resume" => return resume(server, id, thread, params),
        "thread/fork" => return fork(server, id, thread, params),
        "thread/read" => Ok(server.with(thread, |thread| {
            json!({
                "thread": thread.shape(shapes, params["includeTurns"] == true),
                "readState": thread.read_state(),
            })
        })),
        "thread/turns/list" | "thread/items/list" => {
            server.with(thread, |thread| history(server, name, thread, params))
        }
        "thread/name/set" => {
            server.with(thread, |thread| {
                thread.name = params["name"].as_str().map(str::to_owned);
                thread.save(shapes);
            });
            server.answer(name, id, Ok(json!({})));
            let said = json!({ "threadId": thread, "threadName": params["name"] });
            return server.say("thread/name/updated", said);
        }
        "thread/readState/update" => {
            let state = server.with(thread, |thread| {
                thread.unread = None;
                thread.revision = now::id();
                thread.save(shapes);
                thread.read_state()
            });
            let said = json!({ "threadId": thread, "readState": state });
            server.say("thread/readState/changed", said);
            Ok(json!({ "readState": state }))
        }
        "thread/settings/update" => {
            server.answer(name, id, Ok(json!({})));
            return absorb(server, thread, params);
        }
        "thread/backgroundTerminals/clean" => {
            let commands = server.with(thread, |thread| thread.commands.clone());
            commands.iter().for_each(|command| command.stop());
            Ok(json!({}))
        }
        "thread/queue/list" => {
            Ok(json!({ "data": server.with(thread, |t| t.queue.clone()), "nextCursor": null }))
        }
        "thread/queue/add" => return enqueue(server, id, thread, params),
        "thread/queue/delete" => {
            let deleted = server.with(thread, |thread| {
                let before = thread.queue.len();
                thread.queue.retain(|one| one["id"] != params["queuedSubmissionId"]);
                thread.save(shapes);
                thread.queue.len() < before
            });
            server.answer(name, id, Ok(json!({ "deleted": deleted })));
            if deleted {
                server.say("thread/queue/changed", json!({ "threadId": thread }));
            }
            return;
        }
        "thread/compact/start" => {
            return begin(server, thread, About::Compact, |_| {
                server.answer(name, id, Ok(json!({})));
            });
        }
        "review/start" => {
            return begin(server, thread, About::Review, |turn| {
                let answer = with(
                    shapes.result(name),
                    [
                        ("turn.id", json!(turn.id)),
                        ("turn.items.0.id", json!(turn.id)),
                        ("reviewThreadId", json!(thread)),
                    ],
                );
                server.answer(name, id, Ok(answer));
            });
        }
        "turn/start" => {
            absorb(server, thread, params);
            return begin(server, thread, About::Message(Message::of(params)), |turn| {
                server.answer(name, id, Ok(json!({ "turn": turn.shape(shapes, "full") })));
            });
        }
        "turn/steer" | "turn/interrupt" => return nudge(server, name, id, thread, params),
        _ => recorded(server, name, params),
    };
    server.answer(name, id, answer);
}

/// Takes over new settings, and says so if they are.
fn absorb(server: &Server, thread: &str, params: &Value) {
    let settings = server.with(thread, |thread| {
        let new = thread.absorb(params);
        new.then(|| thread.settings.clone())
    });
    if let Some(settings) = settings {
        let said = json!({ "threadId": thread, "threadSettings": settings });
        server.say("thread/settings/updated", said);
    }
}

fn start(server: &Server, id: &Value, params: &Value) {
    let shapes = &server.shapes;
    let settings = shapes.says("thread/settings/updated")["threadSettings"].take();
    let sandbox = shapes.result("thread/start")["sandbox"].take();
    let here = json!(std::env::current_dir().unwrap_or_default());
    let mut thread = Thread {
        id: now::id(),
        ephemeral: params["ephemeral"] == true,
        settings: with(
            settings,
            [("cwd", here), ("approvalPolicy", json!("on-request")), ("sandboxPolicy", sandbox)],
        ),
        created: now::ms(),
        updated: now::ms(),
        revision: now::id(),
        ..Thread::default()
    };
    thread.absorb(params);
    let answer = thread.opened(shapes, shapes.result("thread/start"), false);
    let said = json!({ "thread": thread.shape(shapes, false) });
    server.open(thread);
    server.answer("thread/start", id, Ok(answer));
    server.say("thread/started", said);
}

/// Whether the answer is to hold all turns. The real one then says that this is the old way.
fn all_turns(server: &Server, params: &Value) -> bool {
    let all = params["excludeTurns"] != true;
    if all {
        server.say("deprecationNotice", server.shapes.says("deprecationNotice"));
    }
    all
}

/// How much was used until now, after a conversation was opened again.
fn used(server: &Server, thread: &str, turn: Option<String>) {
    if let Some(turn) = turn {
        let name = "thread/tokenUsage/updated";
        let about = [("threadId", json!(thread)), ("turnId", json!(turn))];
        server.say(name, with(server.shapes.says(name), about));
    }
}

fn resume(server: &Server, id: &Value, thread: &str, params: &Value) {
    let shapes = &server.shapes;
    let turns = all_turns(server, params);
    absorb(server, thread, params);
    let answer = server.with(thread, |thread| {
        let answer = thread.opened(shapes, shapes.result("thread/resume"), turns);
        let newest = json!({ "limit": 1 });
        let cursor = |name: &str| {
            let page = history(server, name, thread, &newest);
            page.map_or(Value::Null, |mut page| page["backwardsCursor"].take())
        };
        with(
            answer,
            [
                ("turnsBackwardsCursor", cursor("thread/turns/list")),
                ("itemsBackwardsCursor", cursor("thread/items/list")),
            ],
        )
    });
    server.answer("thread/resume", id, Ok(answer));
    let last = server.with(thread, |thread| thread.turns.last().map(|turn| turn.id.clone()));
    used(server, thread, last);
    server.say("thread/goal/cleared", json!({ "threadId": thread }));
}

fn fork(server: &Server, id: &Value, thread: &str, params: &Value) {
    let shapes = &server.shapes;
    let from = server.with(thread, |thread| thread.clone());
    let mut fork = Thread {
        id: now::id(),
        forked_from: Some(from.id.clone()),
        created: now::ms(),
        updated: now::ms(),
        queue: Vec::new(),
        active: None,
        commands: Vec::new(),
        ..from
    };
    fork.turns.retain(|turn| turn.completed.is_some());
    fork.absorb(params);
    fork.save(shapes);
    let turns = all_turns(server, params);
    let answer = fork.opened(shapes, shapes.result("thread/fork"), turns);
    let said = json!({ "thread": fork.shape(shapes, false) });
    let (new, first) = (fork.id.clone(), fork.turns.first().map(|turn| turn.id.clone()));
    server.open(fork);
    server.answer("thread/fork", id, Ok(answer));
    used(server, &new, first);
    server.say("thread/started", said);
}

fn list(server: &Server, params: &Value) -> Value {
    let empty = |list: &Value| list.as_array().is_none_or(Vec::is_empty);
    // Only conversations that were begun here, in the way of the screen: no archive, no agents
    // that an agent began, no groups.
    let all = params["archived"] != true
        && params["sortKey"] != "section_position"
        && (empty(&params["sourceKinds"]) || params["sourceKinds"].to_string().contains("vscode"));
    let opened = server.opened();
    let kept = Thread::load_all(&server.shapes);
    let kept = kept.into_iter().filter(|kept| opened.iter().all(|thread| thread.id != kept.id));
    let mut threads: Vec<Thread> = kept.chain(opened.iter().cloned()).collect();
    threads.retain(|thread| {
        let cwd = &thread.settings["cwd"];
        let here = match &params["cwd"] {
            Value::Null => true,
            Value::Array(folders) => folders.contains(cwd),
            folder => folder == cwd,
        };
        all && here && !thread.ephemeral && !thread.turns.is_empty()
    });
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.updated));
    threads.truncate(params["limit"].as_u64().unwrap_or(25) as usize);
    let states = threads.iter().map(|thread| (thread.id.clone(), thread.read_state())).collect();
    let shapes = threads.iter().map(|thread| {
        with(thread.shape(&server.shapes, false), [("canAcceptDirectInput", Value::Null)])
    });
    json!({
        "data": shapes.collect::<Vec<_>>(),
        "readStates": Value::Object(states),
        "nextCursor": null,
        "backwardsCursor": null,
    })
}

fn history(server: &Server, name: &str, thread: &Thread, params: &Value) -> Result<Value, Value> {
    if thread.ephemeral {
        return Err(refused(&format!("ephemeral threads do not support {name}")));
    }
    if name == "thread/turns/list" {
        let view = params["itemsView"].as_str().unwrap_or("summary");
        let turns = thread.turns.iter().map(|turn| turn.shape(&server.shapes, view));
        return Ok(page(&thread.id, "turns", &turns.collect::<Vec<_>>(), params));
    }
    let turns = thread.turns.iter();
    let turns = turns.filter(|turn| params["turnId"].is_null() || params["turnId"] == turn.id);
    let items = turns.flat_map(|turn| {
        turn.items.iter().map(|item| {
            json!({
                "turnId": turn.id,
                "item": item,
                "startedAtMs": item["startedAtMs"],
                "completedAtMs": item["completedAtMs"],
            })
        })
    });
    Ok(page(&thread.id, "itemsByCreatedAtOrdinal", &items.collect::<Vec<_>>(), params))
}

fn enqueue(server: &Arc<Server>, id: &Value, thread: &str, params: &Value) {
    let name = "thread/queue/add";
    if !params["clientUserMessageId"].is_string() {
        let why = "Invalid request: missing field `clientUserMessageId`";
        return server.answer(name, id, Err(refused(why)));
    }
    let queued = json!({
        "id": now::id(),
        "input": params["input"],
        "clientUserMessageId": params["clientUserMessageId"],
        "responsesapiClientMetadata": null,
    });
    server.with(thread, |thread| {
        thread.queue.push(queued.clone());
        thread.save(&server.shapes);
    });
    server.answer(name, id, Ok(json!({ "queuedSubmission": queued })));
    server.say("thread/queue/changed", json!({ "threadId": thread }));
    begin_queued(server, thread);
}

/// Reaches the turn that goes on, if it is the one that is meant.
fn nudge(server: &Server, name: &str, id: &Value, thread: &str, params: &Value) {
    let steer = name == "turn/steer";
    let meant = &params[if steer { "expectedTurnId" } else { "turnId" }];
    let answer = server.with(thread, |thread| {
        let Some(active) = &thread.active else {
            let what = if steer { "steer" } else { "interrupt" };
            return Err(refused(&format!("no active turn to {what}")));
        };
        if *meant != active.turn {
            let (meant, found) = (meant.as_str().unwrap_or_default(), &active.turn);
            let why = format!("expected active turn id `{meant}` but found `{found}`");
            return Err(refused(&why));
        }
        let nudge =
            if steer { Nudge::Message(Message::of(params)) } else { Nudge::Interrupt(id.clone()) };
        let _ = active.nudge.send(nudge);
        Ok(json!({ "turnId": active.turn }))
    });
    // An interrupt is answered by the turn, once it has stopped.
    if steer || answer.is_err() {
        server.answer(name, id, answer);
    }
}

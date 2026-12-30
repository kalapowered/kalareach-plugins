// SPDX-License-Identifier: Apache-2.0

//! As much of OpenCode's server as a test needs: one conversation, its queue, and what waits for an
//! answer. The shapes are those of OpenCode 2.7.

use kr_plugin::api::Http;
use kr_plugin::http::Response;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub const URL: &str = "http://127.0.0.1:4711";

#[derive(Default)]
pub struct Server {
    /// By their paths: what a GET gives.
    pub has: BTreeMap<String, Value>,
    /// What waits in the queue.
    pub inbox: Vec<Value>,
    /// Everything that was asked for with another method: "POST /api/…", and the body.
    pub asked: Vec<(String, Value)>,
    /// Paths that it can't give an answer for.
    pub fails: Vec<&'static str>,
    /// It answers nothing at all.
    pub gone: bool,
}

pub type Shared = Rc<RefCell<Server>>;

/// A server with one conversation, `ses_1`.
pub fn new() -> Shared {
    let session = json!({ "id": "ses_1", "title": "Fix the build", "agent": "build",
        "model": { "providerID": "a", "id": "m" }, "location": { "directory": "/w" } });
    let has = BTreeMap::from([
        ("/api/session/ses_1".to_owned(), session.clone()),
        ("/api/session".to_owned(), json!([session])),
        ("/api/session/active".to_owned(), json!({})),
        ("/api/info".to_owned(), json!({ "version": "2.7.0" })),
    ]);
    Rc::new(RefCell::new(Server { has, ..Server::default() }))
}

impl Server {
    pub fn answer(&mut self, http: &Http, body: &[u8]) -> Option<Response> {
        if self.gone {
            return None;
        }
        let give = |status: u16, value: Value| {
            let body = match value {
                Value::Null => Vec::new(),
                value => json!({ "data": value }).to_string().into_bytes(),
            };
            Some(Response { status, headers: Vec::new(), body })
        };
        if http.headers.is_empty() {
            return give(401, Value::Null);
        }
        let path = http.url.strip_prefix("http://127.0.0.1:")?.split_once('/')?.1;
        let path = format!("/{}", path.split('?').next().unwrap_or_default());
        if self.fails.contains(&path.as_str()) {
            return give(500, Value::Null);
        }
        if http.method == "GET" {
            return match path.as_str() {
                "/api/event" => give(200, Value::Null),
                "/api/session/ses_1/inbox" => give(200, json!(self.inbox)),
                path => match self.has.get(path) {
                    Some(value) => give(200, value.clone()),
                    None if path.contains("/message/") => give(404, Value::Null),
                    None => give(200, json!([])),
                },
            };
        }
        let body = serde_json::from_slice(body).unwrap_or(Value::Null);
        self.asked.push((format!("{} {path}", http.method), body));
        if let Some(id) = path.strip_prefix("/api/session/ses_1/inbox/") {
            let before = self.inbox.len();
            self.inbox.retain(|waits| waits["id"] != id);
            return give(if self.inbox.len() < before { 200 } else { 404 }, Value::Null);
        }
        give(200, json!({ "id": "ses_2" }))
    }

    /// The bodies of these requests, which are forgotten then.
    pub fn take(&mut self, request: &str) -> Vec<Value> {
        let (these, others) =
            std::mem::take(&mut self.asked).into_iter().partition(|(of, _)| of == request);
        self.asked = others;
        let these: Vec<(String, Value)> = these;
        these.into_iter().map(|(_, body)| body).collect()
    }
}

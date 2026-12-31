// SPDX-License-Identifier: Apache-2.0

//! OpenCode's own HTTP API, on the private server that runs behind its screen.

use kr_plugin::api::{Error, Http, On};
use kr_plugin::http::{self, Response};
use kr_plugin::stream::Stream;
use kr_plugin::text::{base64, with_query};
use kr_plugin::time::{Duration, timeout};
use serde_json::Value;
use std::rc::Rc;

/// Marks the requests of ours, so that they aren't taken for the screen's.
pub const OURS: &str = "x-kalareach";
const ANSWER: Duration = Duration::from_secs(15);
/// The server says something at least every few seconds.
const QUIET: Duration = Duration::from_secs(60);
/// Longer strings than this come cut: the picture in a message has megabytes, and nothing here
/// needs them. OpenCode itself keeps less of an output.
const LONGEST: u32 = 256 << 10;

#[derive(Clone)]
pub struct Api {
    base: Rc<str>,
    /// The `Authorization` header.
    key: Rc<str>,
    /// The folder that lists are asked for.
    folder: Rc<str>,
}

/// What OpenCode said no with, in its words.
#[derive(Debug, Default)]
pub struct Refused {
    pub words: String,
    /// There is no such thing on the server.
    pub missing: bool,
    /// The server may have done it all the same: the request left and no clear answer came.
    pub unsure: bool,
    /// The answer has more than can be read at once.
    pub large: bool,
}

/// One request.
struct Ask<'a> {
    method: &'a str,
    path: &'a str,
    on: On,
    /// Whether it is about the folder.
    here: bool,
    cut: bool,
}

impl<'a> Ask<'a> {
    fn new(method: &'a str, path: &'a str) -> Ask<'a> {
        Ask { method, path, on: On::Nobody, here: false, cut: true }
    }
}

impl Api {
    pub fn new(url: &str, password: &str, folder: &str) -> Option<Api> {
        let base = url.trim_end_matches('/');
        base.strip_prefix("http://127.0.0.1:")?.parse::<u16>().ok()?;
        let key = format!("Basic {}", base64(format!("opencode:{password}").as_bytes()));
        Some(Api { base: base.into(), key: key.into(), folder: folder.into() })
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The same server, asked about another folder.
    pub fn in_folder(&self, folder: &str) -> Api {
        Api { folder: folder.into(), ..self.clone() }
    }

    fn http(&self, ask: Ask, body: bool, within: Duration) -> Http {
        let mut url = format!("{}{}", self.base, ask.path);
        if ask.here {
            url = with_query(&url, &[("location[directory]", &self.folder)]);
        }
        let mut headers = vec![
            ("authorization".to_owned(), self.key.to_string()),
            (OURS.to_owned(), "1".to_owned()),
        ];
        if body {
            headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        Http {
            on: ask.on,
            method: ask.method.to_owned(),
            url,
            headers,
            within: u32::try_from(within.as_millis()).unwrap_or(u32::MAX),
            cut: ask.cut.then_some(LONGEST),
        }
    }

    /// The `data` of a reply, or the whole reply when it has none.
    async fn send(&self, ask: Ask<'_>, body: Option<&str>) -> Result<Value, Refused> {
        let request = self.http(ask, body.is_some(), ANSWER);
        let sent = http::send(request, body.unwrap_or_default().as_bytes()).await;
        let Response { status, body, .. } = sent.map_err(|failed| Refused {
            words: "OpenCode isn't reachable right now.".to_owned(),
            missing: false,
            unsure: !matches!(failed.error, Error::NotSent | Error::NotAllowed),
            large: failed.error == Error::TooLarge,
        })?;
        let mut value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(match value.as_object_mut().and_then(|all| all.remove("data")) {
                Some(data) => data,
                None => value,
            });
        }
        let words = value["message"].as_str().unwrap_or("OpenCode said no.").to_owned();
        Err(Refused { words, missing: status == 404, unsure: status >= 500, large: false })
    }

    async fn all(&self, ask: Ask<'_>) -> Result<Vec<Value>, Refused> {
        let mut value = self.send(ask, None).await?;
        Ok(value.as_array_mut().map(std::mem::take).unwrap_or_default())
    }

    pub async fn get(&self, path: &str) -> Result<Value, Refused> {
        self.send(Ask::new("GET", path), None).await
    }

    /// The same with every string as long as it is.
    pub async fn whole(&self, path: &str) -> Result<Value, Refused> {
        self.send(Ask { cut: false, ..Ask::new("GET", path) }, None).await
    }

    /// The same for what is per folder.
    pub async fn get_here(&self, path: &str) -> Result<Value, Refused> {
        self.send(Ask { here: true, ..Ask::new("GET", path) }, None).await
    }

    /// A list that is per folder.
    pub async fn list(&self, path: &str) -> Result<Vec<Value>, Refused> {
        self.all(Ask { here: true, ..Ask::new("GET", path) }).await
    }

    /// A list with a query of its own.
    pub async fn search(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<Value>, Refused> {
        self.all(Ask::new("GET", &with_query(path, query))).await
    }

    /// What waits in the queue of a conversation, with all the bytes of its files.
    pub async fn inbox(&self, session: &str) -> Result<Vec<Value>, Refused> {
        let path = format!("/api/session/{session}/inbox");
        self.all(Ask { cut: false, ..Ask::new("GET", &path) }).await
    }

    /// `on`: what the person did that it is for.
    pub async fn post(&self, on: On, path: &str, body: &Value) -> Result<Value, Refused> {
        self.post_text(on, path, &body.to_string()).await
    }

    pub async fn post_text(&self, on: On, path: &str, body: &str) -> Result<Value, Refused> {
        self.send(Ask { on, ..Ask::new("POST", path) }, Some(body)).await
    }

    /// A POST that is per folder.
    pub async fn post_here(&self, path: &str) -> Result<Value, Refused> {
        self.send(Ask { here: true, ..Ask::new("POST", path) }, Some("{}")).await
    }

    pub async fn put(&self, path: &str, body: &Value) -> Result<Value, Refused> {
        self.send(Ask::new("PUT", path), Some(&body.to_string())).await
    }

    pub async fn delete(&self, on: On, path: &str) -> Result<Value, Refused> {
        self.send(Ask { on, ..Ask::new("DELETE", path) }, None).await
    }

    /// Whether the server turns away a request that comes without the password. One that answers
    /// it would answer any other person on this computer.
    pub async fn guarded(&self) -> bool {
        let mut request = self.http(Ask::new("GET", "/api/session"), false, ANSWER);
        request.headers.clear();
        http::send(request, &[]).await.is_ok_and(|answer| matches!(answer.status, 401 | 403))
    }

    /// Whether any answer comes within this long. `here` asks for the folder.
    pub async fn answers(&self, path: &str, here: bool, within: Duration) -> bool {
        let request = self.http(Ask { here, ..Ask::new("GET", path) }, false, within);
        http::send(request, &[]).await.is_ok()
    }

    /// Everything the server publishes, from now on.
    pub async fn events(&self) -> Option<Events> {
        let request = self.http(Ask::new("GET", "/api/event"), false, ANSWER);
        let (status, stream) = timeout(ANSWER, http::stream(request, &[])).await.ok()?.ok()?;
        (200..300).contains(&status).then_some(Events(stream))
    }
}

/// The server's stream of events, one `data:` line of JSON each.
pub struct Events(Stream);

impl Events {
    /// The next event, or nothing once the stream has ended.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            let line = timeout(QUIET, self.0.line()).await.ok()?.ok()??;
            if let Some(data) = line.strip_prefix(b"data:")
                && let Ok(event) = serde_json::from_slice(data)
            {
                return Some(event);
            }
        }
    }
}

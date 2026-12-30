// SPDX-License-Identifier: Apache-2.0

//! A WebSocket on a Unix socket, on Windows too.

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};
#[cfg(windows)]
use uds_windows::UnixStream;

/// The real screen waits longer. A test that needs an answer later than this has found a fault.
const PATIENCE: Duration = Duration::from_secs(60);

pub struct Wire {
    socket: WebSocket<UnixStream>,
    asked: u64,
    /// What came while an answer was awaited.
    waiting: VecDeque<Value>,
}

impl Wire {
    pub fn connect(address: &str) -> Result<Wire, String> {
        let path = address.strip_prefix("unix://").ok_or("only a Unix socket will do")?;
        let stream = UnixStream::connect(path).map_err(|why| format!("{address}: {why}"))?;
        // A message can have any size here.
        let config = WebSocketConfig::default().max_message_size(None).max_frame_size(None);
        let joined =
            tungstenite::client::client_with_config("ws://localhost/", stream, Some(config));
        let (socket, _) = joined.map_err(|why| format!("{address}: {why}"))?;
        // How long `next` waits.
        let wait = Some(Duration::from_millis(20));
        socket.get_ref().set_read_timeout(wait).map_err(|why| why.to_string())?;
        Ok(Wire { socket, asked: 0, waiting: VecDeque::new() })
    }

    /// The next message, or nothing if there is none for a moment.
    pub fn next(&mut self) -> Result<Option<Value>, String> {
        match self.waiting.pop_front() {
            Some(message) => Ok(Some(message)),
            None => self.receive(),
        }
    }

    fn receive(&mut self) -> Result<Option<Value>, String> {
        match self.socket.read() {
            Ok(Message::Text(text)) => {
                serde_json::from_str(&text).map(Some).map_err(|why| format!("not JSON: {why}"))
            }
            Ok(Message::Close(_)) => Err("the server has gone".into()),
            Ok(_) => Ok(None),
            Err(Error::Io(why))
                if matches!(why.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(why) => Err(format!("the server has gone: {why}")),
        }
    }

    /// Asks the server, and waits for the answer.
    pub fn ask(&mut self, name: &str, params: Value) -> Result<Value, String> {
        // The real screen begins with this word and counts from there.
        let id = if self.asked == 0 { json!("initialize") } else { json!(self.asked) };
        self.asked += 1;
        self.send(&json!({ "id": id, "method": name, "params": params }))?;
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until {
            let Some(mut message) = self.receive()? else { continue };
            if !message["method"].is_null() || message["id"] != id {
                self.waiting.push_back(message);
            } else if message["error"].is_null() {
                return Ok(message["result"].take());
            } else {
                let why = message["error"]["message"].as_str().unwrap_or_default();
                return Err(format!("rejected {name}: {why}"));
            }
        }
        Err(format!("no answer to {name}"))
    }

    pub fn answer(&mut self, id: &Value, answer: &Value) {
        // If it can't be sent, the next read says why.
        let _ = self.send(&json!({ "id": id, "result": answer }));
    }

    pub fn tell(&mut self, name: &str) {
        let _ = self.send(&json!({ "method": name }));
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let sent = self.socket.send(Message::text(message.to_string()));
        sent.map_err(|why| format!("the server has gone: {why}"))
    }
}

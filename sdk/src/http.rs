// SPDX-License-Identifier: Apache-2.0

//! Requests to what the program itself serves on this computer.

use crate::api::{Http, Reply, Want};
use crate::host::{self, Failed};
use crate::stream::Stream;

#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn good(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// One request and its whole answer. [`crate::api::Error::NotSent`]: it surely never got there. One
/// that does something for a person says so in [`Http::on`].
pub async fn send(request: Http, body: &[u8]) -> Result<Response, Failed> {
    match host::ask(Want::Http(request), body).await? {
        (Reply::Http { status, headers }, body) => Ok(Response { status, headers, body }),
        _ => Err(Failed::odd()),
    }
}

/// One whose answer goes on, with its status.
pub async fn stream(request: Http, body: &[u8]) -> Result<(u16, Stream), Failed> {
    Stream::with_status(Want::HttpStream(request), body).await
}

// SPDX-License-Identifier: Apache-2.0

//! What the requests of the OpenCode screen say on their way to its server: which conversation is
//! in front of the person. A conversation is readied before the first thing that the person says in
//! it.

use crate::api::OURS;
use kr_plugin::api::stand_in::Act;
use kr_plugin::text::base64;
use kr_plugin::time::{Duration, Instant};

/// Once its event stream is back, the screen reads every conversation that it has open, not just
/// the one in front.
const READING_BACK: Duration = Duration::from_secs(3);

/// The two ways in which a password goes in a request: as it is, and as `opencode:password` in
/// base64.
fn keys(password: &str) -> [String; 2] {
    let basic = base64(format!("opencode:{password}").as_bytes());
    // The "=" at its end is left out in an address.
    [password.to_owned(), basic.trim_end_matches('=').to_owned()]
}

/// Passes on what comes with our password, to a server of ours. The screen and the main process
/// have a password of their own, `ours`, in whose place it gets its own: each server has another.
pub fn pass_to(target: &str, ours: &str, theirs: &str) -> Act {
    let change = keys(ours).into_iter().zip(keys(theirs)).collect();
    Act::Proxy { target: target.to_owned(), change, show: vec![OURS.to_owned()] }
}

/// What the requests of the screen said so far.
#[derive(Default)]
pub struct Requests {
    /// When the screen last opened its event stream, and whether that was the first time.
    events: Option<(Instant, bool)>,
}

impl Requests {
    /// The conversation that a request of the screen says is in front of the person, and whether
    /// they do something in it.
    pub fn on_screen<'a>(&mut self, method: &str, path: &'a str) -> Option<(&'a str, bool)> {
        if method == "GET" && path == "/api/event" {
            self.events = Some((Instant::now(), self.events.is_none()));
        }
        let session = session(path)?;
        let posted = method == "POST";
        let shows = posted || (path.ends_with("/terminal") && !self.reading_back());
        shows.then_some((session, posted && starts_work(path)))
    }

    fn reading_back(&self) -> bool {
        self.events.is_some_and(|(at, first)| !first && at.elapsed() < READING_BACK)
    }
}

/// The conversation that is about to work because of this request, whether the screen or the main
/// process asks for that.
pub fn starts<'a>(method: &str, path: &'a str) -> Option<&'a str> {
    session(path).filter(|_| method == "POST" && starts_work(path))
}

/// The conversation whose work this request stops.
pub fn stops<'a>(method: &str, path: &'a str) -> Option<&'a str> {
    session(path).filter(|_| method == "POST" && path.ends_with("/interrupt"))
}

/// The conversation that a path is about.
fn session(path: &str) -> Option<&str> {
    let rest = path
        .strip_prefix("/api/session/")
        .or_else(|| path.strip_prefix("/api/experimental/session/"))?;
    let session = rest.split('/').next()?;
    let plain = session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (plain && session.starts_with("ses_")).then_some(session)
}

/// Whether the model is going to read the conversation because of this request.
fn starts_work(path: &str) -> bool {
    ["/prompt", "/command", "/shell", "/compact", "/synthetic", "/skill"]
        .iter()
        .any(|end| path.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_gets_its_own_password_in_the_place_of_ours() {
        let Act::Proxy { change, .. } = pass_to("http://x", "front-password", "other-password")
        else {
            panic!("no proxy")
        };
        let head = |password: &str| {
            let basic = base64(format!("opencode:{password}").as_bytes());
            let bare = basic.trim_end_matches('=');
            format!("GET /pty?auth_token={bare} HTTP/1.1\r\nAuthorization: Basic {basic}\r\n\r\n")
        };
        let changed = change.iter();
        let changed =
            changed.fold(head("front-password"), |head, (from, to)| head.replace(from, to));
        assert_eq!(changed, head("other-password"));
    }

    #[test]
    fn knows_the_conversation_that_a_request_is_about() {
        assert_eq!(session("/api/session/ses_1a/prompt"), Some("ses_1a"));
        assert_eq!(session("/api/experimental/session/ses_1a/terminal"), Some("ses_1a"));
        assert_eq!(session("/api/session/ses_1a"), Some("ses_1a"));
        assert_eq!(session("/api/session"), None);
        assert_eq!(session("/api/session/active"), None);
        assert_eq!(starts("POST", "/api/session/ses_1a/prompt"), Some("ses_1a"));
        assert_eq!(starts("POST", "/api/session/ses_1a/model"), None);
        assert_eq!(stops("POST", "/api/session/ses_1a/interrupt"), Some("ses_1a"));
    }
}

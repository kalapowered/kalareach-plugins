// SPDX-License-Identifier: Apache-2.0

//! The way to `kr` and back: a request goes out with a number, and its answer comes later as an
//! event with that number. The rest of this crate gives the requests names. What it has no name for
//! goes through [`ask`] and [`tell`].

use crate::api::{self, Error, Event, Reply, Request, Show, Want};
use crate::time::Instant;
use crate::{instance, runtime};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::oneshot;

/// What `kr` said, and the bytes that came with it.
pub type Answered = (Reply, Vec<u8>);

/// Why `kr` didn't do what it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub error: Error,
    /// For a log, and for a person where there is nothing better.
    pub words: String,
}

impl Failed {
    pub fn new(error: Error, words: impl Into<String>) -> Failed {
        Failed { error, words: words.into() }
    }

    /// An answer of another kind than the question's.
    pub(crate) fn odd() -> Failed {
        Failed::new(Error::Failed, "kr gave an answer to another question")
    }
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.words.is_empty() {
            true => write!(f, "{:?}", self.error),
            false => f.write_str(&self.words),
        }
    }
}

impl std::error::Error for Failed {}

impl From<Failed> for io::Error {
    fn from(failed: Failed) -> io::Error {
        let kind = match failed.error {
            Error::NotAllowed => io::ErrorKind::PermissionDenied,
            Error::NotFound => io::ErrorKind::NotFound,
            Error::TimedOut => io::ErrorKind::TimedOut,
            Error::Gone => io::ErrorKind::BrokenPipe,
            _ => io::ErrorKind::Other,
        };
        io::Error::new(kind, failed)
    }
}

thread_local! {
    static HOST: Host = Host::default();
}

#[derive(Default)]
struct Host {
    /// The number of the last request.
    count: Cell<u64>,
    /// Whoever waits for an answer.
    open: RefCell<HashMap<u64, oneshot::Sender<Answered>>>,
    /// What phones are to see. It goes out as one with the next request, or when all tasks wait.
    show: RefCell<Option<Show>>,
    /// The request that calls us again, and when that is.
    alarm: Cell<Option<(u64, Instant)>>,
    /// Linked in, there is nobody to call: the requests wait here.
    #[cfg(not(target_family = "wasm"))]
    out: RefCell<Vec<Vec<u8>>>,
}

impl Host {
    fn send(&self, want: Want, tail: &[u8]) -> u64 {
        if let Some(show) = self.show.take() {
            self.out(Want::Show(show), &[]);
        }
        self.out(want, tail)
    }

    fn out(&self, want: Want, tail: &[u8]) -> u64 {
        let id = self.count.get() + 1;
        self.count.set(id);
        let request = Request { id, want };
        let message = api::pack(&request, tail).expect("a request is always JSON");
        #[cfg(target_family = "wasm")]
        crate::module::send(&message);
        #[cfg(not(target_family = "wasm"))]
        self.out.borrow_mut().push(message);
        id
    }
}

/// Asks for something. It is sent at once, and given up when this is dropped before the answer.
pub fn ask(want: Want, tail: &[u8]) -> Asked {
    HOST.with(|host| {
        let id = host.send(want, tail);
        let (answers, reply) = oneshot::channel();
        host.open.borrow_mut().insert(id, answers);
        Asked { id, reply: Some(reply) }
    })
}

/// The same where nobody waits for the answer.
pub fn tell(want: Want, tail: &[u8]) -> u64 {
    HOST.with(|host| host.send(want, tail))
}

/// Changes what phones see of the session. What comes in one go goes out as one.
pub fn show(new: Show) {
    HOST.with(|host| {
        let mut all = host.show.borrow_mut();
        let all = all.get_or_insert_default();
        let Show { state, line, commands, can_queue, takes_files, screen, ready } = new;
        put(&mut all.state, state);
        put(&mut all.line, line);
        put(&mut all.commands, commands);
        put(&mut all.can_queue, can_queue);
        put(&mut all.takes_files, takes_files);
        put(&mut all.screen, screen);
        put(&mut all.ready, ready);
    });
}

fn put<T>(old: &mut Option<T>, new: Option<T>) {
    if new.is_some() {
        *old = new;
    }
}

/// An answer that is on its way.
#[derive(Debug)]
pub struct Asked {
    id: u64,
    reply: Option<oneshot::Receiver<Answered>>,
}

impl Asked {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// It is to be done, and nobody waits for the answer any more.
    pub fn let_be(mut self) {
        self.reply = None;
        let _ = HOST.try_with(|host| host.open.borrow_mut().remove(&self.id));
    }
}

impl Future for Asked {
    type Output = Result<Answered, Failed>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let reply = self.reply.as_mut().expect("an answer comes once");
        let Poll::Ready(answered) = Pin::new(reply).poll(cx) else { return Poll::Pending };
        self.reply = None;
        Poll::Ready(match answered {
            Ok((Reply::Failed { error, words }, _)) => Err(Failed { error, words }),
            // A word of a newer `kr`. Whoever waits for a yes must not take it for one.
            Ok((Reply::Unknown, _)) => Err(Failed::odd()),
            Ok(answered) => Ok(answered),
            Err(_) => Err(Failed::new(Error::Gone, "the plugin ends")),
        })
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        let Some(mut reply) = self.reply.take() else { return };
        match reply.try_recv() {
            Ok(answered) => unwanted(&answered.0),
            Err(_) => {
                // Not there any more while a thread of a test ends.
                let _ = HOST.try_with(|host| {
                    if host.open.borrow_mut().remove(&self.id).is_some() {
                        host.send(Want::Cancel { id: self.id }, &[]);
                        instance::settled(self.id);
                    }
                });
            }
        }
    }
}

/// An answer that nobody waits for any more. A stream that nobody reads would stay open.
fn unwanted(reply: &Reply) {
    if let Reply::Stream { stream, .. } = reply {
        tell(Want::Close { of: *stream }, &[]);
    }
}

/// One message of `kr`, and all that comes of it until every task waits again.
pub(crate) fn deliver(message: &[u8]) {
    match api::unpack::<Event>(message) {
        Some((Event::Reply { to, reply }, tail)) => answered(to, reply, tail),
        Some((event, tail)) => instance::happened(event, tail),
        // A newer `kr` says something in a way that we don't know. Whoever waits for it hears so.
        None => match api::unpack::<serde_json::Value>(message) {
            Some((event, _)) if event["to"].is_u64() => {
                let words = "kr gave an answer that this plugin doesn't know".to_owned();
                let to = event["to"].as_u64().unwrap_or_default();
                answered(to, Reply::Failed { error: Error::Unknown, words }, &[]);
            }
            // A person's answer names the request that asked.
            Some((event, _)) if event["of"].is_u64() => {
                crate::warning!("a person's answer is of a kind that this plugin doesn't know");
                instance::no_answer(event["of"].as_u64().unwrap_or_default());
            }
            _ => crate::warning!("kr said something that this plugin doesn't know"),
        },
    }
    go_on();
}

/// Lets all tasks go on until they wait, and says when to call us again.
pub(crate) fn go_on() {
    runtime::run();
    HOST.with(|host| {
        if let Some(show) = host.show.take() {
            host.out(Want::Show(show), &[]);
        }
        let Some(due) = runtime::next_due() else { return };
        if let Some((id, at)) = host.alarm.get() {
            // One that comes too early costs a call and no more. Then the next one is set.
            if at <= due {
                return;
            }
            host.out(Want::Cancel { id }, &[]);
        }
        let left = due.saturating_duration_since(Instant::now());
        let ms = left.as_nanos().div_ceil(Duration::from_millis(1).as_nanos());
        let id = host.out(Want::Sleep { ms: ms.try_into().unwrap_or(u32::MAX) }, &[]);
        host.alarm.set(Some((id, due)));
    });
}

fn answered(to: u64, reply: Reply, tail: &[u8]) {
    let waits = HOST.with(|host| {
        if host.alarm.get().is_some_and(|(id, _)| id == to) {
            host.alarm.set(None);
        }
        host.open.borrow_mut().remove(&to)
    });
    instance::settled(to);
    match waits {
        Some(waits) => {
            if let Err((reply, _)) = waits.send((reply, tail.to_vec())) {
                unwanted(&reply);
            }
        }
        // Given up while the answer was on its way, or nobody asked for one.
        None => {
            unwanted(&reply);
            if let Reply::Failed { error, words } = reply {
                crate::info!("kr didn't do request {to}: {error:?} {words}");
                // An older `kr` may not know what was asked.
                instance::no_answer(to);
            }
        }
    }
}

/// What was sent since the last time.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn take_sent() -> Vec<Vec<u8>> {
    HOST.with(|host| std::mem::take(&mut *host.out.borrow_mut()))
}

/// For the next plugin on the same thread.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn clear() {
    HOST.with(|host| {
        let open = std::mem::take(&mut *host.open.borrow_mut());
        drop(open);
        host.show.take();
        host.alarm.set(None);
        host.count.set(0);
        host.out.borrow_mut().clear();
    });
}

/// The answer to something that only works or doesn't.
pub(crate) async fn done(want: Want, tail: &[u8]) -> Result<(), Failed> {
    ask(want, tail).await.map(|_| ())
}

/// The answer to a question with yes or no.
pub(crate) async fn yes(want: Want) -> Result<bool, Failed> {
    match ask(want, &[]).await? {
        (Reply::Yes, _) => Ok(true),
        (Reply::No, _) => Ok(false),
        _ => Err(Failed::odd()),
    }
}

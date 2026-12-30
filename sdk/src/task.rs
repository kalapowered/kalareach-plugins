// SPDX-License-Identifier: Apache-2.0

//! Tasks and sets of them, as in `tokio::task`. They needn't be `Send`: there is one thread.

use crate::runtime::{self, Ended};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// Why a task came to nothing: somebody stopped it. One that panics ends the whole plugin.
#[derive(Debug)]
pub struct JoinError(());

impl JoinError {
    pub fn is_cancelled(&self) -> bool {
        true
    }

    pub fn is_panic(&self) -> bool {
        false
    }
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the task was stopped")
    }
}

impl std::error::Error for JoinError {}

/// Where one task or a whole set leaves what it came to.
struct Results<T> {
    done: RefCell<VecDeque<(u64, Result<T, JoinError>)>>,
    waker: RefCell<Option<Waker>>,
}

impl<T> Results<T> {
    fn new() -> Rc<Results<T>> {
        Rc::new(Results { done: RefCell::default(), waker: RefCell::default() })
    }

    fn poll(&self, cx: &mut Context<'_>) -> Poll<(u64, Result<T, JoinError>)> {
        if let Some(first) = self.done.borrow_mut().pop_front() {
            return Poll::Ready(first);
        }
        *self.waker.borrow_mut() = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// One task's own place there.
struct Place<T> {
    results: Rc<Results<T>>,
    task: Cell<u64>,
    over: Cell<bool>,
}

impl<T> Place<T> {
    fn leave(&self, result: Result<T, JoinError>) {
        self.over.set(true);
        self.results.done.borrow_mut().push_back((self.task.get(), result));
        let waker = self.results.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Ended for Place<T> {
    fn stopped(&self) {
        self.leave(Err(JoinError(())));
    }
}

/// Something of a task that is the same whatever it comes to.
trait Any {
    fn task(&self) -> u64;
    fn is_over(&self) -> bool;
}

impl<T> Any for Place<T> {
    fn task(&self) -> u64 {
        self.task.get()
    }

    fn is_over(&self) -> bool {
        self.over.get()
    }
}

fn start<F>(future: F, results: Rc<Results<F::Output>>) -> Rc<Place<F::Output>>
where
    F: Future + 'static,
{
    let place = Rc::new(Place { results, task: Cell::new(0), over: Cell::new(false) });
    let leaves = place.clone();
    let work = async move {
        let result = future.await;
        leaves.leave(Ok(result));
    };
    place.task.set(runtime::start(Box::pin(work), place.clone()));
    place
}

/// Begins a task. It goes on by itself, also when nobody keeps the handle.
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + 'static,
{
    JoinHandle(start(future, Results::new()))
}

/// For code that reckons for a while. There is no other thread to do it on, so it holds up all else
/// in this plugin, and nothing outside it.
pub fn spawn_blocking<F, T>(work: F) -> JoinHandle<T>
where
    F: FnOnce() -> T + 'static,
    T: 'static,
{
    spawn(async move { work() })
}

/// Lets the other tasks have a turn first.
pub async fn yield_now() {
    runtime::give_way().await;
}

/// What a task comes to, once it is awaited.
pub struct JoinHandle<T>(Rc<Place<T>>);

impl<T> JoinHandle<T> {
    /// It is dropped at its next turn, where it stands.
    pub fn abort(&self) {
        runtime::stop(self.0.task());
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_over()
    }
}

impl<T: 'static> JoinHandle<T> {
    pub fn abort_handle(&self) -> AbortHandle {
        AbortHandle(self.0.clone())
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.results.poll(cx).map(|(_, result)| result)
    }
}

impl<T> fmt::Debug for JoinHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JoinHandle({})", self.0.task())
    }
}

/// A task that is stopped when nobody keeps this any more, as in `tokio_util`.
#[derive(Debug)]
pub struct AbortOnDropHandle<T>(JoinHandle<T>);

impl<T> AbortOnDropHandle<T> {
    pub fn new(handle: JoinHandle<T>) -> AbortOnDropHandle<T> {
        AbortOnDropHandle(handle)
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }
}

impl<T> Future for AbortOnDropHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx)
    }
}

impl<T> Drop for AbortOnDropHandle<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Stops a task.
#[derive(Clone)]
pub struct AbortHandle(Rc<dyn Any>);

impl AbortHandle {
    pub fn abort(&self) {
        runtime::stop(self.0.task());
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_over()
    }
}

impl fmt::Debug for AbortHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AbortHandle({})", self.0.task())
    }
}

/// Tasks that belong together. Those that still run are stopped with the set.
pub struct JoinSet<T> {
    results: Rc<Results<T>>,
    running: HashMap<u64, AbortHandle>,
}

impl<T> Default for JoinSet<T> {
    fn default() -> Self {
        JoinSet::new()
    }
}

impl<T> JoinSet<T> {
    pub fn new() -> JoinSet<T> {
        JoinSet { results: Results::new(), running: HashMap::new() }
    }

    /// How many there are whose result nobody has taken.
    pub fn len(&self) -> usize {
        self.running.len()
    }

    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    /// The result of the next one that is done, or nothing if the set is empty.
    pub async fn join_next(&mut self) -> Option<Result<T, JoinError>> {
        if self.running.is_empty() {
            return None;
        }
        let (task, result) = poll_fn(|cx| self.results.poll(cx)).await;
        self.running.remove(&task);
        Some(result)
    }

    /// The same if one is done already.
    pub fn try_join_next(&mut self) -> Option<Result<T, JoinError>> {
        let (task, result) = self.results.done.borrow_mut().pop_front()?;
        self.running.remove(&task);
        Some(result)
    }

    pub fn abort_all(&mut self) {
        self.running.values().for_each(AbortHandle::abort);
    }

    /// Stops all and waits until they are gone.
    pub async fn shutdown(&mut self) {
        self.abort_all();
        while self.join_next().await.is_some() {}
    }

    /// Lets them go on without the set.
    pub fn detach_all(&mut self) {
        self.running.clear();
        self.results = Results::new();
    }
}

impl<T: 'static> JoinSet<T> {
    pub fn spawn<F>(&mut self, future: F) -> AbortHandle
    where
        F: Future<Output = T> + 'static,
    {
        let handle = AbortHandle(start(future, self.results.clone()));
        self.running.insert(handle.0.task(), handle.clone());
        handle
    }
}

impl<T> Drop for JoinSet<T> {
    fn drop(&mut self) {
        self.abort_all();
    }
}

impl<T> fmt::Debug for JoinSet<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JoinSet({})", self.len())
    }
}

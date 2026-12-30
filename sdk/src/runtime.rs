// SPDX-License-Identifier: Apache-2.0

//! The tasks of a plugin and what wakes them. All of them share the one thread: [`run`] goes on until
//! each waits for something, and then the plugin gives control back to `kr`, saying when it wants to
//! be called again ([`next_due`]) if nothing happens before that.

use crate::time::Instant;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

thread_local! {
    static RUNTIME: Runtime = Runtime::default();
}

#[derive(Default)]
struct Runtime {
    tasks: RefCell<HashMap<u64, Task>>,
    ready: Arc<Ready>,
    timers: RefCell<BTreeMap<(Instant, u64), Waker>>,
    /// Numbers the tasks and the timers.
    count: Cell<u64>,
}

impl Runtime {
    fn number(&self) -> u64 {
        self.count.set(self.count.get() + 1);
        self.count.get()
    }
}

/// The tasks to go on with, in the order in which they were woken. Locked, because a waker may go to
/// another thread by its type, though a plugin has none.
#[derive(Default)]
struct Ready(Mutex<VecDeque<u64>>);

impl Ready {
    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<u64>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

type Work = Pin<Box<dyn Future<Output = ()>>>;

struct Task {
    /// Away while it runs.
    work: Option<Work>,
    wakes: Arc<Wakes>,
    /// Somebody gave it up: it is dropped at its next turn.
    stopped: bool,
    ended: Rc<dyn Ended>,
}

/// Whoever waits for a task.
pub(crate) trait Ended {
    /// It was dropped before it was done.
    fn stopped(&self);
}

struct Wakes {
    task: u64,
    waits: AtomicBool,
    ready: Arc<Ready>,
}

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.waits.swap(true, Ordering::Relaxed) {
            self.ready.queue().push_back(self.task);
        }
    }
}

pub(crate) fn start(work: Work, ended: Rc<dyn Ended>) -> u64 {
    RUNTIME.with(|runtime| {
        let task = runtime.number();
        let wakes =
            Arc::new(Wakes { task, waits: AtomicBool::new(false), ready: runtime.ready.clone() });
        wakes.wake_by_ref();
        let entry = Task { work: Some(work), wakes, stopped: false, ended };
        runtime.tasks.borrow_mut().insert(task, entry);
        task
    })
}

pub(crate) fn stop(task: u64) {
    // Not there any more while a thread of a test ends.
    let _ = RUNTIME.try_with(|runtime| {
        if let Some(entry) = runtime.tasks.borrow_mut().get_mut(&task) {
            entry.stopped = true;
            entry.wakes.wake_by_ref();
        }
    });
}

/// Goes on with every task that can, until all of them wait.
pub fn run() {
    RUNTIME.with(|runtime| {
        loop {
            let due = runtime.due();
            let next = runtime.ready.queue().pop_front();
            match next {
                Some(task) => runtime.turn(task),
                None if due => {}
                None => return,
            }
        }
    });
}

/// When the first timer is due, if there is one.
pub fn next_due() -> Option<Instant> {
    RUNTIME.with(|runtime| runtime.timers.borrow().keys().next().map(|(at, _)| *at))
}

impl Runtime {
    /// Wakes whoever waits for a moment that has passed. True if there was anybody.
    fn due(&self) -> bool {
        let now = Instant::now();
        let mut any = false;
        loop {
            let first = {
                let mut timers = self.timers.borrow_mut();
                match timers.first_entry() {
                    Some(first) if first.key().0 <= now => first.remove(),
                    _ => return any,
                }
            };
            any = true;
            first.wake();
        }
    }

    fn turn(&self, task: u64) {
        let (mut work, wakes) = {
            let mut tasks = self.tasks.borrow_mut();
            let Some(entry) = tasks.get_mut(&task) else { return };
            // From here on it can be woken again, also by itself.
            entry.wakes.waits.store(false, Ordering::Relaxed);
            if entry.stopped {
                let entry = tasks.remove(&task);
                // What it held may start or stop others as it goes.
                drop(tasks);
                if let Some(Task { work, ended, .. }) = entry {
                    drop(work);
                    ended.stopped();
                }
                return;
            }
            let Some(work) = entry.work.take() else { return };
            (work, entry.wakes.clone())
        };
        let waker = Waker::from(wakes);
        let done = work.as_mut().poll(&mut Context::from_waker(&waker)).is_ready();
        let mut tasks = self.tasks.borrow_mut();
        if !done && let Some(entry) = tasks.get_mut(&task) {
            entry.work = Some(work);
            return;
        }
        let entry = tasks.remove(&task);
        // What it held or came to may start or stop others as it goes.
        drop(tasks);
        drop((work, entry));
    }
}

/// Wakes its task at a moment, for as long as it is kept.
#[derive(Debug)]
pub(crate) struct Timer(Instant, u64);

impl Timer {
    pub(crate) fn new(at: Instant, waker: &Waker) -> Timer {
        RUNTIME.with(|runtime| {
            let timer = Timer(at, runtime.number());
            runtime.timers.borrow_mut().insert((timer.0, timer.1), waker.clone());
            timer
        })
    }

    pub(crate) fn wake(&self, waker: &Waker) {
        RUNTIME.with(|runtime| {
            runtime.timers.borrow_mut().insert((self.0, self.1), waker.clone());
        });
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let _ = RUNTIME.try_with(|runtime| {
            let waker = runtime.timers.borrow_mut().remove(&(self.0, self.1));
            drop(waker);
        });
    }
}

/// Drops all tasks and timers, for the next test on the same thread.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn clear() {
    RUNTIME.with(|runtime| {
        loop {
            let tasks = std::mem::take(&mut *runtime.tasks.borrow_mut());
            if tasks.is_empty() {
                break;
            }
            // Outside the borrow: what they held may start or stop others as it goes.
            drop(tasks);
        }
        runtime.timers.borrow_mut().clear();
        runtime.ready.queue().clear();
    });
}

/// Lets the others have a turn first.
pub(crate) fn give_way() -> impl Future<Output = ()> {
    let mut gave = false;
    std::future::poll_fn(move |cx| {
        if gave {
            return Poll::Ready(());
        }
        gave = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
}

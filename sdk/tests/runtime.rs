// SPDX-License-Identifier: Apache-2.0

//! The runtime does what `tokio` does, on a clock that the test moves.

use kr_plugin::sync::{Notify, mpsc, oneshot, watch};
use kr_plugin::task::{AbortOnDropHandle, JoinSet, yield_now};
use kr_plugin::testing::{advance, begin, block_on};
use kr_plugin::time::{
    Duration, Instant, MissedTickBehavior, SystemTime, UNIX_EPOCH, interval, sleep, sleep_until,
    timeout, timeout_at,
};
use kr_plugin::{join, pin, runtime, select, spawn};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn timers_come_in_the_order_of_their_moments_and_take_no_time() {
    let real = std::time::Instant::now();
    block_on(async {
        let began = Instant::now();
        let (told, mut tells) = mpsc::unbounded_channel();
        for hours in [3, 1, 2] {
            let told = told.clone();
            spawn(async move {
                sleep(hours * 3_600 * SECOND).await;
                told.send(hours).unwrap();
            });
        }
        let mut order = Vec::new();
        for _ in 0..3 {
            order.push(tells.recv().await.unwrap());
        }
        assert_eq!(order, [1, 2, 3]);
        assert_eq!(began.elapsed(), 3 * 3_600 * SECOND);
        let day = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        assert_eq!(day.as_secs(), 1_767_225_600 + 3 * 3_600);
    });
    assert!(real.elapsed() < SECOND);
}

#[test]
fn a_timeout_drops_what_took_too_long() {
    struct Dropped(Rc<Cell<bool>>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    block_on(async {
        let gone = Rc::new(Cell::new(false));
        let held = Dropped(gone.clone());
        let late = timeout(SECOND, async move {
            sleep(2 * SECOND).await;
            drop(held);
        });
        assert!(late.await.is_err());
        assert!(gone.get());
        assert_eq!(timeout(SECOND, async { 7 }).await, Ok(7));
        // What is ready at the last moment counts.
        let until = Instant::now() + SECOND;
        assert!(timeout_at(until, sleep_until(until)).await.is_ok());
    });
}

#[test]
fn select_takes_the_branch_that_is_there_and_keeps_the_rest() {
    block_on(async {
        let (say, mut said) = mpsc::channel(4);
        let (state, mut watched) = watch::channel(0);
        let woken = Rc::new(Notify::new());
        let wakes = woken.clone();
        spawn(async move {
            sleep(SECOND).await;
            say.send("word").await.unwrap();
            sleep(SECOND).await;
            state.send_replace(1);
            sleep(SECOND).await;
            wakes.notify_one();
        });
        let mut seen = Vec::new();
        let end = sleep(10 * SECOND);
        pin!(end);
        loop {
            select! {
                Some(word) = said.recv() => seen.push(word),
                Ok(()) = watched.changed() => seen.push("state"),
                () = woken.notified() => seen.push("woken"),
                () = &mut end => break,
            }
        }
        assert_eq!(seen, ["word", "state", "woken"]);
        let (one, other) = join!(async { 1 }, async {
            yield_now().await;
            2
        });
        assert_eq!((one, other), (1, 2));
    });
}

#[test]
fn a_set_gives_its_results_as_they_come_and_stops_the_rest_with_it() {
    block_on(async {
        let ran = Rc::new(RefCell::new(Vec::new()));
        let mut set = JoinSet::new();
        for seconds in [2, 1, 9] {
            let ran = ran.clone();
            set.spawn(async move {
                sleep(seconds * SECOND).await;
                ran.borrow_mut().push(seconds);
                seconds
            });
        }
        let stopped = set.spawn(async { std::future::pending().await });
        assert_eq!(set.join_next().await.unwrap().unwrap(), 1);
        assert_eq!(set.join_next().await.unwrap().unwrap(), 2);
        stopped.abort();
        assert!(set.join_next().await.unwrap().unwrap_err().is_cancelled());
        assert_eq!(set.len(), 1);
        drop(set);
        sleep(20 * SECOND).await;
        assert_eq!(*ran.borrow(), [1, 2]);
        assert!(JoinSet::<()>::new().join_next().await.is_none());
    });
}

#[test]
fn a_task_can_be_stopped_by_anybody_also_by_itself() {
    block_on(async {
        let (give, take) = oneshot::channel::<()>();
        let task = spawn(async move {
            let _kept = give;
            std::future::pending::<()>().await;
        });
        task.abort();
        assert!(!task.is_finished());
        // What it held is dropped with it.
        assert!(take.await.is_err());
        assert!(task.await.unwrap_err().is_cancelled());

        let own = Rc::new(RefCell::new(None));
        let mine = own.clone();
        let task = spawn(async move {
            let own = mine.borrow_mut().take();
            if let Some(own) = own {
                kr_plugin::task::AbortHandle::abort(&own);
            }
            yield_now().await;
            unreachable!("it goes no further");
        });
        *own.borrow_mut() = Some(task.abort_handle());
        assert!(task.await.unwrap_err().is_cancelled());
    });
}

#[test]
fn what_a_task_comes_to_can_stop_others_as_it_goes() {
    block_on(async {
        let (give, take) = oneshot::channel::<()>();
        // Nobody waits for it, so what it gives back is dropped as it ends.
        drop(spawn(async move {
            let other = spawn(async move {
                let _kept = give;
                std::future::pending::<()>().await;
            });
            Some(AbortOnDropHandle::new(other))
        }));
        assert!(take.await.is_err());
    });
}

#[test]
fn an_interval_makes_up_for_what_was_missed_or_not() {
    block_on(async {
        let began = Instant::now();
        let mut beat = interval(SECOND);
        beat.tick().await;
        beat.tick().await;
        assert_eq!(began.elapsed(), SECOND);
        sleep(3 * SECOND).await;
        for _ in 0..3 {
            beat.tick().await;
        }
        assert_eq!(began.elapsed(), 4 * SECOND);

        beat.set_missed_tick_behavior(MissedTickBehavior::Skip);
        sleep(SECOND * 5 / 2).await;
        beat.tick().await;
        assert_eq!(began.elapsed(), SECOND * 13 / 2);
        beat.tick().await;
        assert_eq!(began.elapsed(), 7 * SECOND);
        // Late by exactly one, so the next one isn't there yet.
        for missed in [MissedTickBehavior::Skip, MissedTickBehavior::Delay] {
            let began = Instant::now();
            let mut beat = interval(SECOND);
            beat.set_missed_tick_behavior(missed);
            beat.tick().await;
            sleep(2 * SECOND).await;
            beat.tick().await;
            beat.tick().await;
            assert_eq!(began.elapsed(), 3 * SECOND, "{missed:?}");
        }
    });
}

#[test]
fn the_plugin_says_when_it_wants_to_be_called_again() {
    begin();
    let woke = Rc::new(Cell::new(0));
    let count = woke.clone();
    spawn(async move {
        loop {
            sleep(SECOND).await;
            count.set(count.get() + 1);
        }
    });
    assert_eq!(runtime::next_due(), None);
    runtime::run();
    assert_eq!(runtime::next_due(), Some(Instant::now() + SECOND));
    advance(SECOND * 7 / 2);
    assert_eq!(woke.get(), 3);
    assert_eq!(runtime::next_due(), Some(Instant::now() + SECOND / 2));
    // A timer that nobody waits for any more isn't one.
    begin();
    assert_eq!(runtime::next_due(), None);
    let handle = spawn(sleep(SECOND));
    runtime::run();
    handle.abort();
    runtime::run();
    assert_eq!(runtime::next_due(), None);
}

#[test]
#[should_panic(expected = "nothing is left to happen")]
fn a_test_that_waits_for_nothing_fails() {
    block_on(std::future::pending::<()>());
}

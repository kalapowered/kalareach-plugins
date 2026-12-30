// SPDX-License-Identifier: Apache-2.0

//! Clocks and timers. [`Instant`] and [`SystemTime`] stand for those of the standard library, which
//! have no clock to read in a plugin.

use crate::{clock, runtime};
use std::fmt;
use std::future::{Future, IntoFuture, poll_fn};
use std::ops::{Add, AddAssign, Sub, SubAssign};
use std::pin::Pin;
use std::task::{Context, Poll};
pub use std::time::Duration;

/// About thirty years: what a deadline that can't be reckoned becomes.
const FAR: Duration = Duration::from_secs(86_400 * 365 * 30);

/// A moment on a clock that never goes back. It says nothing about the time of day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(Duration);

impl Instant {
    pub fn now() -> Instant {
        Instant(clock::steady())
    }

    pub fn elapsed(&self) -> Duration {
        Instant::now().duration_since(*self)
    }

    /// Nothing if `earlier` is later.
    pub fn duration_since(&self, earlier: Instant) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    pub fn saturating_duration_since(&self, earlier: Instant) -> Duration {
        self.duration_since(earlier)
    }

    pub fn checked_duration_since(&self, earlier: Instant) -> Option<Duration> {
        self.0.checked_sub(earlier.0)
    }

    pub fn checked_add(&self, duration: Duration) -> Option<Instant> {
        self.0.checked_add(duration).map(Instant)
    }

    pub fn checked_sub(&self, duration: Duration) -> Option<Instant> {
        self.0.checked_sub(duration).map(Instant)
    }
}

impl fmt::Debug for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Instant({:?})", self.0)
    }
}

impl Add<Duration> for Instant {
    type Output = Instant;
    fn add(self, duration: Duration) -> Instant {
        self.checked_add(duration).expect("a moment that can be reckoned")
    }
}

impl AddAssign<Duration> for Instant {
    fn add_assign(&mut self, duration: Duration) {
        *self = *self + duration;
    }
}

impl Sub<Duration> for Instant {
    type Output = Instant;
    /// The clock of a plugin begins with the program that runs it, so there may be nothing before.
    fn sub(self, duration: Duration) -> Instant {
        Instant(self.0.saturating_sub(duration))
    }
}

impl SubAssign<Duration> for Instant {
    fn sub_assign(&mut self, duration: Duration) {
        *self = *self - duration;
    }
}

impl Sub<Instant> for Instant {
    type Output = Duration;
    fn sub(self, earlier: Instant) -> Duration {
        self.duration_since(earlier)
    }
}

/// The time of day, as the computer has it. It can be set, also backwards.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SystemTime(Duration);

pub const UNIX_EPOCH: SystemTime = SystemTime::UNIX_EPOCH;

/// How much later the moment was that was meant to be earlier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemTimeError(Duration);

impl SystemTimeError {
    pub fn duration(&self) -> Duration {
        self.0
    }
}

impl fmt::Display for SystemTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "that moment is {:?} later", self.0)
    }
}

impl std::error::Error for SystemTimeError {}

impl SystemTime {
    pub const UNIX_EPOCH: SystemTime = SystemTime(Duration::ZERO);

    pub fn now() -> SystemTime {
        SystemTime(clock::wall())
    }

    pub fn duration_since(&self, earlier: SystemTime) -> Result<Duration, SystemTimeError> {
        self.0.checked_sub(earlier.0).ok_or_else(|| SystemTimeError(earlier.0 - self.0))
    }

    pub fn elapsed(&self) -> Result<Duration, SystemTimeError> {
        SystemTime::now().duration_since(*self)
    }

    pub fn checked_add(&self, duration: Duration) -> Option<SystemTime> {
        self.0.checked_add(duration).map(SystemTime)
    }

    pub fn checked_sub(&self, duration: Duration) -> Option<SystemTime> {
        self.0.checked_sub(duration).map(SystemTime)
    }
}

impl fmt::Debug for SystemTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SystemTime({:?})", self.0)
    }
}

impl Add<Duration> for SystemTime {
    type Output = SystemTime;
    fn add(self, duration: Duration) -> SystemTime {
        self.checked_add(duration).expect("a time that can be reckoned")
    }
}

impl AddAssign<Duration> for SystemTime {
    fn add_assign(&mut self, duration: Duration) {
        *self = *self + duration;
    }
}

impl Sub<Duration> for SystemTime {
    type Output = SystemTime;
    fn sub(self, duration: Duration) -> SystemTime {
        self.checked_sub(duration).expect("a time after 1970")
    }
}

/// Done at its moment, see [`sleep`].
#[must_use = "it waits only while it is awaited"]
#[derive(Debug)]
pub struct Sleep {
    until: Instant,
    timer: Option<runtime::Timer>,
}

pub fn sleep(duration: Duration) -> Sleep {
    sleep_until(soon(duration))
}

pub fn sleep_until(until: Instant) -> Sleep {
    Sleep { until, timer: None }
}

fn soon(duration: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(duration).unwrap_or(now + FAR)
}

impl Sleep {
    pub fn deadline(&self) -> Instant {
        self.until
    }

    pub fn is_elapsed(&self) -> bool {
        Instant::now() >= self.until
    }

    pub fn reset(mut self: Pin<&mut Self>, until: Instant) {
        self.until = until;
        self.timer = None;
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.is_elapsed() {
            self.timer = None;
            return Poll::Ready(());
        }
        let until = self.until;
        match &self.timer {
            Some(timer) => timer.wake(cx.waker()),
            None => self.timer = Some(runtime::Timer::new(until, cx.waker())),
        }
        Poll::Pending
    }
}

pub mod error {
    use std::fmt;

    /// It took too long.
    #[derive(Debug, PartialEq, Eq)]
    pub struct Elapsed(pub(super) ());

    impl fmt::Display for Elapsed {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("it took too long")
        }
    }

    impl std::error::Error for Elapsed {}
}

/// What the future comes to, unless it takes longer. Then it is dropped where it stands.
pub async fn timeout<F: IntoFuture>(
    duration: Duration,
    future: F,
) -> Result<F::Output, error::Elapsed> {
    timeout_at(soon(duration), future).await
}

pub async fn timeout_at<F: IntoFuture>(
    until: Instant,
    future: F,
) -> Result<F::Output, error::Elapsed> {
    let mut future = std::pin::pin!(future.into_future());
    let mut late = std::pin::pin!(sleep_until(until));
    poll_fn(|cx| match future.as_mut().poll(cx) {
        Poll::Ready(done) => Poll::Ready(Ok(done)),
        Poll::Pending => late.as_mut().poll(cx).map(|()| Err(error::Elapsed(()))),
    })
    .await
}

/// Comes again and again, see [`interval`].
#[derive(Debug)]
pub struct Interval {
    next: Pin<Box<Sleep>>,
    period: Duration,
    missed: MissedTickBehavior,
}

/// What an [`Interval`] does about ticks that nobody took in time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissedTickBehavior {
    /// They come at once, one after the other.
    #[default]
    Burst,
    /// The next one is a whole period after the late one.
    Delay,
    /// They are left out.
    Skip,
}

/// The first tick is at once.
pub fn interval(period: Duration) -> Interval {
    interval_at(Instant::now(), period)
}

pub fn interval_at(start: Instant, period: Duration) -> Interval {
    assert!(!period.is_zero(), "an interval takes some time");
    Interval { next: Box::pin(sleep_until(start)), period, missed: MissedTickBehavior::Burst }
}

impl Interval {
    pub async fn tick(&mut self) -> Instant {
        self.next.as_mut().await;
        let due = self.next.deadline();
        let now = Instant::now();
        let next = match self.missed {
            MissedTickBehavior::Delay if now >= due + self.period => now + self.period,
            MissedTickBehavior::Skip if now >= due + self.period => {
                let over = now.duration_since(due).as_nanos() % self.period.as_nanos();
                now + self.period - Duration::from_nanos(u64::try_from(over).unwrap_or(0))
            }
            _ => due + self.period,
        };
        self.next.as_mut().reset(next);
        due
    }

    pub fn reset(&mut self) {
        self.next.as_mut().reset(Instant::now() + self.period);
    }

    pub fn period(&self) -> Duration {
        self.period
    }

    pub fn set_missed_tick_behavior(&mut self, missed: MissedTickBehavior) {
        self.missed = missed;
    }
}

/// Milliseconds since 1970, as items and phones count.
pub fn now() -> u64 {
    clock::wall().as_millis() as u64
}

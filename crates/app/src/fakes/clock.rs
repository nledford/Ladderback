use std::sync::Mutex;
use std::task::Poll;

use async_trait::async_trait;
use domain::{SignedDuration, Timestamp};
use futures::channel::oneshot;

use crate::ports::Clock;

/// A clock that only moves when told to.
///
/// In manual mode, [`advance`](Self::advance) moves time and wakes every
/// sleeper whose deadline has come. In auto-advancing mode, a sleeper jumps
/// time straight to its deadline, so a scenario that sleeps for hours
/// finishes at once with the right timestamps.
///
/// Monotonic time starts at zero and moves with wall-clock time, except
/// while the machine sleeps ([`suspend`](Self::suspend)).
///
/// In `app`'s own unit tests, making one begins a time limit on the test
/// (`testkit::test_limit`), which ends as the clock is dropped. A mutant
/// that makes a wait on the clock never end, or a loop on it never wait,
/// stops the test binary within the limit rather than holding it until the
/// mutant's timeout, naming the test and the line that made the clock
/// (#2044).
pub struct FakeClock {
    auto_advance: bool,
    state: Mutex<State>,
    #[cfg(test)]
    _limit: testkit::test_limit::TestLimit,
}

/// When a sleeper wakes: at a wall-clock time, or at a monotonic one.
#[derive(Clone, Copy)]
enum Deadline {
    Wall(Timestamp),
    Monotonic(SignedDuration),
}

struct State {
    now: Timestamp,
    monotonic: SignedDuration,
    sleepers: Vec<(Deadline, oneshot::Sender<()>)>,
    /// Those waiting for a sleeper to register
    /// ([`next_sleeper`](FakeClock::next_sleeper)), told as one does.
    awaiting_sleeper: Vec<oneshot::Sender<()>>,
    /// How many sleeps in a row were over at once since one waited or the
    /// clock last gave way to its runtime.
    over_at_once: u32,
}

/// How many sleeps in a row a clock lets be over at once before it gives
/// way to its runtime, as tokio's timers do once their task has spent its
/// budget of 128.
const GIVE_WAY_AFTER: u32 = 128;

impl State {
    fn has_passed(&self, deadline: Deadline) -> bool {
        match deadline {
            Deadline::Wall(at) => at <= self.now,
            Deadline::Monotonic(at) => at <= self.monotonic,
        }
    }

    /// Moves both clocks on by `by`, if it is positive.
    fn advance(&mut self, by: SignedDuration) {
        let by = by.max(SignedDuration::ZERO);
        self.now = self.now.saturating_add(by).unwrap_or(self.now);
        self.monotonic = self.monotonic.saturating_add(by);
        self.wake_due();
    }

    /// Counts a sleep over at once; whether it spent the budget, so the
    /// sleep gives way to its runtime before it ends.
    fn over_at_once(&mut self) -> bool {
        self.over_at_once += 1;
        if self.over_at_once < GIVE_WAY_AFTER {
            return false;
        }
        self.over_at_once = 0;
        true
    }

    fn wake_due(&mut self) {
        // A dropped receiver means the sleeper was canceled; nothing to wake.
        let due: Vec<_> = self
            .sleepers
            .extract_if(.., |(deadline, _)| match deadline {
                Deadline::Wall(at) => *at <= self.now,
                Deadline::Monotonic(at) => *at <= self.monotonic,
            })
            .collect();
        for (_, wake) in due {
            let _ = wake.send(());
        }
    }

    /// How long until the first waiting sleeper's deadline; `None` when
    /// nothing waits. A sleeper whose sleep was dropped waits for nothing.
    fn until_next_sleeper(&mut self) -> Option<SignedDuration> {
        self.sleepers.retain(|(_, wake)| !wake.is_canceled());
        self.sleepers
            .iter()
            .map(|(deadline, _)| match *deadline {
                Deadline::Wall(at) => at.duration_since(self.now),
                Deadline::Monotonic(at) => at.saturating_sub(self.monotonic),
            })
            .min()
    }
}

impl FakeClock {
    #[track_caller]
    pub fn new(start: Timestamp) -> Self {
        Self::with_mode(start, false)
    }

    #[track_caller]
    pub fn auto_advancing(start: Timestamp) -> Self {
        Self::with_mode(start, true)
    }

    /// `#[track_caller]`, as both constructors are, so the time limit a
    /// clock begins in `app`'s unit tests names the line that made it.
    #[track_caller]
    fn with_mode(start: Timestamp, auto_advance: bool) -> Self {
        Self {
            auto_advance,
            state: Mutex::new(State {
                now: start,
                monotonic: SignedDuration::ZERO,
                sleepers: Vec::new(),
                awaiting_sleeper: Vec::new(),
                over_at_once: 0,
            }),
            #[cfg(test)]
            _limit: testkit::test_limit::begin(),
        }
    }

    pub fn advance(&self, by: SignedDuration) {
        self.lock().advance(by);
    }

    /// The machine sleeps for `by`: wall-clock time moves on, monotonic
    /// time stands still. A sleeper on wall-clock time whose deadline passes
    /// wakes; one on monotonic time waits on for the rest of its time.
    pub fn suspend(&self, by: SignedDuration) {
        let mut state = self.lock();
        let by = by.max(SignedDuration::ZERO);
        state.now = state.now.saturating_add(by).unwrap_or(state.now);
        state.wake_due();
    }

    /// The wall clock is set back by `by`, as time sync or a person can set
    /// it: monotonic time doesn't move, and no sleeper wakes.
    pub fn set_back(&self, by: SignedDuration) {
        let mut state = self.lock();
        let by = by.max(SignedDuration::ZERO);
        state.now = state.now.saturating_sub(by).unwrap_or(state.now);
    }

    /// How many sleepers are waiting for time to move; one whose sleep was
    /// dropped waits for nothing. A test driving a manual clock waits for
    /// one before each [`advance`](Self::advance): moving time before the
    /// sleeper registers would skip its deadline.
    pub fn sleepers(&self) -> usize {
        let mut state = self.lock();
        state.sleepers.retain(|(_, wake)| !wake.is_canceled());
        state.sleepers.len()
    }

    /// How long until the first waiting sleeper's deadline, as
    /// [`advance`](Self::advance) counts it; `None` when nothing waits. A
    /// test that moves time by this much wakes that sleeper and no other
    /// with a later deadline, so it can step a loop that sleeps on the
    /// clock from one wake to the next.
    pub fn until_next_sleeper(&self) -> Option<SignedDuration> {
        self.lock().until_next_sleeper()
    }

    /// [`until_next_sleeper`](Self::until_next_sleeper) once a sleeper
    /// waits: at once if one does, else as soon as one registers. A test
    /// whose loop runs on another thread waits on this rather than polling
    /// on real time, so it takes no longer under coarse timers, as macOS
    /// gives a process of background priority (#2044).
    pub async fn next_sleeper(&self) -> SignedDuration {
        loop {
            let registered = {
                let mut state = self.lock();
                if let Some(next) = state.until_next_sleeper() {
                    return next;
                }
                let (told, registered) = oneshot::channel();
                state.awaiting_sleeper.push(told);
                registered
            };
            // The sender lives in `state` until a sleeper registers, so this
            // only errs if the clock is dropped, which `&self` rules out.
            let _ = registered.await;
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic while holding this lock leaves plain data; keep using it.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until `deadline` passes; in auto-advancing mode, moves both
    /// clocks on to it at once. Every [`GIVE_WAY_AFTER`]th sleep in a row
    /// that is over at once gives way to its runtime before it ends, as a
    /// real timer does: a loop whose every sleep on this clock is over at
    /// once still lets the runtime's other tasks and timers run, so a test's
    /// own timeout can end it.
    async fn wait_for(&self, deadline: Deadline) {
        let (woken, gives_way) = {
            let mut state = self.lock();
            if state.has_passed(deadline) {
                (None, state.over_at_once())
            } else if self.auto_advance {
                let by = match deadline {
                    Deadline::Wall(at) => at.duration_since(state.now),
                    Deadline::Monotonic(at) => at.saturating_sub(state.monotonic),
                };
                state.advance(by);
                (None, state.over_at_once())
            } else {
                state.over_at_once = 0;
                let (wake, woken) = oneshot::channel();
                state.sleepers.push((deadline, wake));
                for told in state.awaiting_sleeper.drain(..) {
                    let _ = told.send(());
                }
                (Some(woken), false)
            }
        };
        if gives_way {
            give_way().await;
        }
        // The sender lives in `state` until the deadline passes, so this only
        // errors if the clock itself is dropped; then nobody can advance it.
        if let Some(woken) = woken {
            let _ = woken.await;
        }
    }
}

/// Returns `Pending` once, waking its task at once: the runtime runs its
/// other tasks and timers before this one goes on. `app` has no runtime of
/// its own, so this doesn't use one's.
async fn give_way() {
    let mut gave_way = false;
    futures::future::poll_fn(|context| {
        if gave_way {
            return Poll::Ready(());
        }
        gave_way = true;
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

#[async_trait]
impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        self.lock().now
    }

    fn monotonic(&self) -> SignedDuration {
        self.lock().monotonic
    }

    async fn sleep_until(&self, deadline: Timestamp) {
        self.wait_for(Deadline::Wall(deadline)).await;
    }

    async fn sleep(&self, duration: SignedDuration) {
        let deadline = self.lock().monotonic.saturating_add(duration);
        self.wait_for(Deadline::Monotonic(deadline)).await;
    }
}

#[cfg(test)]
mod tests {
    use futures::poll;

    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    /// How long until the nearest deadline a sleep still waits for, on
    /// either clock: a sleep dropped waits for nothing.
    #[tokio::test]
    async fn the_next_sleeper_is_the_nearest_deadline_still_waited_for() {
        let clock = FakeClock::new(at(0));
        assert_eq!(clock.until_next_sleeper(), None);
        let mut monotonic = clock.sleep(SignedDuration::from_secs(30));
        let mut wall = clock.sleep_until(at(20));
        assert!(poll!(&mut monotonic).is_pending());
        assert!(poll!(&mut wall).is_pending());
        clock.advance(SignedDuration::from_secs(5));
        assert_eq!(
            clock.until_next_sleeper(),
            Some(SignedDuration::from_secs(15))
        );
        drop(wall);
        assert_eq!(
            clock.until_next_sleeper(),
            Some(SignedDuration::from_secs(25))
        );
    }

    /// `next_sleeper` waits while nothing sleeps, and is woken by the first
    /// sleep that waits, with that sleep's time.
    #[tokio::test]
    async fn next_sleeper_waits_for_a_sleep_to_wait() {
        let clock = FakeClock::new(at(0));
        let mut next = std::pin::pin!(clock.next_sleeper());
        assert!(poll!(next.as_mut()).is_pending(), "nothing sleeps yet");
        let mut sleep = clock.sleep(SignedDuration::from_secs(30));
        assert!(poll!(&mut sleep).is_pending());
        assert_eq!(
            poll!(next.as_mut()),
            Poll::Ready(SignedDuration::from_secs(30))
        );
    }

    /// The time limit a clock begins names the line that made the clock,
    /// not one inside it, so a test the limit stops can be found when its
    /// thread has no name (#2044).
    #[test]
    fn a_clocks_limit_names_the_line_that_made_it() {
        let (manual, line) = (FakeClock::new(Timestamp::UNIX_EPOCH), line!());
        assert_eq!(
            (
                manual._limit.begun_at().file(),
                manual._limit.begun_at().line()
            ),
            (file!(), line)
        );
        let (auto, line) = (FakeClock::auto_advancing(Timestamp::UNIX_EPOCH), line!());
        assert_eq!(
            (auto._limit.begun_at().file(), auto._limit.begun_at().line()),
            (file!(), line)
        );
    }
}

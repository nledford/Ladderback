//! The daemon's broadcast event bus: the real [`EventBus`] behind the port
//! (technical design §4.2, §4.4). Each subscriber holds its own queue of at
//! most [`EVENT_BUFFER`] live events; a queue that fills loses the oldest
//! progress events first, so a lagging page's picture of *what happened*
//! stays whole even when its picture of *how far along* has holes. A queue
//! with no progress left to lose ends its stream rather than lose a state
//! change, and its page resumes from the last position it read.
//!
//! The bus numbers each event it publishes within its epoch, one per daemon
//! start, and keeps its newest [`EVENT_REPLAY_BUFFER`] events, so a page that
//! reconnects with the last position it read gets the events that followed
//! it before the live ones, under the same lock that publishing takes, with
//! nothing lost or repeated between the two (decision 179).
//!
//! Publishing is synchronous: once `publish` has returned, every event it
//! handed out is already readable, so a subscriber never waits for the bus to
//! settle (the port contract checks this).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::Poll;

use api::{EventCursor, EventResyncReason, EventStreamControl, SequencedEvent, UiEvent};
use async_trait::async_trait;
use futures::{Stream, StreamExt};

use crate::ports::{
    EVENT_BUFFER, EVENT_REPLAY_BUFFER, EventBus, EventSubscription, Random, RandomUnavailable,
};

/// Broadcasts live updates to any number of subscribers.
///
/// The bus never blocks a run: publishing pushes into every subscriber's
/// queue and wakes it, and a subscriber that stopped reading loses progress
/// events rather than holding the publisher up.
#[derive(Debug)]
pub struct BroadcastEventBus {
    /// The daemon start this bus numbers events for.
    epoch: String,
    state: Mutex<State>,
}

/// What publishing and subscribing change, under one lock, so a subscriber
/// that resumes gets its replay and then every event published after it.
#[derive(Debug, Default)]
struct State {
    /// The number of the newest event published; 0 before the first.
    sequence: u64,
    /// The newest events, at most [`EVENT_REPLAY_BUFFER`], oldest first.
    replay: VecDeque<SequencedEvent>,
    /// One queue per live subscriber; a subscriber that is dropped takes its
    /// queue with it, and publishing forgets it.
    subscribers: Vec<Weak<Queue>>,
}

#[cfg(any(test, feature = "fakes"))]
impl Default for BroadcastEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastEventBus {
    /// A bus for tests, whose epoch is always `test`, so what it tells can
    /// be written down; never a daemon's, which `for_this_start` makes.
    #[cfg(any(test, feature = "fakes"))]
    pub fn new() -> Self {
        Self::with_epoch("test".to_owned())
    }

    /// Makes a bus for one daemon start, identified by `epoch`.
    fn with_epoch(epoch: String) -> Self {
        Self {
            epoch,
            state: Mutex::new(State::default()),
        }
    }

    /// Makes the bus of this daemon start: its epoch is 64 hex digits drawn
    /// from `random`, so no other start, of this daemon or any, numbers its
    /// events in the same one (decision 179). A platform that gives no
    /// random bytes gives no bus, and the daemon doesn't start.
    pub fn for_this_start(random: &dyn Random) -> Result<Self, RandomUnavailable> {
        use std::fmt::Write as _;
        let token = random.token()?;
        let mut epoch = String::with_capacity(token.len() * 2);
        for byte in token {
            // Writing to a `String` can't fail.
            let _ = write!(epoch, "{byte:02x}");
        }
        Ok(Self::with_epoch(epoch))
    }

    fn subscribe_from_locked(
        &self,
        state: &mut State,
        after: Option<EventCursor>,
    ) -> EventSubscription {
        state
            .subscribers
            .retain(|queue| Weak::upgrade(queue).is_some());
        let (resync, replay) = match after {
            None => (None, VecDeque::new()),
            Some(after) if after.epoch != self.epoch => {
                (Some(EventResyncReason::OtherEpoch), VecDeque::new())
            }
            Some(after) if replay_available(&state.replay, after.seq, state.sequence) => (
                None,
                state
                    .replay
                    .iter()
                    .filter(|event| event.seq > after.seq)
                    .cloned()
                    .collect(),
            ),
            Some(_) => (Some(EventResyncReason::TooOld), VecDeque::new()),
        };
        let queue = Arc::new(Queue::with_replay(replay, WhenFull::Ends));
        state.subscribers.push(Arc::downgrade(&queue));
        EventSubscription {
            resync: resync.map(|reason| EventStreamControl::Resync {
                reason,
                epoch: self.epoch.clone(),
                seq: state.sequence,
            }),
            stream: Subscriber { queue }.boxed(),
        }
    }
}

/// Whether the ring still names every event after `after`.
fn replay_available(replay: &VecDeque<SequencedEvent>, after: u64, latest: u64) -> bool {
    after <= latest
        && (after == latest
            || replay
                .front()
                .is_some_and(|first| after >= first.seq.saturating_sub(1)))
}

#[async_trait]
impl EventBus for BroadcastEventBus {
    async fn publish(&self, event: UiEvent) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.sequence = state.sequence.saturating_add(1);
        let event = SequencedEvent {
            epoch: self.epoch.clone(),
            seq: state.sequence,
            event,
        };
        state.replay.push_back(event.clone());
        if state.replay.len() > EVENT_REPLAY_BUFFER {
            state.replay.pop_front();
        }
        state
            .subscribers
            .retain(|queue| Weak::upgrade(queue).is_some());
        for queue in state.subscribers.iter().filter_map(Weak::upgrade) {
            queue.push(event.clone());
        }
    }

    async fn subscribe_from(&self, after: Option<EventCursor>) -> EventSubscription {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.subscribe_from_locked(&mut state, after)
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, UiEvent> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .subscribers
            .retain(|queue| Weak::upgrade(queue).is_some());
        let queue = Arc::new(Queue::with_replay(
            VecDeque::new(),
            WhenFull::LosesItsOldest,
        ));
        state.subscribers.push(Arc::downgrade(&queue));
        Subscriber { queue }.map(|event| event.event).boxed()
    }
}

/// What a queue with no progress left to lose does with a state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhenFull {
    /// Its stream ends: its reader, a page, resumes from the last position
    /// it read, and is replayed or resynced the rest.
    Ends,
    /// It loses its oldest state change: its reader, in the daemon, has no
    /// position to resume from.
    LosesItsOldest,
}

/// One subscriber's events, and what wakes it.
#[derive(Debug)]
struct Queue {
    /// How many events it holds at most: the replay it started with and
    /// [`EVENT_BUFFER`] live ones.
    capacity: usize,
    when_full: WhenFull,
    held: Mutex<Held>,
    waker: futures::task::AtomicWaker,
}

/// What a queue holds, under its lock.
#[derive(Debug)]
struct Held {
    events: VecDeque<SequencedEvent>,
    /// Whether it had to lose a state change: it then holds nothing more,
    /// and its stream ends.
    lagged: bool,
}

impl Queue {
    /// A queue that starts with `replay`, holds [`EVENT_BUFFER`] live events
    /// besides, and does `when_full` once it has no progress left to lose.
    fn with_replay(mut replay: VecDeque<SequencedEvent>, when_full: WhenFull) -> Self {
        let capacity = replay.len() + EVENT_BUFFER;
        replay.reserve(EVENT_BUFFER);
        Self {
            capacity,
            when_full,
            held: Mutex::new(Held {
                events: replay,
                lagged: false,
            }),
            waker: futures::task::AtomicWaker::new(),
        }
    }

    /// Puts `event` at the end, keeping the queue at its capacity by
    /// dropping the oldest progress first, and wakes the subscriber.
    fn push(&self, event: SequencedEvent) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.lagged {
            return;
        }
        if held.events.len() >= self.capacity {
            // A full queue keeps a state change (started, warning, ended, an
            // agent coming or going) at the cost of the oldest progress; a
            // progress event finds room only by displacing older progress,
            // and when there is none to displace it is dropped. A state
            // change that finds none either ends a numbered stream, whose
            // subscriber reads nothing after the gap and resumes from before
            // it, or displaces the oldest state change of a daemon reader's.
            let oldest_progress = held
                .events
                .iter()
                .position(|queued| matches!(queued.event, UiEvent::OperationProgress { .. }));
            match oldest_progress {
                Some(at) => {
                    held.events.remove(at);
                }
                None if matches!(event.event, UiEvent::OperationProgress { .. }) => return,
                None if self.when_full == WhenFull::LosesItsOldest => {
                    held.events.pop_front();
                }
                None => {
                    held.lagged = true;
                    held.events.clear();
                    drop(held);
                    self.waker.wake();
                    return;
                }
            }
        }
        held.events.push_back(event);
        drop(held);
        self.waker.wake();
    }

    /// The oldest event that is still there; the end, once the queue
    /// lagged; or nothing yet.
    fn pop(&self) -> Poll<Option<SequencedEvent>> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        match held.events.pop_front() {
            Some(event) => Poll::Ready(Some(event)),
            None if held.lagged => Poll::Ready(None),
            None => Poll::Pending,
        }
    }
}

/// Reads one subscriber's events, in order, for as long as it is polled.
struct Subscriber {
    queue: Arc<Queue>,
}

impl Stream for Subscriber {
    type Item = SequencedEvent;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<Option<SequencedEvent>> {
        if let ready @ Poll::Ready(_) = self.queue.pop() {
            return ready;
        }
        self.queue.waker.register(cx.waker());
        // An event pushed between the empty check and the registration is
        // still delivered: waking a registered waker is what push does.
        self.queue.pop()
    }
}

#[cfg(test)]
mod tests {
    use futures::{FutureExt, StreamExt};

    use super::*;
    use crate::fakes::SeededRandom;
    use domain::execution::next_run::RandomDraw;

    /// A platform that gives no random bytes.
    struct NoRandomness;

    impl Random for NoRandomness {
        fn draw(&self) -> RandomDraw {
            panic!("a bus draws no jitter")
        }

        fn token(&self) -> Result<[u8; domain::access::TOKEN_BYTES], RandomUnavailable> {
            Err(RandomUnavailable("no entropy".to_owned()))
        }
    }

    #[tokio::test]
    async fn each_start_numbers_its_events_in_an_epoch_drawn_from_the_random_port() {
        let bus = BroadcastEventBus::for_this_start(&SeededRandom::new(7))
            .unwrap_or_else(|unavailable| panic!("a seeded draw: {unavailable:?}"));
        let mut stream = bus.subscribe_from(None).await.stream;
        bus.publish(UiEvent::MachineOnline {
            machine: "demo".to_owned(),
            at: "2026-11-09T10:00:00Z".to_owned(),
        })
        .await;
        assert_eq!(
            stream
                .next()
                .now_or_never()
                .flatten()
                .map(|event| event.epoch),
            Some("0700000000000000".repeat(domain::access::TOKEN_BYTES / 8)),
            "the token's bytes, as lower-case hex digits"
        );
    }

    #[test]
    fn a_start_with_no_random_bytes_has_no_bus() {
        assert_eq!(
            BroadcastEventBus::for_this_start(&NoRandomness).err(),
            Some(RandomUnavailable("no entropy".to_owned()))
        );
    }

    #[tokio::test]
    async fn a_reconnect_replays_events_that_follow_its_last_sequence() {
        let bus = BroadcastEventBus::new();
        let event = UiEvent::OperationStarted {
            operation: "018f0000-0000-7000-8000-000000000001".to_owned(),
            repository: None,
            started_at: "2026-11-09T10:00:00Z".to_owned(),
        };
        bus.publish(event.clone()).await;

        let mut resumed = bus
            .subscribe_from(Some(EventCursor::new("test".to_owned(), 0)))
            .await
            .stream;

        assert_eq!(
            resumed.next().now_or_never().flatten(),
            Some(SequencedEvent {
                epoch: "test".to_owned(),
                seq: 1,
                event,
            })
        );
    }

    #[tokio::test]
    async fn a_reconnect_outside_the_replay_window_or_from_another_epoch_resyncs() {
        let bus = BroadcastEventBus::new();
        let event = UiEvent::OperationStarted {
            operation: "018f0000-0000-7000-8000-000000000001".to_owned(),
            repository: None,
            started_at: "2026-11-09T10:00:00Z".to_owned(),
        };
        for _ in 0..=EVENT_REPLAY_BUFFER {
            bus.publish(event.clone()).await;
        }

        let too_old = bus
            .subscribe_from(Some(EventCursor::new("test".to_owned(), 0)))
            .await;
        assert!(matches!(
            too_old.resync,
            Some(EventStreamControl::Resync {
                reason: EventResyncReason::TooOld,
                ..
            })
        ));

        let other_epoch = bus
            .subscribe_from(Some(EventCursor::new("other".to_owned(), 1)))
            .await;
        assert!(matches!(
            other_epoch.resync,
            Some(EventStreamControl::Resync {
                reason: EventResyncReason::OtherEpoch,
                ..
            })
        ));

        let mut boundary = bus
            .subscribe_from(Some(EventCursor::new("test".to_owned(), 1)))
            .await;
        assert!(boundary.resync.is_none());
        assert_eq!(
            boundary
                .stream
                .next()
                .now_or_never()
                .flatten()
                .map(|event| event.seq),
            Some(2)
        );
    }
}

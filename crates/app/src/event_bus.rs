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

use api::{EventCursor, EventResyncReason, EventStreamControl, SequencedEvent, Topic, UiEvent};
use async_trait::async_trait;
use domain::SignedDuration;
use futures::channel::mpsc;
use futures::future::Either;
use futures::{Stream, StreamExt};

use crate::ports::{
    Clock, EVENT_BUFFER, EVENT_REPLAY_BUFFER, EventBus, EventSubscription, Random,
    RandomUnavailable,
};

/// The longest a status hint waits at the event bus for other hints to join
/// it (decision 251): the first hint of a topic leaves at most this long after
/// it, and a later hint that joins an open wait doesn't put it back.
pub const HINT_COALESCE_EVERY: SignedDuration = SignedDuration::from_millis(100);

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

/// Merges status hints by topic at the event bus (decision 251): the first
/// hint of a topic starts a wait of at most [`HINT_COALESCE_EVERY`], later
/// hints during it fold into the same [`UiEvent::Changed`], and the wait
/// doesn't start over. Every other event passes through at once. The daemon
/// starts its [`CoalescedHints::run`] loop when it starts the bus.
pub struct CoalescingEventBus {
    inner: Arc<dyn EventBus>,
    pending: Arc<Mutex<Pending>>,
    wake: mpsc::UnboundedSender<()>,
}

/// The hints waiting for the coalescer's wait to end, or none.
#[derive(Debug, Default)]
struct Pending {
    topics: Option<Vec<Topic>>,
}

impl Pending {
    /// Folds `topics` into the wait: no topics, or one with no topics, means
    /// every topic, and topics are kept once each.
    fn merge(&mut self, topics: Vec<Topic>) {
        match self.topics.as_mut() {
            None => {
                let mut unique = Vec::with_capacity(topics.len());
                for topic in topics {
                    if !unique.contains(&topic) {
                        unique.push(topic);
                    }
                }
                self.topics = Some(unique);
            }
            Some(waiting) if waiting.is_empty() || topics.is_empty() => {
                if topics.is_empty() {
                    waiting.clear();
                }
            }
            Some(waiting) => {
                for topic in topics {
                    if !waiting.contains(&topic) {
                        waiting.push(topic);
                    }
                }
            }
        }
    }

    fn take(&mut self) -> Option<Vec<Topic>> {
        self.topics.take()
    }
}

/// The loop that runs [`CoalescingEventBus`]'s wait. It runs until its bus is
/// dropped, and sends each wait's merged hint to the bus it wraps.
pub struct CoalescedHints {
    inner: Arc<dyn EventBus>,
    pending: Arc<Mutex<Pending>>,
    wake: mpsc::UnboundedReceiver<()>,
    clock: Arc<dyn Clock>,
}

impl CoalescedHints {
    async fn flush(inner: &Arc<dyn EventBus>, pending: &Mutex<Pending>) {
        let topics = {
            let mut pending = pending.lock().unwrap_or_else(PoisonError::into_inner);
            pending.take()
        };
        if let Some(topics) = topics {
            inner.publish(UiEvent::Changed { topics }).await;
        }
    }

    /// Runs the coalescer: waits for a hint, then for at most
    /// [`HINT_COALESCE_EVERY`], folding every hint that arrives meanwhile into
    /// one, and sends it. The wait doesn't start over when another hint joins.
    pub async fn run(mut self) {
        let inner = Arc::clone(&self.inner);
        let pending = Arc::clone(&self.pending);
        loop {
            if self.wake.next().await.is_none() {
                Self::flush(&inner, &pending).await;
                return;
            }
            let sleep = self.clock.sleep(HINT_COALESCE_EVERY);
            futures::pin_mut!(sleep);
            loop {
                match futures::future::select(self.wake.next(), sleep.as_mut()).await {
                    Either::Left((Some(()), _)) => {}
                    Either::Left((None, _)) => {
                        Self::flush(&inner, &pending).await;
                        return;
                    }
                    Either::Right(((), _)) => break,
                }
            }
            Self::flush(&inner, &pending).await;
        }
    }
}

impl CoalescingEventBus {
    /// Wraps `inner` so hints coalesce by topic for `clock`'s next
    /// [`HINT_COALESCE_EVERY`]; returns the bus and the loop its daemon runs.
    pub fn new(inner: Arc<dyn EventBus>, clock: Arc<dyn Clock>) -> (Arc<Self>, CoalescedHints) {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let (wake, runner) = mpsc::unbounded();
        let bus = Arc::new(Self {
            inner: Arc::clone(&inner),
            pending: Arc::clone(&pending),
            wake,
        });
        let hints = CoalescedHints {
            inner,
            pending,
            wake: runner,
            clock,
        };
        (bus, hints)
    }
}

#[async_trait]
impl EventBus for CoalescingEventBus {
    async fn publish(&self, event: UiEvent) {
        match event {
            UiEvent::Changed { topics } => {
                {
                    let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
                    pending.merge(topics);
                }
                let _ = self.wake.unbounded_send(());
            }
            event => self.inner.publish(event).await,
        }
    }

    async fn subscribe_from(&self, after: Option<EventCursor>) -> EventSubscription {
        self.inner.subscribe_from(after).await
    }

    async fn subscribe(&self) -> futures::stream::BoxStream<'static, UiEvent> {
        self.inner.subscribe().await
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

/// The daemon's coalescing bus over an in-memory one, its wait run by hand
/// on a manual clock, so a test of a writer hears each hint as a client of
/// the daemon would (decision 251, rule 6).
#[cfg(test)]
pub(crate) struct HeardHints {
    pub(crate) bus: Arc<CoalescingEventBus>,
    clock: Arc<crate::fakes::FakeClock>,
    run: std::pin::Pin<Box<dyn Future<Output = ()> + Send>>,
    heard: futures::stream::BoxStream<'static, UiEvent>,
}

#[cfg(test)]
impl HeardHints {
    /// A bus whose waits run on `clock`.
    pub(crate) async fn on(clock: Arc<crate::fakes::FakeClock>) -> Self {
        let inner = Arc::new(crate::fakes::InMemoryEventBus::new());
        let heard = inner.subscribe().await;
        let (bus, hints) = CoalescingEventBus::new(inner, Arc::clone(&clock) as Arc<dyn Clock>);
        Self {
            bus,
            clock,
            run: Box::pin(hints.run()),
            heard,
        }
    }

    /// The topics of each hint the bus sent since the last call, once the
    /// wait of any hint published meanwhile is over. It moves the clock on
    /// by [`HINT_COALESCE_EVERY`].
    pub(crate) async fn told(&mut self) -> Vec<Vec<Topic>> {
        let _ = futures::poll!(self.run.as_mut());
        self.clock.advance(HINT_COALESCE_EVERY);
        let _ = futures::poll!(self.run.as_mut());
        let mut told = Vec::new();
        while let Some(Some(event)) = futures::FutureExt::now_or_never(self.heard.next()) {
            if let UiEvent::Changed { topics } = event {
                told.push(topics);
            }
        }
        told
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

    #[test]
    fn pending_hints_merge_and_no_topic_means_every_topic() {
        let mut pending = Pending::default();
        assert_eq!(pending.take(), None);
        pending.merge(vec![Topic::Plans, Topic::Plans]);
        pending.merge(vec![Topic::FullDiskAccess]);
        assert_eq!(
            pending.take(),
            Some(vec![Topic::Plans, Topic::FullDiskAccess])
        );
        pending.merge(vec![Topic::Plans]);
        pending.merge(Vec::new());
        assert_eq!(pending.take(), Some(Vec::new()));
        pending.merge(Vec::new());
        pending.merge(vec![Topic::Plans]);
        assert_eq!(pending.take(), Some(Vec::new()));
    }

    #[tokio::test]
    async fn hints_coalesce_by_topic_without_putting_the_wait_back() {
        let clock = Arc::new(crate::fakes::FakeClock::new(domain::Timestamp::UNIX_EPOCH));
        let (bus, hints) =
            CoalescingEventBus::new(Arc::new(BroadcastEventBus::new()), clock.clone());
        let running = tokio::spawn(hints.run());
        let mut events = bus.subscribe().await;

        bus.publish(UiEvent::Changed {
            topics: vec![Topic::Plans],
        })
        .await;
        assert_eq!(
            clock.next_sleeper().await,
            HINT_COALESCE_EVERY,
            "the first hint starts a wait of at most 100 ms"
        );
        clock.advance(HINT_COALESCE_EVERY - SignedDuration::from_millis(60));
        bus.publish(UiEvent::Changed {
            topics: vec![Topic::FullDiskAccess],
        })
        .await;
        tokio::task::yield_now().await;
        clock.advance(SignedDuration::from_millis(60));
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.next())
            .await
            .expect("the wait ends")
            .expect("the merged hint arrives");
        assert_eq!(
            event,
            UiEvent::Changed {
                topics: vec![Topic::Plans, Topic::FullDiskAccess],
            },
            "the second hint joins the first without starting a new wait"
        );
        running.abort();
    }

    #[tokio::test]
    async fn a_closed_wake_channel_flushes_the_waiting_hint() {
        let clock = Arc::new(crate::fakes::FakeClock::new(domain::Timestamp::UNIX_EPOCH));
        let broadcast = Arc::new(BroadcastEventBus::new());
        let (bus, hints) = CoalescingEventBus::new(broadcast.clone(), clock);
        let mut events = broadcast.subscribe().await;
        let running = tokio::spawn(hints.run());
        bus.publish(UiEvent::Changed {
            topics: vec![Topic::Plans],
        })
        .await;
        drop(bus);
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.next())
            .await
            .expect("the closed channel flushes its hint")
            .expect("the hint arrives");
        assert_eq!(
            event,
            UiEvent::Changed {
                topics: vec![Topic::Plans],
            }
        );
        running
            .await
            .expect("the runner returns when its bus is gone");
    }

    #[tokio::test]
    async fn another_event_does_not_wait_for_the_hints() {
        let clock = Arc::new(crate::fakes::FakeClock::new(domain::Timestamp::UNIX_EPOCH));
        let (bus, hints) = CoalescingEventBus::new(Arc::new(BroadcastEventBus::new()), clock);
        let running = tokio::spawn(hints.run());
        let mut events = bus.subscribe().await;
        bus.publish(UiEvent::Changed {
            topics: vec![Topic::Plans],
        })
        .await;
        let started = UiEvent::OperationStarted {
            operation: "018f0000-0000-7000-8000-000000000001".to_owned(),
            repository: None,
            started_at: "2026-11-09T10:00:00Z".to_owned(),
        };
        bus.publish(started.clone()).await;
        assert_eq!(
            events.next().now_or_never().flatten(),
            Some(started),
            "a non-hint event passes through at once"
        );
        running.abort();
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

//! The daemon's broadcast event bus: the real [`EventBus`] behind the port
//! (technical design §4.2, §4.4). Each subscriber holds its own queue of at
//! most [`EVENT_BUFFER`] events; a queue that fills loses the oldest progress
//! events first, so a lagging page's picture of *what happened* stays whole
//! even when its picture of *how far along* has holes.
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

use crate::ports::{EVENT_BUFFER, EVENT_REPLAY_BUFFER, EventBus, EventSubscription};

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

impl Default for BroadcastEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastEventBus {
    /// Makes the test bus's stable epoch.
    pub fn new() -> Self {
        Self::with_epoch("test".to_owned())
    }

    /// Makes a bus for one daemon start, identified by `epoch`.
    pub fn with_epoch(epoch: String) -> Self {
        Self {
            epoch,
            state: Mutex::new(State::default()),
        }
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
            None => (None, Vec::new()),
            Some(after) if after.epoch != self.epoch => {
                (Some(EventResyncReason::OtherEpoch), Vec::new())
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
            Some(_) => (Some(EventResyncReason::TooOld), Vec::new()),
        };
        let queue = Arc::new(Queue::default());
        for event in replay {
            queue.push(event);
        }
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
}

/// One subscriber's events, and what wakes it.
#[derive(Debug, Default)]
struct Queue {
    events: Mutex<VecDeque<SequencedEvent>>,
    waker: futures::task::AtomicWaker,
}

impl Queue {
    /// Puts `event` at the end, keeping the queue at [`EVENT_BUFFER`] events
    /// by dropping the oldest progress first, and wakes the subscriber.
    fn push(&self, event: SequencedEvent) {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        if events.len() >= EVENT_BUFFER {
            // A full queue keeps a state change (started, warning, ended, an
            // agent coming or going) at the cost of the oldest progress; a
            // progress event finds room only by displacing older progress,
            // and when there is none to displace it is dropped.
            let oldest_progress = events
                .iter()
                .position(|queued| matches!(queued.event, UiEvent::OperationProgress { .. }));
            match oldest_progress {
                Some(at) => {
                    events.remove(at);
                }
                None if matches!(event.event, UiEvent::OperationProgress { .. }) => return,
                None => {
                    events.pop_front();
                }
            }
        }
        events.push_back(event);
        drop(events);
        self.waker.wake();
    }

    /// The oldest event that is still there.
    fn pop(&self) -> Option<SequencedEvent> {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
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
        if let Some(event) = self.queue.pop() {
            return Poll::Ready(Some(event));
        }
        self.queue.waker.register(cx.waker());
        // An event pushed between the empty check and the registration is
        // still delivered: waking a registered waker is what push does.
        if let Some(event) = self.queue.pop() {
            return Poll::Ready(Some(event));
        }
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;

    use super::*;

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
            resumed.next().await,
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
        assert_eq!(boundary.stream.next().await.map(|event| event.seq), Some(2));
    }
}

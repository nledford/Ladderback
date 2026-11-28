//! The port the daemon's job runner tells the UI what happened through
//! (technical design §4.2, §4.4).
//!
//! A use case publishes one [`UiEvent`] per thing a page could see: an
//! operation starting, moving forward, warning, ending; an agent coming or
//! going. The daemon subscribes once per events-WebSocket client and forwards
//! what it reads unchanged — coalescing is the worker's, once (§4.1).

use api::{EventCursor, EventResyncReason, SequencedEvent, UiEvent};
use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};

/// How many events each subscriber's buffer holds. A subscriber that reads
/// this far behind loses the oldest [`UiEvent::OperationProgress`] events
/// first; the state changes (started, warning, succeeded, failed, agent
/// online/offline) are kept, so a lagging page's picture of *what happened*
/// stays whole even when its picture of *how far along* has holes.
pub const EVENT_BUFFER: usize = 256;

/// The bounded recent-events replay a subscription gets before its live
/// stream. A resync says the caller's cursor was not in that replay.
pub struct EventSubscription {
    /// The reason history must be read before applying the stream, if any.
    pub resync: Option<EventResyncReason>,
    /// The newest sequence known when the subscription began.
    pub cursor: EventCursor,
    /// The replay followed atomically by new live events.
    pub stream: BoxStream<'static, SequencedEvent>,
}

/// Broadcasts live updates to any number of subscribers.
#[async_trait]
pub trait EventBus: Send + Sync {
    /// Hands `event` to every current subscriber.
    async fn publish(&self, event: UiEvent);

    /// The events published from now on, in order, as a stream of its own
    /// that outlives the bus it came from. [`EVENT_BUFFER`] events can wait
    /// per subscriber.
    async fn subscribe(&self) -> BoxStream<'static, UiEvent>;

    /// Replays what followed `after` when this bus can still name it, then
    /// follows live events. An implementation without replay requests a
    /// history resync after a reconnect.
    async fn subscribe_from(&self, after: Option<EventCursor>) -> EventSubscription {
        EventSubscription {
            resync: after.map(|_| EventResyncReason::TooOld),
            cursor: EventCursor::new(String::new(), 0),
            stream: self
                .subscribe()
                .await
                .map(|event| SequencedEvent {
                    epoch: String::new(),
                    seq: 0,
                    event,
                })
                .boxed(),
        }
    }
}

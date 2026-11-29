//! The port the daemon's job runner tells the UI what happened through
//! (technical design §4.2, §4.4).
//!
//! A use case publishes one [`UiEvent`] per thing a page could see: an
//! operation starting, moving forward, warning, ending; an agent coming or
//! going. The daemon subscribes once per events-WebSocket client and forwards
//! what it reads unchanged — coalescing is the worker's, once (§4.1).
//!
//! The bus numbers each event within its epoch, which names one daemon
//! start, and keeps its newest events, so a page that reconnects with the
//! last position it read gets what it missed, or is told to read the history
//! instead (decision 179).

use api::{EventCursor, EventStreamControl, SequencedEvent, UiEvent};
use async_trait::async_trait;
use futures::stream::BoxStream;

/// How many live events each subscriber's buffer holds. A subscriber that
/// reads this far behind loses the oldest [`UiEvent::OperationProgress`]
/// events first; the state changes (started, warning, succeeded, failed,
/// agent online/offline) are kept, so a lagging page's picture of *what
/// happened* stays whole even when its picture of *how far along* has holes.
/// A buffer with no progress left to lose ends a numbered stream rather than
/// lose a state change, so its subscriber resumes from the last position it
/// read; a reader in the daemon, which has none, loses its oldest instead.
pub const EVENT_BUFFER: usize = 256;

/// How many of its newest events a bus keeps to replay to a subscriber that
/// resumes after a position: one buffer's worth, which waits for the
/// subscriber besides its buffer of live events.
pub const EVENT_REPLAY_BUFFER: usize = EVENT_BUFFER;

/// What a subscriber gets: the instruction it is told before its stream,
/// if any, and the stream, which replays what followed the position it
/// resumed after and then follows new events, with nothing lost or repeated
/// between the two.
pub struct EventSubscription {
    /// An `events-resync`, when the position the subscriber resumed after
    /// can't be replayed: it reads the history before it trusts the stream.
    pub resync: Option<EventStreamControl>,
    /// The numbered events, the replay first.
    pub stream: BoxStream<'static, SequencedEvent>,
}

/// Broadcasts live updates to any number of subscribers.
#[async_trait]
pub trait EventBus: Send + Sync {
    /// Hands `event` to every current subscriber.
    async fn publish(&self, event: UiEvent);

    /// The events published from now on, numbered, in order, as a stream of
    /// its own that outlives the bus it came from. With `after`, the
    /// position a subscriber last read, it first replays the events that
    /// followed it while the bus still holds them all; a position from
    /// another epoch, one older than the events the bus holds or one it
    /// never gave is answered with a resync, and nothing is replayed.
    /// [`EVENT_BUFFER`] live events can wait per subscriber, besides the
    /// replay; the stream ends rather than lose a state change.
    async fn subscribe_from(&self, after: Option<EventCursor>) -> EventSubscription;

    /// The events published from now on, in order, without their numbers,
    /// for a reader in the daemon: it has no position to resume from, so
    /// its stream never ends while the bus lives, and a buffer full of
    /// state changes loses its oldest.
    async fn subscribe(&self) -> BoxStream<'static, UiEvent>;
}

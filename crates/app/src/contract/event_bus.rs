//! The contract every [`EventBus`] keeps: delivery, order, fan-out, the
//! lagging-subscriber rule, and the numbering and replay a subscriber that
//! resumes after a position gets (decision 179). The in-memory fake runs
//! this suite in `app`'s tests; it is the daemon's broadcast implementation,
//! so that runs it too.
//!
//! A bus that meets this suite is prompt: once `publish` has returned, every
//! event it handed out is already readable, so the suite polls without
//! waiting. A bus that needs to settle first delivers nothing here, which
//! fails the suite.

use std::sync::Arc;

use api::{EventCursor, EventResyncReason, EventStreamControl, SequencedEvent, UiEvent};
use async_trait::async_trait;
use futures::StreamExt;
use futures::future::FutureExt;

use crate::ports::{EVENT_BUFFER, EVENT_REPLAY_BUFFER, EventBus};

/// Lets the suite talk to a bus without knowing which one it is.
#[async_trait]
pub trait EventBusHarness: Send + Sync {
    fn bus(&self) -> Arc<dyn EventBus>;
}

/// Runs every check. Panics on the first violation.
pub async fn run(harness: &dyn EventBusHarness) {
    a_subscriber_receives_what_was_published_in_order(harness).await;
    every_subscriber_receives_the_same_events(harness).await;
    a_lagging_subscriber_loses_progress_first(harness).await;
    a_lagging_subscriber_never_gives_up_a_state_change_for_progress(harness).await;
    events_are_numbered_in_order_within_one_epoch(harness).await;
    a_subscriber_resumes_after_the_last_position_it_read(harness).await;
    a_subscriber_at_the_newest_position_has_nothing_replayed(harness).await;
    a_subscriber_resumes_from_the_start_of_a_bus_that_published_nothing(harness).await;
    a_position_of_another_epoch_is_answered_with_a_resync(harness).await;
    a_position_the_bus_never_gave_is_answered_with_a_resync(harness).await;
    the_replay_reaches_back_one_replay_buffer_and_no_further(harness).await;
    a_full_replay_leaves_room_for_live_events(harness).await;
}

fn operation(suffix: &str) -> String {
    format!("018f0000-0000-7000-8000-0000000000{suffix}")
}

fn started(operation: &str) -> UiEvent {
    UiEvent::OperationStarted {
        operation: operation.into(),
        repository: Some("home.demo".into()),
        started_at: "2026-11-09T10:00:00Z".into(),
    }
}

fn progress(operation: &str, current: u64) -> UiEvent {
    UiEvent::OperationProgress {
        operation: operation.into(),
        step: None,
        unit: api::ProgressUnit::Count,
        current,
        total: Some(current + 1),
        at: None,
    }
}

fn succeeded(operation: &str) -> UiEvent {
    UiEvent::OperationSucceeded {
        operation: operation.into(),
        finished_at: "2026-11-09T10:05:00Z".into(),
        warnings: Vec::new(),
    }
}

/// Reads the next `count` items, or fewer when the stream ends or has
/// nothing ready. A bus may hold an event back only until its `publish` has
/// returned.
async fn take<T>(stream: &mut (impl StreamExt<Item = T> + Unpin), count: usize) -> Vec<T> {
    let mut seen = Vec::with_capacity(count);
    for _ in 0..count {
        match stream.next().now_or_never() {
            Some(Some(event)) => seen.push(event),
            Some(None) => break,
            None => break,
        }
    }
    seen
}

/// Where `event` stands in its bus's numbering.
fn position(event: &SequencedEvent) -> EventCursor {
    EventCursor::new(event.epoch.clone(), event.seq)
}

/// The events of `numbered`, without their numbers.
fn events(numbered: &[SequencedEvent]) -> Vec<UiEvent> {
    numbered.iter().map(|event| event.event.clone()).collect()
}

/// Publishes `event` and says where the bus numbered it, as a subscriber
/// that reads it learns.
async fn publish_at(bus: &Arc<dyn EventBus>, event: UiEvent) -> EventCursor {
    let mut reader = bus.subscribe_from(None).await.stream;
    bus.publish(event.clone()).await;
    let read = take(&mut reader, 2).await;
    assert_eq!(
        events(&read),
        vec![event],
        "a subscriber reads the event just published"
    );
    read.first()
        .map_or_else(|| EventCursor::new(String::new(), 0), position)
}

/// A machine of the fleet coming online: a state change no operation has.
fn online(machine: usize) -> UiEvent {
    UiEvent::MachineOnline {
        machine: format!("machine-{machine}"),
        at: "2026-11-09T10:00:00Z".into(),
    }
}

/// The resync a subscriber that resumed is told, with its reason and the
/// bus's position.
fn resync(reason: EventResyncReason, at: &EventCursor) -> Option<EventStreamControl> {
    Some(EventStreamControl::Resync {
        reason,
        epoch: at.epoch.clone(),
        seq: at.seq,
    })
}

async fn publish_all(bus: &Arc<dyn EventBus>, events: &[UiEvent]) {
    for event in events {
        bus.publish(event.clone()).await;
    }
}

async fn a_subscriber_receives_what_was_published_in_order(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let mut stream = bus.subscribe().await;
    let operation = operation("01");
    let events = vec![
        started(&operation),
        progress(&operation, 1),
        progress(&operation, 2),
        succeeded(&operation),
    ];
    publish_all(&bus, &events).await;
    assert_eq!(take(&mut stream, events.len()).await, events);
}

async fn every_subscriber_receives_the_same_events(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let mut first = bus.subscribe().await;
    let mut second = bus.subscribe().await;
    let operation = operation("02");
    let events = vec![
        started(&operation),
        progress(&operation, 1),
        succeeded(&operation),
    ];
    publish_all(&bus, &events).await;
    assert_eq!(take(&mut first, events.len()).await, events);
    assert_eq!(take(&mut second, events.len()).await, events);
}

async fn a_lagging_subscriber_loses_progress_first(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let mut stalled = bus.subscribe().await;
    let operation = operation("03");

    // The subscriber reads nothing while far more than `EVENT_BUFFER` events
    // pile up, ending in state changes a page must never miss.
    let mut events = vec![started(&operation)];
    for current in 0..(EVENT_BUFFER as u64 * 2) {
        events.push(progress(&operation, current));
    }
    events.push(succeeded(&operation));
    publish_all(&bus, &events).await;

    let seen = take(&mut stalled, events.len()).await;
    assert_eq!(
        seen.len(),
        EVENT_BUFFER,
        "a stalled subscriber keeps at most one buffer of events"
    );
    assert_eq!(
        seen.first(),
        Some(&started(&operation)),
        "the start is a state change: it is never dropped for progress"
    );
    assert_eq!(
        seen.last(),
        Some(&succeeded(&operation)),
        "the finish is a state change: it is never dropped for progress"
    );
    let kept: Vec<u64> = seen
        .iter()
        .filter_map(|event| match event {
            UiEvent::OperationProgress { current, .. } => Some(*current),
            _ => None,
        })
        .collect();
    let newest = (EVENT_BUFFER as u64 * 2 - (kept.len() as u64))..EVENT_BUFFER as u64 * 2;
    assert_eq!(
        kept,
        newest.collect::<Vec<_>>(),
        "the events kept are the newest ones, in order"
    );
}

/// A queue full of state changes drops a progress event; a numbered stream
/// ends rather than lose a state change, and a daemon reader's, which has
/// no position to resume from, loses its oldest.
async fn a_lagging_subscriber_never_gives_up_a_state_change_for_progress(
    harness: &dyn EventBusHarness,
) {
    let bus = harness.bus();
    let finishes: Vec<UiEvent> = (0..EVENT_BUFFER)
        .map(|n| succeeded(&operation(&format!("{n:02}"))))
        .collect();

    // A progress event arrives while the queue holds nothing but state
    // changes: it is the progress that goes, not the state changes.
    let mut full = bus.subscribe().await;
    publish_all(&bus, &finishes).await;
    publish_all(&bus, &[progress(&operation("00"), 0)]).await;
    assert_eq!(
        take(&mut full, EVENT_BUFFER + 1).await,
        finishes,
        "progress is dropped before any state change is"
    );

    // Two state changes more than the queue holds.
    let mut daemon_reader = bus.subscribe().await;
    let mut stalled = bus.subscribe_from(None).await.stream;
    let more = [started(&operation("00")), succeeded(&operation("01"))];
    publish_all(&bus, &finishes).await;
    publish_all(&bus, &more).await;
    assert!(
        matches!(stalled.next().now_or_never(), Some(None)),
        "a numbered stream that would lose a state change ends before the gap, so its \
         reader resumes from the last position it read"
    );
    assert_eq!(
        take(&mut daemon_reader, EVENT_BUFFER + 1).await,
        [finishes.get(2..).unwrap_or_default(), more.as_slice()].concat(),
        "a daemon reader's stream goes on, without its oldest state changes"
    );
}

/// A subscriber that resumes is replayed up to [`EVENT_REPLAY_BUFFER`]
/// events, and its queue holds them besides [`EVENT_BUFFER`] live ones.
async fn a_full_replay_leaves_room_for_live_events(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let first = publish_at(&bus, online(0)).await;
    let missed: Vec<UiEvent> = (1..=EVENT_REPLAY_BUFFER).map(online).collect();
    publish_all(&bus, &missed).await;

    let mut resumed = bus.subscribe_from(Some(first)).await;
    let live: Vec<UiEvent> = (0..EVENT_BUFFER)
        .map(|n| online(EVENT_REPLAY_BUFFER + 1 + n))
        .collect();
    publish_all(&bus, &live).await;
    assert_eq!(
        events(&take(&mut resumed.stream, EVENT_REPLAY_BUFFER + EVENT_BUFFER + 1).await),
        [missed, live].concat(),
        "the whole replay and a buffer of live events wait for a subscriber that resumed"
    );
}

async fn events_are_numbered_in_order_within_one_epoch(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let mut stream = bus.subscribe_from(None).await.stream;
    let operation = operation("10");
    let published = vec![
        started(&operation),
        progress(&operation, 1),
        succeeded(&operation),
    ];
    publish_all(&bus, &published).await;
    let read = take(&mut stream, published.len() + 1).await;
    assert_eq!(events(&read), published);
    assert!(
        read.windows(2).all(|pair| matches!(
            pair,
            [earlier, later] if later.epoch == earlier.epoch && later.seq > earlier.seq
        )),
        "each event is numbered after the one before it, in the same epoch: {read:?}"
    );
}

async fn a_subscriber_resumes_after_the_last_position_it_read(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let operation = operation("11");
    let last_read = publish_at(&bus, started(&operation)).await;
    let missed = vec![progress(&operation, 1), progress(&operation, 2)];
    publish_all(&bus, &missed).await;

    let mut resumed = bus.subscribe_from(Some(last_read)).await;
    assert_eq!(
        resumed.resync, None,
        "a position the bus holds the events after needs no resync"
    );
    bus.publish(succeeded(&operation)).await;
    assert_eq!(
        events(&take(&mut resumed.stream, missed.len() + 2).await),
        [missed, vec![succeeded(&operation)]].concat(),
        "the events after the position are replayed, the one at it is not, and the live \
         ones follow with none lost or repeated"
    );
}

async fn a_subscriber_at_the_newest_position_has_nothing_replayed(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let newest = publish_at(&bus, started(&operation("12"))).await;
    let mut resumed = bus.subscribe_from(Some(newest)).await;
    assert_eq!(
        resumed.resync, None,
        "a subscriber that read every event needs no resync"
    );
    assert_eq!(
        take(&mut resumed.stream, 1).await,
        Vec::new(),
        "nor is anything replayed to it"
    );
}

async fn a_subscriber_resumes_from_the_start_of_a_bus_that_published_nothing(
    harness: &dyn EventBusHarness,
) {
    let bus = harness.bus();
    // The one position a bus that published nothing gives is its start, in
    // the resync it answers a position of another epoch with.
    let stranger = bus
        .subscribe_from(Some(EventCursor::new("0".into(), 0)))
        .await;
    let start = stranger
        .resync
        .map(|EventStreamControl::Resync { epoch, seq, .. }| EventCursor::new(epoch, seq));
    assert!(
        start.is_some(),
        "a position of another epoch is answered with a resync"
    );
    let mut resumed = bus.subscribe_from(start).await;
    assert_eq!(
        resumed.resync, None,
        "the start of the bus's epoch is a position it resumes after"
    );
    let operation = operation("13");
    bus.publish(started(&operation)).await;
    assert_eq!(
        events(&take(&mut resumed.stream, 2).await),
        vec![started(&operation)]
    );
}

async fn a_position_of_another_epoch_is_answered_with_a_resync(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let operation = operation("14");
    let newest = publish_at(&bus, started(&operation)).await;
    let earlier_start = EventCursor::new(format!("{}0", newest.epoch), newest.seq);

    let mut resumed = bus.subscribe_from(Some(earlier_start)).await;
    assert_eq!(
        resumed.resync,
        resync(EventResyncReason::OtherEpoch, &newest),
        "a position of another epoch is answered with the bus's own newest"
    );
    assert_eq!(
        take(&mut resumed.stream, 1).await,
        Vec::new(),
        "nothing is replayed after a resync"
    );
    bus.publish(succeeded(&operation)).await;
    assert_eq!(
        events(&take(&mut resumed.stream, 2).await),
        vec![succeeded(&operation)],
        "the live events follow the resync"
    );
}

async fn a_position_the_bus_never_gave_is_answered_with_a_resync(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let newest = publish_at(&bus, started(&operation("15"))).await;
    let ahead = EventCursor::new(newest.epoch.clone(), newest.seq.saturating_add(1));
    let mut resumed = bus.subscribe_from(Some(ahead)).await;
    assert_eq!(
        resumed.resync,
        resync(EventResyncReason::TooOld, &newest),
        "a position past the newest event names none the bus gave"
    );
    assert_eq!(take(&mut resumed.stream, 1).await, Vec::new());
}

async fn the_replay_reaches_back_one_replay_buffer_and_no_further(harness: &dyn EventBusHarness) {
    let bus = harness.bus();
    let first = publish_at(&bus, online(0)).await;
    let rest: Vec<UiEvent> = (1..=EVENT_REPLAY_BUFFER).map(online).collect();
    publish_all(&bus, &rest).await;

    let mut whole = bus.subscribe_from(Some(first.clone())).await;
    assert_eq!(
        whole.resync, None,
        "the bus holds every one of the newest {EVENT_REPLAY_BUFFER} events"
    );
    assert_eq!(
        events(&take(&mut whole.stream, EVENT_REPLAY_BUFFER + 1).await),
        rest,
        "and replays them all"
    );

    let newest = publish_at(&bus, online(EVENT_REPLAY_BUFFER + 1)).await;
    let too_old = bus.subscribe_from(Some(first)).await;
    assert_eq!(
        too_old.resync,
        resync(EventResyncReason::TooOld, &newest),
        "one event more, and the first after the position is gone"
    );
}

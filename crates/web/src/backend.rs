//! The decisions behind the live pages (technical design §4.4): how the
//! REST history and the events stream come together into the state one page
//! shows, and when the stream is opened again. Host-tested here; the DOM
//! glue that fetches and holds the socket is `ws.rs`, which only a browser
//! exercises, and which does what [`Connection`] decides.
//!
//! The state model is one signal's whole value: after the initial REST
//! fetch, each event is applied to it here, so a missed event can't be
//! represented wrongly — applying an event is a pure function of the state
//! and the event. A reconnect reads the history again before it resumes the
//! stream after the last position the page read, which replays what the
//! page missed, or tells it to read the history again (decision 179).

use std::collections::{HashMap, HashSet};
use std::task::Poll;
use std::time::Duration;

use api::{
    EventCursor, EventStreamControl, OperationStep, OperationSummaryDto, OperationsPageDto,
    ProgressUnit, SequencedEvent, UiEvent, WarningCode,
};
use serde::Deserialize;

/// The live progress of a running operation: the step it is in, when the
/// daemon names one, how far that step has come, when the daemon heard the
/// report, which a daemon older than the field doesn't say, and when it
/// heard the first report of this measure. Transient: never part of the
/// stored history, and gone the moment the operation ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub(crate) step: Option<OperationStep>,
    /// What the bar counts: bytes, or things such as files or packs.
    pub(crate) unit: ProgressUnit,
    pub(crate) current: u64,
    pub(crate) total: Option<u64>,
    pub(crate) reported_at: Option<jiff::Timestamp>,
    /// When the daemon heard the first report of this measure the page
    /// saw: a new step, a new total or a count that went back starts a new
    /// one. A step that counts nothing reports only as it begins and ends
    /// (a rustic spinner), so this, not `reported_at`, is what is true of it.
    pub(crate) since: Option<jiff::Timestamp>,
    /// The operation whose report this is, its UUID as a number: a card
    /// turns from one of its machine's operations to another, and a pace
    /// measured across both would tell neither's time left (#2330). None
    /// for an ID that isn't a UUID, which measures nothing.
    pub(crate) run: Option<u128>,
}

/// The run the operation `id` is: its UUID as a number, or None for an ID
/// that isn't one (#2330).
pub(crate) fn run_of(id: &str) -> Option<u128> {
    uuid::Uuid::try_parse(id).ok().map(|run| run.as_u128())
}

impl Progress {
    /// Whether `next` goes on with the measure `self` is of: the same step
    /// and total, and a count that hasn't gone back.
    fn goes_on_to(&self, next: &Self) -> bool {
        self.step == next.step && self.total == next.total && self.current <= next.current
    }
}

/// One row of the operations table: what the daemon's history says about an
/// operation, with the live progress of a run that is still going.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OperationRow {
    pub(crate) summary: OperationSummaryDto,
    pub(crate) progress: Option<Progress>,
}

/// The state of the operations page: the history the daemon holds, newest
/// first, plus what live events have said since it was read. One
/// `RwSignal<OperationsState>` holds all of it (§4.4), so a render can't
/// tear between the history and the live part of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OperationsState {
    pub(crate) rows: Vec<OperationRow>,
    /// How many status hints (`UiEvent::Changed`) arrived since the state was
    /// read, so the hub's own card reads its status again for each, whatever
    /// the hint named (decision 251). A read from history starts the count
    /// over; a merge keeps it.
    pub(crate) status_hints: u64,
    /// The newest numbered event each row merged, by operation ID.
    event_positions: HashMap<String, EventCursor>,
    /// The operations a live event said left the history: a scheduled
    /// run's queued row (decision 184, point 5). Each is kept until a read
    /// no longer names it, so a read that was out before the news doesn't
    /// bring it back.
    removed: HashSet<String>,
    /// The keyset cursor older operations follow, when any remain.
    pub(crate) next: Option<String>,
}

impl OperationsState {
    /// The state of a history read whole: an operation it names again is
    /// dropped, its first row kept, since the table keys its rows by
    /// operation (#138).
    pub(crate) fn from_history(operations: Vec<OperationSummaryDto>, next: Option<String>) -> Self {
        let mut seen = HashSet::with_capacity(operations.len());
        Self {
            rows: operations
                .into_iter()
                .filter(|summary| seen.insert(summary.id.clone()))
                .map(|summary| OperationRow {
                    summary,
                    progress: None,
                })
                .collect(),
            status_hints: 0,
            event_positions: HashMap::new(),
            removed: HashSet::new(),
            next,
        }
    }

    /// Whether `event` tells of a run starting or queued that the state
    /// doesn't hold, as a scheduled run or one started elsewhere: the page
    /// reads the history again to show it whole, and so a plan's start
    /// button says what a press does now (#1518). `apply` invents no row
    /// for a start, and the row it builds for `OperationQueued` lacks what
    /// only the history has, a restore's entry and target among them, which
    /// the read's merge brings in. A run the history has let go of stays
    /// gone.
    pub(crate) fn misses_a_start(&self, event: &UiEvent) -> bool {
        matches!(
            event,
            UiEvent::OperationStarted { operation, .. }
            | UiEvent::OperationQueued { operation, .. }
                if !self.removed.contains(operation)
                    && !self.rows.iter().any(|row| row.summary.id == *operation)
        )
    }

    /// Applies one live event. An event about an operation the state doesn't
    /// hold is ignored, but one that says the history has the queued row
    /// (`OperationQueued`) inserts that row as it does the others; the
    /// missed part of any other story is what the next initial fetch brings
    /// back, never a half-invented row. Nor does an event take a row back:
    /// the page reads the history again once its stream is open (#305), so
    /// news told before that read can arrive after it. A start moves only a
    /// queued row, and progress, warnings and ends reach only a row that has
    /// not ended. A removal is the exception: the row goes, held or not, and
    /// no read brings it back, since a merge keeps a row that hasn't ended.
    pub(crate) fn apply(&mut self, event: &UiEvent) {
        match event {
            UiEvent::OperationQueued {
                operation,
                kind,
                plan,
                repository,
                queued_at,
            } => {
                if self.removed.contains(operation)
                    || self.rows.iter().any(|row| row.summary.id == *operation)
                {
                    return;
                }
                self.rows.insert(
                    0,
                    OperationRow {
                        summary: OperationSummaryDto {
                            id: operation.clone(),
                            plan: plan.clone().unwrap_or_default(),
                            kind: kind.clone(),
                            status: "queued".to_owned(),
                            queued_at: queued_at.clone(),
                            started_at: None,
                            finished_at: None,
                            warning_codes: Vec::new(),
                            failure_code: None,
                            failure: None,
                            result: None,
                            repository: repository.clone(),
                            locations: Vec::new(),
                            entry: None,
                            restored_to: None,
                        },
                        progress: None,
                    },
                );
            }
            UiEvent::Changed { .. } => {
                self.status_hints = self.status_hints.saturating_add(1);
            }
            UiEvent::OperationStarted {
                operation,
                started_at,
                ..
            } => {
                if let Some(row) = self.row_mut(operation)
                    && rank(&row.summary.status) == QUEUED
                {
                    row.summary.status = "running".to_owned();
                    row.summary.started_at = Some(started_at.clone());
                }
            }
            UiEvent::OperationProgress {
                operation,
                step,
                unit,
                current,
                total,
                at,
            } => {
                if let Some(row) = self.live_row_mut(operation) {
                    // An instant that isn't RFC 3339 says nothing, never a
                    // guess.
                    let heard = at.as_deref().and_then(|at| at.parse().ok());
                    let next = Progress {
                        step: *step,
                        unit: *unit,
                        current: *current,
                        total: *total,
                        reported_at: heard,
                        since: heard,
                        run: run_of(operation),
                    };
                    row.progress = Some(match row.progress {
                        Some(last) if last.goes_on_to(&next) => Progress {
                            since: last.since.or(heard),
                            ..next
                        },
                        _ => next,
                    });
                }
            }
            UiEvent::OperationWarning {
                operation, code, ..
            } => {
                // The row names each kind once, as the history does (#508).
                if let Some(row) = self.live_row_mut(operation)
                    && !row.summary.warning_codes.contains(code)
                {
                    row.summary.warning_codes.push(*code);
                }
            }
            UiEvent::OperationSucceeded {
                operation,
                finished_at,
                ..
            } => {
                if let Some(row) = self.live_row_mut(operation) {
                    // A run that warned its way to the end is its own status,
                    // not a plain success the warnings merely accompany.
                    row.summary.status = if row.summary.warning_codes.is_empty() {
                        "succeeded".to_owned()
                    } else {
                        "succeeded-with-warnings".to_owned()
                    };
                    row.summary.finished_at = Some(finished_at.clone());
                    row.progress = None;
                }
            }
            UiEvent::OperationFailed {
                operation,
                code,
                args,
                finished_at,
                ..
            } => {
                if let Some(row) = self.live_row_mut(operation) {
                    row.summary.status = "failed".to_owned();
                    row.summary.failure_code = Some(*code);
                    row.summary.failure = Some(api::ErrorDto::from_positional(*code, args));
                    row.summary.finished_at = Some(finished_at.clone());
                    row.progress = None;
                }
            }
            UiEvent::OperationRemoved { operation } => {
                self.rows.retain(|row| row.summary.id != *operation);
                self.event_positions.remove(operation);
                self.removed.insert(operation.clone());
            }
            // The fleet's comings and goings, a machine's approval and
            // reports, a retry planned and a proposal's status are no row of
            // this table: the retry is one once it is queued. A cancel is
            // the history's: the page reads it again on hearing one
            // (`asks_for_a_reread`), and the page that canceled runs its
            // settle-poll (§4.4).
            UiEvent::MachineOnline { .. }
            | UiEvent::MachineOffline { .. }
            | UiEvent::MachinePending { .. }
            | UiEvent::MachineApproved { .. }
            | UiEvent::MachineRemoved { .. }
            | UiEvent::MachineReported { .. }
            | UiEvent::MachinePlans { .. }
            | UiEvent::MachineProgress { .. }
            | UiEvent::MachineClaims { .. }
            | UiEvent::MachineNoted { .. }
            | UiEvent::MachineRefused { .. }
            | UiEvent::BackupRetrying { .. }
            | UiEvent::BackupMissed { .. }
            | UiEvent::OperationCanceled { .. }
            | UiEvent::ProposalChanged { .. } => {}
        }
    }

    /// Applies a numbered event only when it is newer than the event this row
    /// already merged, as `apply` does. Within one epoch the daemon's frames
    /// only increase, so no supported path repeats an event: this guards a
    /// row against a stream that does, by a daemon's bug or a later change
    /// (decision 179). What makes a replay after a read harmless is `apply`'s
    /// own rules. Another epoch is another daemon start, whose numbers start
    /// over. A row the page doesn't hold keeps no position: the history that
    /// brings it brings what came before. A removal is applied whatever its
    /// number, held or not: nothing comes after it.
    pub(crate) fn apply_sequenced(&mut self, event: &SequencedEvent) {
        if matches!(event.event, UiEvent::OperationRemoved { .. }) {
            self.apply(&event.event);
            return;
        }
        if matches!(
            event.event,
            UiEvent::OperationQueued { .. } | UiEvent::Changed { .. }
        ) {
            self.apply(&event.event);
            return;
        }
        let Some(operation) = operation_of(&event.event) else {
            return;
        };
        let held = self.rows.iter().any(|row| row.summary.id == operation);
        let newer = self
            .event_positions
            .get(operation)
            .is_none_or(|last| last.epoch != event.epoch || event.seq > last.seq);
        if held && newer {
            self.apply(&event.event);
            self.event_positions.insert(
                operation.to_owned(),
                EventCursor::new(event.epoch.clone(), event.seq),
            );
        }
    }

    /// Merges a page the page just re-read: the settle-poll after a cancel
    /// (the page takes no news from a cancel's `UiEvent`), the re-read a run's
    /// end asks for, the one the first stream starts as it opens, a resync's,
    /// and the refetch each reconnect starts from. The page is the source of
    /// truth for what it holds, but it never
    /// regresses a status an event advanced — the store can answer with what
    /// it held before the news the stream told since — and a live row the
    /// page doesn't hold yet stays, newest: dropping it would unshow a run
    /// the reader is watching. At the stage the row has, a run still going
    /// keeps what the events said and gains the warnings only the store has:
    /// mid-run, a before-hook's, which no event tells (#328). A row the read
    /// moves on keeps the warnings the page heard; a run that ended takes
    /// the store's end, which has every warning and the result.
    pub(crate) fn merge(&mut self, page: OperationsPageDto) {
        let mut held: HashMap<String, OperationRow> = self
            .rows
            .drain(..)
            .map(|row| (row.summary.id.clone(), row))
            .collect();
        let mut rows = Vec::with_capacity(page.items.len());
        // An operation the page names again is dropped, as `from_history`
        // drops it, and one a live event removed stays out.
        let mut seen = HashSet::with_capacity(page.items.len());
        for mut summary in page.items {
            if !seen.insert(summary.id.clone()) || self.removed.contains(&summary.id) {
                continue;
            }
            let live = held.remove(&summary.id);
            rows.push(match live {
                // The held row is further along than the page says, or as
                // far along and still going: what the events said wins,
                // progress included, with what the page has besides. What
                // no event carries and never changes, a restore's entry and
                // target among them, is the page's: a row built from
                // `OperationQueued` has none of it.
                Some(mut row) if keeps(&row.summary.status, &summary.status) => {
                    if rank(&row.summary.status) < TERMINAL {
                        row.summary.warning_codes = add_missing(
                            summary.warning_codes,
                            std::mem::take(&mut row.summary.warning_codes),
                        );
                    }
                    row.summary.entry = summary.entry;
                    row.summary.restored_to = summary.restored_to;
                    row.summary.locations = summary.locations;
                    row
                }
                // The page's row: a row it moves on, which has not ended,
                // keeps the warnings the events told it.
                other => {
                    if let Some(row) = other.filter(|row| rank(&row.summary.status) < TERMINAL) {
                        summary.warning_codes =
                            add_missing(summary.warning_codes, row.summary.warning_codes);
                    }
                    OperationRow {
                        summary,
                        progress: None,
                    }
                }
            });
        }
        // What is still held is not in the page: keep only the runs it could
        // be ahead of, and keep them first, because a run the page has not
        // written yet is the newest thing on the page.
        let mut live: Vec<OperationRow> = held
            .into_values()
            .filter(|row| rank(&row.summary.status) < TERMINAL)
            .collect();
        // The order of a map is nobody's: a run the page has not written
        // yet is newest, by the instant it was queued, not its text (#138;
        // one that can't be read is oldest), and between two of them the
        // queue decides.
        live.sort_by_cached_key(|row| {
            (
                row.summary.queued_at.parse::<jiff::Timestamp>().ok(),
                row.summary.id.clone(),
            )
        });
        live.reverse();
        rows.splice(0..0, live);
        self.rows = rows;
        self.event_positions
            .retain(|operation, _| self.rows.iter().any(|row| row.summary.id == *operation));
        // A read that no longer names a removed run was made after it left,
        // as is every read after it.
        self.removed.retain(|operation| seen.contains(operation));
        self.next = page.next;
    }

    /// The row of `operation`, when the state holds it.
    fn row_mut(&mut self, operation: &str) -> Option<&mut OperationRow> {
        self.rows.iter_mut().find(|row| row.summary.id == operation)
    }

    /// The row of `operation`, when the state holds it and it has not ended.
    fn live_row_mut(&mut self, operation: &str) -> Option<&mut OperationRow> {
        self.row_mut(operation)
            .filter(|row| rank(&row.summary.status) < TERMINAL)
    }

    /// The row of `operation`, when the state holds it.
    #[cfg(test)]
    pub(crate) fn row(&self, operation: &str) -> Option<&OperationRow> {
        self.rows.iter().find(|row| row.summary.id == operation)
    }

    /// How many operations this state shows otherwise than `shown` does: a
    /// row that changed, a row `shown` lacks and a row this one lacks each
    /// count once, however many events changed it. What a paused page's
    /// banner counts (§4.5): the rows that change when it resumes.
    pub(crate) fn changes_since(&self, shown: &Self) -> usize {
        let mut before: HashMap<&str, &OperationRow> = shown
            .rows
            .iter()
            .map(|row| (row.summary.id.as_str(), row))
            .collect();
        let changed = self
            .rows
            .iter()
            .filter(|row| before.remove(row.summary.id.as_str()) != Some(*row))
            .count();
        changed.saturating_add(before.len())
    }
}

/// Where a status stands in an operation's life: still `QUEUED`, running, or
/// ended. Every ended status is `TERMINAL`; only their common rank matters
/// here, because an operation ends once.
const QUEUED: u8 = 0;
const TERMINAL: u8 = 2;

fn rank(status: &str) -> u8 {
    match status {
        "queued" => QUEUED,
        "running" => 1,
        _ => TERMINAL,
    }
}

/// Whether a row the page holds, at `held`, stays over the one a read of the
/// history has, at `read`: it is further along, or as far along and still
/// going. Of two ends, the history's has what an end event doesn't carry.
fn keeps(held: &str, read: &str) -> bool {
    let (held, read) = (rank(held), rank(read));
    held > read || (held == read && held < TERMINAL)
}

/// The warning codes of `history` with those of `held`, the codes of a row
/// the page holds, that `history` lacks: each code once, as the history
/// names them (#508). The history's come first, in the order their first
/// warnings were recorded; those only the events told follow, as they were
/// heard.
fn add_missing(mut history: Vec<WarningCode>, held: Vec<WarningCode>) -> Vec<WarningCode> {
    for code in held {
        if !history.contains(&code) {
            history.push(code);
        }
    }
    history
}

/// How long to wait before trying the events stream again after the
/// `attempt`-th failure, counting from 1: doubling from one second, capped
/// at thirty (§4.4). A cap keeps an unreachable daemon from backing off into
/// silence while keeping the load on it bounded.
pub(crate) fn reconnect_backoff(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << (attempt - 1).min(SHIFTS_TO_THE_CAP)).min(30))
}

/// The doublings it takes to pass the thirty-second cap: five of them, so
/// the sixth attempt and every later one wait the cap.
const SHIFTS_TO_THE_CAP: u32 = 5;

/// The events stream's URL: the page's own origin, over WebSocket. `http` is
/// the prefix of `https` too, so one replacement gives `ws` or `wss`. With
/// `after`, the stream resumes after that position.
pub(crate) fn events_url(base: &str, after: Option<&EventCursor>) -> String {
    let url = format!("{}/api/v1/events", base.trim_end_matches('/')).replacen("http", "ws", 1);
    match after {
        Some(after) => format!("{url}?after={}.{}", after.epoch, after.seq),
        None => url,
    }
}

/// The operations page's connection to the daemon (§4.4, decision 179).
/// Each round reads the history, which says whether the daemon answers and
/// what it holds, then opens the events stream, resuming after the last
/// position the page read. `ws::watch` does what this decides and tells it
/// what came of each step.
#[derive(Debug, Default)]
pub(crate) struct Connection {
    /// Rounds in a row that opened no stream: what the next wait doubles from.
    attempt: u32,
    /// Whether the page has read the history before: only the first reading
    /// is the person's, opening the page.
    read: bool,
    /// Whether the page holds the history: the first answer builds it, every
    /// later one merges into it.
    built: bool,
    /// The last position the page read on a stream, which the next stream
    /// resumes after.
    position: Option<EventCursor>,
}

/// What one frame of the events stream asks of the page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// A numbered event to apply; `reread` when it is a run's end, whose
    /// result only the history has.
    Event { event: SequencedEvent, reread: bool },
    /// `events-resync`: the stream can't replay what the page missed, so the
    /// page reads the history again.
    Resync,
    /// A frame the page doesn't know, which changes nothing.
    Nothing,
}

/// A frame of the events stream, as the daemon writes it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Frame {
    Control(EventStreamControl),
    Event(SequencedEvent),
}

impl Connection {
    /// Whether the reading of the history about to go out is the person's:
    /// the first, which opens the page. Every later one is the page's own,
    /// which keeps no session alive (§10.1).
    pub(crate) fn asks_for_the_person(&mut self) -> bool {
        !std::mem::replace(&mut self.read, true)
    }

    /// The daemon answered with the history: whether it builds the page, as
    /// the first answer does, rather than merging into it.
    pub(crate) fn builds(&mut self) -> bool {
        !std::mem::replace(&mut self.built, true)
    }

    /// How long to wait before the next round, after a reading that got no
    /// history or a stream that dropped or never opened: longer each round
    /// in a row that opened no stream.
    pub(crate) fn wait(&mut self) -> Duration {
        self.attempt = self.attempt.saturating_add(1);
        reconnect_backoff(self.attempt)
    }

    /// The URL of the next stream, which resumes after the last position the
    /// page read.
    pub(crate) fn events_url(&self, base: &str) -> String {
        events_url(base, self.position.as_ref())
    }

    /// The stream opened: the wait starts over, and the page reads the
    /// history again when the stream resumes after no position, since it
    /// can't replay what was told before it opened (#305).
    pub(crate) fn opened(&mut self) -> bool {
        self.attempt = 0;
        self.position.is_none()
    }

    /// The stream brought `frame`: the position it reached, and what the
    /// page does with it.
    pub(crate) fn heard(&mut self, frame: &str) -> Heard {
        match serde_json::from_str::<Frame>(frame) {
            Ok(Frame::Control(EventStreamControl::Resync { epoch, seq, .. })) => {
                self.position = Some(EventCursor::new(epoch, seq));
                Heard::Resync
            }
            Ok(Frame::Event(event)) => {
                self.position = Some(EventCursor::new(event.epoch.clone(), event.seq));
                let reread = asks_for_a_reread(&event.event);
                Heard::Event { event, reread }
            }
            Err(_) => Heard::Nothing,
        }
    }
}

/// Where the opening of an events stream stands: `ready` is the socket's
/// readiness, ready once the socket is no longer connecting; `open` is
/// whether it opened; `heard` polls the socket's stream, asked only while the
/// socket isn't ready, so a stream that opened keeps its first message for
/// its reader. Readiness alone decides. The stream is polled only so that its
/// close wakes the opening: a close with no error, as Firefox sends when the
/// daemon goes away mid-handshake (#2411), wakes nothing else, and on the
/// next poll readiness is ready, with `open` false. Settled, it says whether
/// there is a stream to read: only one that opened.
pub(crate) fn opening(ready: Poll<()>, open: bool, heard: impl FnOnce() -> Poll<()>) -> Poll<bool> {
    match ready {
        Poll::Ready(()) => Poll::Ready(open),
        // gloo never brings an item here: everything the stream brings comes
        // after the socket has stopped connecting. Kept rather than dropping
        // the item `heard` might bring, which would silently lose a message
        // if gloo ever did; a stream that brought something unopened has
        // nothing to read.
        Poll::Pending => heard().map(|()| false),
    }
}

/// Whether `status` is an operation's last: anything but queued or running.
/// The announcement effect and the settle-poll both ask, so the answer lives
/// here, host-tested, and not twice.
pub(crate) fn ended(status: &str) -> bool {
    rank(status) >= TERMINAL
}

/// Whether `status` is that of an operation still waiting for its turn.
pub(crate) fn queued(status: &str) -> bool {
    rank(status) == QUEUED
}

/// Whether a POST's answer is a success: any 2xx. An operation is accepted
/// with 202, a repository that was tested with 200 and one that was connected
/// or created with 201; anything else is a refusal, with a typed body.
pub(crate) fn succeeded(status: u16) -> bool {
    (200..300).contains(&status)
}

/// Whether `event` asks the page to read its operations again: the end of a
/// run, a cancel's included. The event carries no result, and the run tells
/// of its end only after its last write to the log (§4.4), so the re-read
/// finds the end there with what the run produced, and the row's Result
/// shows without a reload. A run canceled elsewhere, a waiting one above all,
/// so ends on the page too, and its plan's start button with it (#1518). A
/// run started elsewhere, which the page did not hold, comes in with it.
/// A status hint needs no history read: it asks the status story, not this
/// history. `OperationQueued` inserts its row, and asks for a read only for
/// a row the page didn't hold ([`OperationsState::misses_a_start`]).
pub(crate) fn asks_for_a_reread(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::OperationSucceeded { .. }
            | UiEvent::OperationFailed { .. }
            | UiEvent::OperationCanceled { .. }
            | UiEvent::OperationRemoved { .. }
    )
}

/// The operation one live event belongs to, if it is an operation event.
fn operation_of(event: &UiEvent) -> Option<&str> {
    match event {
        UiEvent::OperationQueued { operation, .. }
        | UiEvent::OperationStarted { operation, .. }
        | UiEvent::OperationProgress { operation, .. }
        | UiEvent::OperationWarning { operation, .. }
        | UiEvent::OperationSucceeded { operation, .. }
        | UiEvent::OperationFailed { operation, .. }
        | UiEvent::OperationCanceled { operation, .. }
        | UiEvent::OperationRemoved { operation }
        | UiEvent::BackupRetrying { operation, .. } => Some(operation),
        UiEvent::MachineOnline { .. }
        | UiEvent::MachineOffline { .. }
        | UiEvent::MachinePending { .. }
        | UiEvent::MachineApproved { .. }
        | UiEvent::MachineRemoved { .. }
        | UiEvent::MachineReported { .. }
        | UiEvent::MachinePlans { .. }
        | UiEvent::MachineProgress { .. }
        | UiEvent::MachineClaims { .. }
        | UiEvent::MachineNoted { .. }
        | UiEvent::MachineRefused { .. }
        | UiEvent::ProposalChanged { .. }
        | UiEvent::Changed { .. }
        | UiEvent::BackupMissed { .. } => None,
    }
}

/// How long a re-read waits for the history before it counts as no answer: a
/// fetch that hangs would otherwise keep the one re-read out for good.
pub(crate) const REREAD_PATIENCE: Duration = Duration::from_secs(10);

/// How long the page waits for its events stream to open before it counts
/// as one that never opened: as long as it waits for a re-read's history. A
/// daemon that took the connection and stopped answering would otherwise
/// hold the page's connection for good, the page reading nothing again and
/// never saying it can't reach the daemon (#2411).
pub(crate) const OPENING_PATIENCE: Duration = REREAD_PATIENCE;

/// How long the next reading of a settle-poll (`ws::settle`) waits for the
/// history at `now`, when the poll's budget ends at `ends`, both on the
/// page's monotonic clock: as long as a re-read's, never past that end; none
/// once the end has come, and the poll stops. A daemon that takes a reading
/// and never answers it so holds the poll no longer than its budget, and a
/// wall clock set back holds it no longer either (#1518).
pub(crate) fn settle_patience(ends: Duration, now: Duration) -> Option<Duration> {
    let left = ends.checked_sub(now).filter(|left| !left.is_zero())?;
    Some(REREAD_PATIENCE.min(left))
}

/// How many times a re-read that got no history is tried again before the
/// page waits for the next end, or the stream's re-fetch, to read it.
const REREAD_RETRIES: u32 = 3;

/// The page's re-reads of its operations, one at a time. An end, or the
/// events stream opening, that arrives while one is out may be newer than
/// what that one reads, so it is owed one more, after it; any number of them
/// then are owed that same one, because a read finds everything told before
/// it. A re-read that gets no history is tried again, later each time, a few
/// times: the end it was for carries no result, so without it the row would
/// show none until the page is reloaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rereads {
    /// A re-read is out, or waits to be tried again.
    reading: bool,
    /// An end, or a stream opening, arrived while it was out: one more is owed.
    owed: bool,
    /// How many tries in a row got no history.
    failed: u32,
}

impl Rereads {
    /// An end arrived, or the events stream opened: whether to start a
    /// re-read now. With one out, the answer is no, and one more is owed
    /// after it.
    pub(crate) fn ask(&mut self) -> bool {
        if self.reading {
            self.owed = true;
            return false;
        }
        self.reading = true;
        true
    }

    /// The re-read that was out is done, `answered` with the history or not:
    /// how long to wait before the next one, or `None` for no next one. A try
    /// again after no answer reads every end told before it, so it is the one
    /// owed too; once the tries run out, only an end owed meanwhile reads again.
    pub(crate) fn finish(&mut self, answered: bool) -> Option<Duration> {
        if answered {
            self.failed = 0;
        } else if self.failed < REREAD_RETRIES {
            self.failed += 1;
            self.owed = false;
            return Some(Duration::from_secs(1 << (self.failed - 1)));
        } else {
            self.failed = 0;
        }
        self.reading = std::mem::take(&mut self.owed);
        self.reading.then_some(Duration::ZERO)
    }

    /// Whether one more read is owed after the one out: an end, an opening
    /// or a refusal asked for one while it was out, so the one out may have
    /// been read before it.
    pub(crate) fn owes(&self) -> bool {
        self.owed
    }

    /// Whether the re-read out, having got no answer, is the last: its tries
    /// have run out and none is owed, so `finish(false)` starts no other.
    /// Asked before `finish`.
    pub(crate) fn gives_up(&self) -> bool {
        self.failed >= REREAD_RETRIES && !self.owed
    }
}

/// How long the operations page waits, once a re-read's tries have run out
/// with the history's refusal still shown, before it reads the history
/// again: the refusal stands in for the table until a read gets the history,
/// so the page goes on asking, at this slower pace.
pub(crate) const REFUSAL_RECHECK: Duration = Duration::from_secs(5);

/// What a reading of the history got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landed {
    /// The history.
    Read,
    /// A typed refusal, such as `operation-log-unavailable`.
    Refused,
    /// No answer, or one that is neither the history nor a typed refusal.
    Lost,
}

/// What the operations page does with what it shows once a reading of its
/// history lands: the table, the refusal that stands in for it, or the
/// sentence that it can't reach the daemon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageStep {
    /// The page is ready, and shows the refusal the reading got.
    ShowRefusal,
    /// The page is ready, and shows the history: its refusal clears.
    ShowHistory,
    /// The page says it can't reach the daemon.
    ShowUnreachable,
    /// Leaves the page as it is.
    Keep,
}

/// What a re-read does once its reading has landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Reads again after this wait, which may be none.
    After(Duration),
    /// Waits this long, then reads again only if `HistoryReads::recheck`
    /// says so.
    Recheck(Duration),
    /// Reads no more until an end or an opening asks.
    Stop,
}

/// The stamp a reading of the history takes as it starts: later readings
/// take greater ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp(u64);

/// The operations page's readings of its history (#117): the fetch each
/// round of `ws::watch` starts with, and the re-reads `Rereads` paces. Two
/// of them can be out at once, and their answers can land in either order,
/// so each takes a stamp as it starts. An answer changes what the page
/// shows, the refusal that stands in for the table or the sentence that it
/// can't reach the daemon, unless a newer reading has already landed with
/// the history or a refusal: an older one read the history as it was
/// before, and must not hide a newer refusal or bring back a table a newer
/// read found unreadable. A newer reading still out, or one that got no
/// answer, says nothing of either, so it overtakes nothing. A re-read
/// the daemon refuses is tried again as one that got no answer is, and once
/// its tries have run out with the refusal still shown, the page reads again
/// every `REFUSAL_RECHECK`, so a history that can be read again heals the
/// page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HistoryReads {
    rereads: Rereads,
    /// The stamp of the last reading started.
    started: u64,
    /// The stamp of the newest reading that landed with the history or a
    /// refusal.
    decided: u64,
    /// Whether the page shows a refusal in the history's place.
    refused: bool,
}

impl HistoryReads {
    /// A reading of the history starts: its stamp.
    pub(crate) fn start(&mut self) -> Stamp {
        self.started = self.started.wrapping_add(1);
        Stamp(self.started)
    }

    /// The fetch of `ws::watch`'s round stamped `stamp` got `answer`: what
    /// the page shows. No answer means the page can't reach the daemon.
    pub(crate) fn landed(&mut self, stamp: Stamp, answer: Landed) -> PageStep {
        self.decide(stamp, answer, PageStep::ShowUnreachable)
    }

    /// What the page shows once the reading stamped `stamp` got `answer`,
    /// with `lost` when it got none. A reading overtaken by a newer one that
    /// landed with the history or a refusal leaves the page as it is: that
    /// one has the newer word on the history and the daemon.
    fn decide(&mut self, stamp: Stamp, answer: Landed, lost: PageStep) -> PageStep {
        if stamp.0 < self.decided {
            return PageStep::Keep;
        }
        match answer {
            Landed::Read => {
                self.decided = stamp.0;
                self.refused = false;
                PageStep::ShowHistory
            }
            Landed::Refused => {
                self.decided = stamp.0;
                self.refused = true;
                PageStep::ShowRefusal
            }
            Landed::Lost => lost,
        }
    }

    /// An end arrived, or the events stream opened: whether to start a
    /// re-read now, as `Rereads::ask` says.
    pub(crate) fn ask(&mut self) -> bool {
        self.rereads.ask()
    }

    /// The re-read stamped `stamp` got `answer`: what the page shows, as
    /// `landed` decides, and what the re-read does next. No answer to a
    /// re-read changes nothing: it is a refresh beside the stream, whose
    /// round says whether the daemon can be reached. A refusal is tried
    /// again as no answer is; an answer a newer reading started since counts
    /// as answered, since that newer one reads what it would have.
    pub(crate) fn reread_landed(&mut self, stamp: Stamp, answer: Landed) -> (PageStep, Next) {
        let overtaken = stamp != Stamp(self.started);
        let step = self.decide(stamp, answer, PageStep::Keep);
        let next = match self.rereads.finish(overtaken || answer == Landed::Read) {
            Some(wait) => Next::After(wait),
            None if self.refused => Next::Recheck(REFUSAL_RECHECK),
            None => Next::Stop,
        };
        (step, next)
    }

    /// After `Next::Recheck`'s wait: whether the re-read reads again. It
    /// stops once the refusal has cleared, or when another re-read has
    /// started meanwhile and carries on in its place.
    pub(crate) fn recheck(&mut self) -> bool {
        self.refused && self.rereads.ask()
    }
}

#[cfg(test)]
mod tests {
    // The decisions of §4.4, one test each; commit 1 wrote the red ones
    // against the stubs, and the merge and failed/warning tests came with
    // the code that passes them.

    use std::cell::Cell;
    use std::task::Poll;
    use std::time::Duration;

    use super::{
        Connection, Heard, HistoryReads, Landed, Next, OperationsState, PageStep, Progress,
        REFUSAL_RECHECK, REREAD_PATIENCE, Rereads, asks_for_a_reread, ended, events_url, opening,
        queued, reconnect_backoff, settle_patience, succeeded,
    };
    use api::{
        ErrorCode, EventResyncReason, EventStreamControl, OperationResultDto, OperationSummaryDto,
        OperationsPageDto, ProgressUnit, SequencedEvent, UiEvent, WarningCode,
    };

    /// The full operation ID of a test operation.
    fn id(short: &str) -> String {
        format!("018f0000-0000-7000-8000-{short:>012}")
    }

    /// The run a reading of the operation `id(short)` is of: its UUID's
    /// 32 hex digits as one number.
    fn run(short: &str) -> Option<u128> {
        u128::from_str_radix(&id(short).replace('-', ""), 16).ok()
    }

    /// A summary the daemon could have sent: `status` is the operation's
    /// life so far.
    fn summary(short: &str, status: &str, started: bool, finished: bool) -> OperationSummaryDto {
        OperationSummaryDto::new(
            id(short),
            "demo-home".to_owned(),
            "backup".to_owned(),
            status.to_owned(),
            "2026-11-09T10:00:00Z".to_owned(),
            started.then(|| "2026-11-09T10:00:01Z".to_owned()),
            finished.then(|| "2026-11-09T10:05:00Z".to_owned()),
            Vec::new(),
            None,
            None,
            None,
        )
        .unwrap_or_else(|problem| panic!("a valid summary: {problem:?}"))
    }

    /// A finished backup of three files, as the history holds it.
    fn succeeded_backup(short: &str) -> OperationSummaryDto {
        OperationSummaryDto::new(
            id(short),
            "demo-home".to_owned(),
            "backup".to_owned(),
            "succeeded".to_owned(),
            "2026-11-09T10:00:00Z".to_owned(),
            Some("2026-11-09T10:00:01Z".to_owned()),
            Some("2026-11-09T10:05:00Z".to_owned()),
            Vec::new(),
            None,
            Some(OperationResultDto::Backup {
                files: 3,
                bytes: 4096,
                duration_ms: 1000,
                snapshot: Some("cd".repeat(32)),
                bytes_processed: Some(65_536),
            }),
            None,
        )
        .unwrap_or_else(|problem| panic!("a valid summary: {problem:?}"))
    }

    const FIRST: &str = "000000000001";
    const SECOND: &str = "000000000002";

    #[test]
    fn a_state_shows_no_change_since_itself() {
        let state = OperationsState::from_history(
            vec![
                summary(SECOND, "running", true, false),
                succeeded_backup(FIRST),
            ],
            None,
        );
        assert_eq!(state.changes_since(&state.clone()), 0);
    }

    #[test]
    fn a_row_that_changed_is_one_change_however_many_events_changed_it() {
        let shown = OperationsState::from_history(
            vec![
                summary(SECOND, "running", true, false),
                succeeded_backup(FIRST),
            ],
            None,
        );
        let mut live = shown.clone();
        for current in 1..=5 {
            live.apply(&UiEvent::OperationProgress {
                operation: id(SECOND),
                step: None,
                unit: ProgressUnit::Count,
                current,
                total: Some(5),
                at: None,
            });
        }
        assert_eq!(live.changes_since(&shown), 1);
        live.apply(&UiEvent::OperationSucceeded {
            operation: id(SECOND),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        assert_eq!(live.changes_since(&shown), 1);
    }

    #[test]
    fn a_row_that_came_and_a_row_that_went_are_a_change_each() {
        let shown = OperationsState::from_history(
            vec![
                summary(SECOND, "running", true, false),
                succeeded_backup(FIRST),
            ],
            None,
        );
        let came = OperationsState::from_history(
            vec![
                summary("000000000003", "queued", false, false),
                summary(SECOND, "running", true, false),
                succeeded_backup(FIRST),
            ],
            None,
        );
        assert_eq!(came.changes_since(&shown), 1);
        let went =
            OperationsState::from_history(vec![summary(SECOND, "running", true, false)], None);
        assert_eq!(went.changes_since(&shown), 1);
        let both = OperationsState::from_history(
            vec![
                summary("000000000003", "queued", false, false),
                summary(SECOND, "succeeded", true, true),
            ],
            None,
        );
        assert_eq!(both.changes_since(&shown), 3);
    }

    #[test]
    fn an_operation_queued_merges_into_the_table_even_when_the_page_holds_none() {
        let mut state = OperationsState::default();
        let queued = numbered(
            "e1",
            1,
            UiEvent::OperationQueued {
                operation: id(FIRST),
                kind: "backup".to_owned(),
                plan: Some("demo-home".to_owned()),
                repository: None,
                queued_at: "2026-11-09T10:00:00Z".to_owned(),
            },
        );
        state.apply_sequenced(&queued);
        assert_eq!(state.rows.len(), 1);
        let row = &state.rows[0];
        assert_eq!(row.summary.id, id(FIRST));
        assert_eq!(row.summary.plan, "demo-home");
        assert_eq!(row.summary.kind, "backup");
        assert_eq!(row.summary.status, "queued");
        assert_eq!(row.summary.queued_at, "2026-11-09T10:00:00Z");
        assert_eq!(row.progress, None);

        state.apply_sequenced(&queued);
        assert_eq!(
            state.rows.len(),
            1,
            "a repeated queued event invents no row"
        );
        state.apply(&UiEvent::OperationStarted {
            operation: id(FIRST),
            repository: None,
            started_at: "2026-11-09T10:00:01Z".to_owned(),
        });
        assert_eq!(state.rows[0].summary.status, "running");
        assert_eq!(
            state.rows[0].summary.started_at.as_deref(),
            Some("2026-11-09T10:00:01Z")
        );
        state.apply(&UiEvent::OperationQueued {
            operation: id(SECOND),
            kind: "prune".to_owned(),
            plan: None,
            repository: Some("nas".to_owned()),
            queued_at: "2026-11-09T10:01:00Z".to_owned(),
        });
        assert_eq!(state.rows[0].summary.id, id(SECOND));
        assert_eq!(state.rows[0].summary.plan, "");
        assert_eq!(state.rows[0].summary.repository.as_deref(), Some("nas"));
        state.apply(&UiEvent::OperationRemoved {
            operation: id(SECOND),
        });
        state.apply(&UiEvent::OperationQueued {
            operation: id(SECOND),
            kind: "prune".to_owned(),
            plan: None,
            repository: Some("nas".to_owned()),
            queued_at: "2026-11-09T10:01:00Z".to_owned(),
        });
        assert_eq!(state.rows.len(), 1, "a removed row never comes back");
        assert_eq!(state.rows[0].summary.id, id(FIRST));
    }

    /// A restore queued elsewhere, as `OperationQueued` tells it.
    fn restore_queued(short: &str) -> UiEvent {
        UiEvent::OperationQueued {
            operation: id(short),
            kind: "restore".to_owned(),
            plan: None,
            repository: Some("nas".to_owned()),
            queued_at: "2026-11-09T10:00:00Z".to_owned(),
        }
    }

    /// The same restore as the history holds it, at `status`: with the
    /// entry it reads and where it writes.
    fn restore_read(short: &str, status: &str) -> OperationSummaryDto {
        let mut summary = summary(short, status, status != "queued", false);
        summary.plan = String::new();
        summary.kind = "restore".to_owned();
        summary.repository = Some("nas".to_owned());
        summary.entry = Some("/home/demo/notes.txt".to_owned());
        summary.restored_to = Some(api::RestoredToDto::InPlace);
        summary
    }

    #[test]
    fn a_queued_row_built_from_its_event_takes_the_historys_summary_on_a_merge() {
        for (held, read) in [
            ("queued", "queued"),
            ("running", "running"),
            ("running", "queued"),
        ] {
            let mut state = OperationsState::default();
            state.apply(&restore_queued(FIRST));
            if held == "running" {
                state.apply(&UiEvent::OperationStarted {
                    operation: id(FIRST),
                    repository: None,
                    started_at: "2026-11-09T10:00:01Z".to_owned(),
                });
            }
            state.apply(&UiEvent::OperationWarning {
                operation: id(FIRST),
                code: WarningCode::SourceUnreadable,
                args: Vec::new(),
            });
            state.merge(page(vec![restore_read(FIRST, read)], None));
            let row = state.row(&id(FIRST)).expect("the row stays");
            assert_eq!(row.summary.status, held, "{held} over {read}");
            assert_eq!(
                row.summary.entry.as_deref(),
                Some("/home/demo/notes.txt"),
                "{held} over {read}"
            );
            assert_eq!(
                row.summary.restored_to,
                Some(api::RestoredToDto::InPlace),
                "{held} over {read}"
            );
            assert_eq!(
                row.summary.warning_codes,
                vec![WarningCode::SourceUnreadable],
                "the warning the page heard stays, {held} over {read}"
            );
        }
    }

    #[test]
    fn a_queued_event_for_a_row_the_page_doesnt_hold_asks_for_the_history() {
        let mut state = OperationsState::default();
        assert!(state.misses_a_start(&restore_queued(FIRST)));
        state.apply(&restore_queued(FIRST));
        assert!(!state.misses_a_start(&restore_queued(FIRST)), "held");
        state.apply(&UiEvent::OperationRemoved {
            operation: id(FIRST),
        });
        assert!(
            !state.misses_a_start(&restore_queued(FIRST)),
            "a row the history let go of stays gone"
        );
    }

    #[test]
    fn a_changed_hint_counts_for_a_status_read_and_asks_no_history_reread() {
        let mut state = OperationsState::from_history(Vec::new(), None);
        let hint = UiEvent::Changed {
            topics: vec![api::Topic::Unknown],
        };
        assert!(!asks_for_a_reread(&hint));
        state.apply(&hint);
        state.apply(&hint);
        assert_eq!(state.status_hints, 2);
        assert!(state.rows.is_empty());
    }

    #[test]
    fn the_history_arrives_newest_first_with_its_cursor() {
        let state = OperationsState::from_history(
            vec![succeeded_backup(SECOND), succeeded_backup(FIRST)],
            Some(id(SECOND)),
        );
        assert_eq!(
            state
                .rows
                .iter()
                .map(|row| row.summary.id.as_str())
                .collect::<Vec<_>>(),
            [id(SECOND).as_str(), id(FIRST).as_str()],
            "the newest operation is the first row"
        );
        assert_eq!(state.rows[0].progress, None);
        assert_eq!(state.next, Some(id(SECOND)));
    }

    #[test]
    fn an_empty_history_is_an_empty_state() {
        let state = OperationsState::from_history(Vec::new(), None);
        assert!(state.rows.is_empty());
        assert_eq!(state.next, None);
    }

    #[test]
    fn a_started_event_marks_its_row_running() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        state.apply(&UiEvent::OperationStarted {
            operation: id(FIRST),
            repository: Some("demo".to_owned()),
            started_at: "2026-11-09T10:00:01Z".to_owned(),
        });
        let row = &state.rows[0];
        assert_eq!(row.summary.status, "running");
        assert_eq!(
            row.summary.started_at.as_deref(),
            Some("2026-11-09T10:00:01Z")
        );
    }

    // The page reads the history once its events stream is open (#305), so
    // news told before that read can reach the page after it: what the read
    // already has, the news must not take back or count twice.

    #[test]
    fn a_start_heard_after_a_read_that_has_the_run_further_along_changes_nothing() {
        for (status, finished) in [
            ("running", false),
            ("succeeded", true),
            ("failed", true),
            ("cancelled", true),
        ] {
            let mut state =
                OperationsState::from_history(vec![summary(FIRST, status, true, finished)], None);
            let read = state.clone();
            state.apply(&UiEvent::OperationStarted {
                operation: id(FIRST),
                repository: Some("demo".to_owned()),
                started_at: "2026-11-09T10:00:09Z".to_owned(),
            });
            assert_eq!(state, read, "a {status} row");
        }
    }

    #[test]
    fn progress_and_warnings_heard_after_a_read_that_has_the_end_change_nothing() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "succeeded", true, true)], None);
        state.rows[0].summary.status = "succeeded-with-warnings".to_owned();
        state.rows[0].summary.warning_codes = vec![WarningCode::SourceUnreadable];
        let read = state.clone();
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        state.apply(&UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        });
        assert_eq!(state, read);
    }

    #[test]
    fn a_progress_event_updates_only_the_live_part_of_the_row() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        assert_eq!(
            state.rows[0].progress,
            Some(Progress {
                step: None,
                unit: ProgressUnit::Count,
                current: 3,
                total: Some(10),
                reported_at: None,
                since: None,
                run: run(FIRST),
            })
        );
        assert_eq!(state.rows[0].summary.status, "running");
    }

    /// A row whose ID isn't a UUID is of no known run, so its bar measures
    /// no pace (#2330).
    #[test]
    fn a_progress_event_of_an_operation_that_is_no_uuid_is_of_no_run() {
        let mut row = summary(FIRST, "running", true, false);
        row.id = "op-1".to_owned();
        let mut state = OperationsState::from_history(vec![row], None);
        state.apply(&UiEvent::OperationProgress {
            operation: "op-1".to_owned(),
            step: None,
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        assert_eq!(
            state.rows[0].progress.map(|progress| progress.run),
            Some(None)
        );
    }

    /// Each report says the step its numbers are of: a report with no step
    /// leaves none from the one before it.
    #[test]
    fn a_progress_event_brings_the_row_its_step() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: Some(api::OperationStep::ReadingIndex),
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        assert_eq!(
            state.rows[0].progress,
            Some(Progress {
                step: Some(api::OperationStep::ReadingIndex),
                unit: ProgressUnit::Count,
                current: 3,
                total: Some(10),
                reported_at: None,
                since: None,
                run: run(FIRST),
            })
        );
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 1,
            total: None,
            at: None,
        });
        assert_eq!(
            state.rows[0].progress,
            Some(Progress {
                step: None,
                unit: ProgressUnit::Count,
                current: 1,
                total: None,
                reported_at: None,
                since: None,
                run: run(FIRST),
            })
        );
    }

    /// Each report says what its bar counts, so the row can say its amounts
    /// as sizes when they are bytes (§16, decision 83).
    #[test]
    fn a_progress_event_brings_the_row_what_its_bar_counts() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        for unit in [ProgressUnit::Bytes, ProgressUnit::Count] {
            state.apply(&UiEvent::OperationProgress {
                operation: id(FIRST),
                step: Some(api::OperationStep::BackingUp),
                unit,
                current: 3,
                total: Some(10),
                at: None,
            });
            assert_eq!(
                state.rows[0].progress.map(|progress| progress.unit),
                Some(unit)
            );
        }
    }

    /// Each report says when the daemon heard it, so the row can say when
    /// a run without a total last reported (§4.5); a daemon older than the
    /// field, or an instant that isn't RFC 3339, says nothing of it, never
    /// a guess.
    #[test]
    fn a_progress_event_brings_the_row_the_instant_the_daemon_heard_it() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        let report = |at: Option<&str>| UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Bytes,
            current: 8,
            total: None,
            at: at.map(str::to_owned),
        };
        state.apply(&report(Some("2026-11-09T10:01:00Z")));
        assert_eq!(
            state.rows[0]
                .progress
                .and_then(|progress| progress.reported_at),
            Some("2026-11-09T10:01:00Z".parse::<jiff::Timestamp>().unwrap())
        );
        for unread in [None, Some("a minute ago")] {
            state.apply(&report(unread));
            assert_eq!(
                state.rows[0]
                    .progress
                    .and_then(|progress| progress.reported_at),
                None,
                "{unread:?}"
            );
        }
    }

    /// A step that has counted nothing keeps the instant the daemon heard
    /// it begin, however often it reports again: a rustic spinner reports
    /// only as it begins and ends, so its last report says nothing of
    /// whether it is still busy. A new step, a new total or a count that
    /// goes back is a new measure, which begins at its own report.
    #[test]
    fn a_step_keeps_the_instant_the_daemon_heard_it_begin() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        let report = |step, current, total, at: &str| UiEvent::OperationProgress {
            operation: id(FIRST),
            step,
            unit: ProgressUnit::Count,
            current,
            total,
            at: Some(at.to_owned()),
        };
        let since = |state: &OperationsState| {
            state.rows[0]
                .progress
                .and_then(|progress| progress.since)
                .map(|at| at.to_string())
        };
        let listing = Some(api::OperationStep::ListingPacks);
        let repacking = Some(api::OperationStep::Repacking);
        state.apply(&report(listing, 0, None, "2026-11-09T10:01:00Z"));
        state.apply(&report(listing, 0, None, "2026-11-09T10:03:00Z"));
        state.apply(&report(listing, 4, None, "2026-11-09T10:04:00Z"));
        assert_eq!(since(&state).as_deref(), Some("2026-11-09T10:01:00Z"));
        for (step, current, total, at) in [
            (repacking, 4, None, "2026-11-09T10:05:00Z"),
            (repacking, 4, Some(10), "2026-11-09T10:06:00Z"),
            (repacking, 1, Some(10), "2026-11-09T10:07:00Z"),
        ] {
            state.apply(&report(step, current, total, at));
            assert_eq!(
                since(&state).as_deref(),
                Some(at),
                "{step:?} {current} of {total:?}"
            );
        }
    }

    #[test]
    fn a_succeeded_event_ends_the_row_and_its_progress_with_it() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.rows[0].progress = Some(Progress {
            step: None,
            unit: ProgressUnit::Count,
            current: 9,
            total: Some(10),
            reported_at: None,
            since: None,
            run: None,
        });
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        let row = &state.rows[0];
        assert_eq!(row.summary.status, "succeeded");
        assert_eq!(
            row.summary.finished_at.as_deref(),
            Some("2026-11-09T10:05:00Z")
        );
        assert_eq!(row.progress, None, "progress is transient");
    }

    #[test]
    fn an_event_about_an_operation_the_state_does_not_hold_is_ignored() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        let before = state.clone();
        for event in [
            UiEvent::OperationStarted {
                operation: id(SECOND),
                repository: None,
                started_at: "2026-11-09T10:00:01Z".to_owned(),
            },
            UiEvent::OperationProgress {
                operation: id(SECOND),
                step: None,
                unit: ProgressUnit::Count,
                current: 1,
                total: None,
                at: None,
            },
        ] {
            state.apply(&event);
        }
        assert_eq!(state, before, "no half-invented row");
    }

    #[test]
    fn a_row_is_found_by_its_operations_id() {
        let state = OperationsState::from_history(
            vec![succeeded_backup(SECOND), succeeded_backup(FIRST)],
            None,
        );
        assert_eq!(state.row(&id(SECOND)), Some(&state.rows[0]));
        assert_eq!(state.row(&id(FIRST)), Some(&state.rows[1]));
        assert_eq!(
            state.row(&id("3")),
            None,
            "a run the state does not hold has no row"
        );
    }

    #[test]
    fn a_failed_event_ends_the_row_with_its_code() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationFailed {
            operation: id(FIRST),
            code: ErrorCode::EngineUnavailable,
            args: vec![api::MsgArg::Text("no such program".to_owned())],
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        let row = &state.rows[0];
        assert_eq!(row.summary.status, "failed");
        assert_eq!(row.summary.failure_code, Some(ErrorCode::EngineUnavailable));
        assert_eq!(
            row.summary.failure,
            Some(api::ErrorDto::new(
                ErrorCode::EngineUnavailable,
                [],
                Some("no such program".to_owned())
            )),
            "the engine's own words are the detail"
        );
        assert_eq!(
            row.summary.finished_at.as_deref(),
            Some("2026-11-09T10:05:00Z")
        );
        assert_eq!(row.progress, None, "progress is transient");
    }

    #[test]
    fn a_late_end_event_does_not_overwrite_a_rereads_failure_code() {
        for event in [
            UiEvent::OperationSucceeded {
                operation: id(FIRST),
                finished_at: "2026-11-09T10:05:01Z".to_owned(),
                warnings: Vec::new(),
            },
            UiEvent::OperationFailed {
                operation: id(FIRST),
                code: ErrorCode::EngineUnavailable,
                args: vec![api::MsgArg::Text("the late event".to_owned())],
                finished_at: "2026-11-09T10:05:01Z".to_owned(),
                warnings: Vec::new(),
            },
        ] {
            let mut failed = summary(FIRST, "failed", true, true);
            failed.failure_code = Some(ErrorCode::RepositoryUnknown);
            failed.failure = Some(api::ErrorDto::new(ErrorCode::RepositoryUnknown, [], None));
            // The history re-read completes before the end event it asked for.
            let mut state = OperationsState::from_history(vec![failed], None);
            let reread = state.clone();

            state.apply(&event);

            assert_eq!(state, reread, "{event:?}");
        }
    }

    #[test]
    fn a_warning_is_recorded_and_a_success_after_warnings_is_its_own_status() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        });
        assert_eq!(
            state.rows[0].summary.warning_codes,
            [WarningCode::SourceUnreadable]
        );
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        assert_eq!(state.rows[0].summary.status, "succeeded-with-warnings");
    }

    #[test]
    fn a_merged_page_never_regresses_a_status_an_event_advanced() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        state.apply(&UiEvent::OperationStarted {
            operation: id(FIRST),
            repository: Some("demo".to_owned()),
            started_at: "2026-11-09T10:00:01Z".to_owned(),
        });
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        // The store's write of the start can lag the event: the re-read still
        // says queued.
        state.merge(page(vec![summary(FIRST, "queued", false, false)], None));
        let row = &state.rows[0];
        assert_eq!(row.summary.status, "running");
        assert_eq!(
            row.summary.started_at.as_deref(),
            Some("2026-11-09T10:00:01Z")
        );
        assert_eq!(
            row.progress,
            Some(Progress {
                step: None,
                unit: ProgressUnit::Count,
                current: 3,
                total: Some(10),
                reported_at: None,
                since: None,
                run: run(FIRST),
            }),
            "the live part of the row survives the merge"
        );
    }

    #[test]
    fn a_merged_page_adopts_the_end_the_store_has_and_the_page_does_not_hold() {
        // The settle-poll after a cancel: the page takes no news from a
        // cancel's event, the re-read is where the end comes from.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.merge(page(vec![summary(FIRST, "cancelled", true, true)], None));
        assert_eq!(state.rows[0].summary.status, "cancelled");

        // A run the events stream holds that the page has not written yet
        // stays, first, because it is the newest thing on the page.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.merge(page(vec![succeeded_backup(SECOND)], Some(id(SECOND))));
        assert_eq!(
            state
                .rows
                .iter()
                .map(|row| row.summary.id.as_str())
                .collect::<Vec<_>>(),
            [id(FIRST).as_str(), id(SECOND).as_str()],
            "the run the page does not hold yet stays, newest"
        );
        assert_eq!(state.rows[0].summary.status, "running");
        assert_eq!(state.next, Some(id(SECOND)));
    }

    /// A page of the history, as the daemon answers it.
    fn page(operations: Vec<OperationSummaryDto>, next: Option<String>) -> OperationsPageDto {
        OperationsPageDto {
            items: operations,
            next,
        }
    }

    #[test]
    fn the_backoff_doubles_from_one_second_and_stops_at_thirty() {
        assert_eq!(reconnect_backoff(1), Duration::from_secs(1));
        assert_eq!(reconnect_backoff(2), Duration::from_secs(2));
        assert_eq!(reconnect_backoff(3), Duration::from_secs(4));
        assert_eq!(reconnect_backoff(6), Duration::from_secs(30));
        assert_eq!(
            reconnect_backoff(60),
            Duration::from_secs(30),
            "the cap holds"
        );
    }
    #[test]
    fn the_events_url_is_the_origin_over_websocket() {
        assert_eq!(
            events_url("http://127.0.0.1:8080", None),
            "ws://127.0.0.1:8080/api/v1/events"
        );
        assert_eq!(
            events_url("https://demo.example", None),
            "wss://demo.example/api/v1/events"
        );
        assert_eq!(
            events_url("https://demo.example/", None),
            "wss://demo.example/api/v1/events",
            "a trailing slash is not doubled"
        );
        assert_eq!(
            events_url(
                "https://demo.example",
                Some(&api::EventCursor::new("epoch".to_owned(), 7))
            ),
            "wss://demo.example/api/v1/events?after=epoch.7"
        );
    }

    #[test]
    fn a_stream_that_opened_is_one_to_read() {
        assert_eq!(
            opening(Poll::Ready(()), true, || Poll::Pending),
            Poll::Ready(true)
        );
    }

    #[test]
    fn a_stream_that_failed_before_it_opened_is_none() {
        // The browser's error, which readiness comes with.
        assert_eq!(
            opening(Poll::Ready(()), false, || Poll::Pending),
            Poll::Ready(false)
        );
    }

    #[test]
    fn a_stream_still_opening_is_asked_so_that_its_close_wakes_the_opening() {
        // Firefox's close alone, with no error, when the daemon goes away
        // mid-handshake (#2411), wakes only the stream: the opening must
        // poll it while it waits. The next poll finds it ready, unopened.
        let asked = Cell::new(false);
        let waiting = opening(Poll::Pending, false, || {
            asked.set(true);
            Poll::Pending
        });
        assert_eq!(waiting, Poll::Pending);
        assert!(
            asked.get(),
            "the opening never polled the stream, so its close wakes nothing"
        );
        assert_eq!(
            opening(Poll::Ready(()), false, || Poll::Pending),
            Poll::Ready(false)
        );
    }

    #[test]
    fn a_stream_that_brought_something_before_it_opened_has_nothing_to_read() {
        // gloo doesn't do this today (see `opening`); were it to, the item
        // is no opening.
        assert_eq!(
            opening(Poll::Pending, false, || Poll::Ready(())),
            Poll::Ready(false)
        );
    }

    #[test]
    fn a_stream_still_opening_that_has_brought_nothing_is_waited_for() {
        assert_eq!(
            opening(Poll::Pending, false, || Poll::Pending),
            Poll::Pending
        );
    }

    #[test]
    fn a_stream_that_opened_keeps_its_first_message_for_its_reader() {
        let asked = Cell::new(false);
        let opened = opening(Poll::Ready(()), true, || {
            asked.set(true);
            Poll::Ready(())
        });
        assert_eq!(opened, Poll::Ready(true));
        assert!(
            !asked.get(),
            "the opening took the stream's first message, which its reader never sees"
        );
    }

    #[test]
    fn ended_names_the_statuses_a_run_ends_with() {
        for status in ["queued", "running"] {
            assert!(!ended(status), "{status} is still going");
        }
        for status in [
            "succeeded",
            "succeeded-with-warnings",
            "cancelled",
            "failed",
        ] {
            assert!(ended(status), "{status} is an end");
        }
    }

    #[test]
    fn queued_names_only_the_status_of_an_operation_waiting_its_turn() {
        assert!(queued("queued"));
        for status in ["running", "succeeded", "failed", "cancelled"] {
            assert!(!queued(status), "{status} isn't waiting");
        }
    }

    #[test]
    fn a_reconnects_refetch_corrects_a_stale_row_and_keeps_an_advanced_one() {
        // FIRST was read before the disconnect and ended while the page was
        // away; SECOND was advanced by an event the store had not written
        // when the socket dropped. The re-fetch adopts FIRST's end and
        // leaves SECOND ahead of the store, newest.
        let mut state = OperationsState::from_history(
            vec![
                summary(SECOND, "queued", false, false),
                summary(FIRST, "running", true, false),
            ],
            None,
        );
        state.apply(&UiEvent::OperationStarted {
            operation: id(SECOND),
            repository: Some("demo".to_owned()),
            started_at: "2026-11-09T10:00:02Z".to_owned(),
        });
        state.apply(&UiEvent::OperationProgress {
            operation: id(SECOND),
            step: None,
            unit: ProgressUnit::Count,
            current: 4,
            total: Some(9),
            at: None,
        });
        let mut failed = summary(FIRST, "failed", true, true);
        failed.failure_code = Some(ErrorCode::RepositoryUnknown);
        failed.failure = Some(api::ErrorDto::new(ErrorCode::RepositoryUnknown, [], None));
        state.merge(page(vec![failed], None));
        let (second, first) = (&state.rows[0], &state.rows[1]);
        assert_eq!(
            first.summary.status, "failed",
            "the re-read corrects the row that went stale"
        );
        assert_eq!(
            second.summary.status, "running",
            "an event's advance survives the re-read"
        );
        assert_eq!(
            second.summary.started_at.as_deref(),
            Some("2026-11-09T10:00:02Z")
        );
        assert_eq!(
            second.progress,
            Some(Progress {
                step: None,
                unit: ProgressUnit::Count,
                current: 4,
                total: Some(9),
                reported_at: None,
                since: None,
                run: run(SECOND),
            })
        );
    }

    #[test]
    fn a_merged_page_drops_a_run_that_already_ended_and_it_does_not_hold() {
        // The re-read is the truth for what it holds: a run that ended while
        // the page was away and has already left the store's first page is
        // gone, not kept forever as a zombie.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "succeeded", true, true)], None);
        state.merge(page(vec![succeeded_backup(SECOND)], None));
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].summary.id, id(SECOND));
    }

    #[test]
    fn a_merged_page_gives_a_run_that_ended_live_the_result_the_store_has() {
        // The end came by an event, which carries no result; the re-read
        // that follows is where the row learns what the run produced.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        assert_eq!(state.rows[0].summary.result, None);
        state.merge(page(vec![succeeded_backup(FIRST)], None));
        assert_eq!(
            state.rows[0].summary.result,
            succeeded_backup(FIRST).result,
            "the row shows what the store says the run produced"
        );
        assert_eq!(state.rows[0].summary.status, "succeeded");
    }

    /// `summary` with the warnings `codes`, newest last, as the history
    /// holds them.
    fn warned(mut summary: OperationSummaryDto, codes: &[WarningCode]) -> OperationSummaryDto {
        summary.warning_codes = codes.to_vec();
        summary
    }

    #[test]
    fn a_reread_at_the_same_stage_adds_the_warnings_the_page_missed() {
        // The page heard the start and some progress; a hook before the run
        // warned, which no event tells (#328). The re-read has the warning,
        // and the rest of the row stays as the page has it.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        state.apply(&UiEvent::OperationStarted {
            operation: id(FIRST),
            repository: Some("demo".to_owned()),
            started_at: "2026-11-09T10:00:01.234567Z".to_owned(),
        });
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 3,
            total: Some(10),
            at: None,
        });
        state.merge(page(
            vec![warned(
                summary(FIRST, "running", true, false),
                &[WarningCode::HookWarning],
            )],
            None,
        ));
        let row = &state.rows[0];
        assert_eq!(row.summary.warning_codes, [WarningCode::HookWarning]);
        assert_eq!(row.summary.status, "running");
        assert_eq!(
            row.summary.started_at.as_deref(),
            Some("2026-11-09T10:00:01.234567Z"),
            "the start the page heard stays"
        );
        assert_eq!(
            row.progress,
            Some(Progress {
                step: None,
                unit: ProgressUnit::Count,
                current: 3,
                total: Some(10),
                reported_at: None,
                since: None,
                run: run(FIRST),
            }),
            "the live part of the row survives the merge"
        );
    }

    #[test]
    fn a_reread_adds_each_warning_the_page_lacks_once() {
        // The page heard one unreadable source; the history has the hook's
        // warning from before the run. Each is in the row once, the
        // history's first, however often the history is read again.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        let unreadable = UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        };
        state.apply(&unreadable);
        let history = warned(
            summary(FIRST, "running", true, false),
            &[WarningCode::HookWarning],
        );
        state.merge(page(vec![history.clone()], None));
        assert_eq!(
            state.rows[0].summary.warning_codes,
            [WarningCode::HookWarning, WarningCode::SourceUnreadable]
        );
        state.merge(page(vec![history], None));
        assert_eq!(
            state.rows[0].summary.warning_codes,
            [WarningCode::HookWarning, WarningCode::SourceUnreadable],
            "a second read adds nothing the row has"
        );
    }

    /// The row names each kind of warning once, as the history page does
    /// (#508): a second warning of a kind the row names adds nothing, heard
    /// or read.
    #[test]
    fn a_row_names_each_kind_of_warning_once() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        let unreadable = UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        };
        state.apply(&unreadable);
        state.apply(&unreadable);
        assert_eq!(
            state.rows[0].summary.warning_codes,
            [WarningCode::SourceUnreadable]
        );
        // A row held from before, with the code twice, and a history that
        // names it once: the row names it once.
        state.rows[0].summary.warning_codes =
            vec![WarningCode::SourceUnreadable, WarningCode::SourceUnreadable];
        state.merge(page(
            vec![warned(
                summary(FIRST, "running", true, false),
                &[WarningCode::SourceUnreadable],
            )],
            None,
        ));
        assert_eq!(
            state.rows[0].summary.warning_codes,
            [WarningCode::SourceUnreadable]
        );
    }

    #[test]
    fn a_run_whose_warning_came_only_from_the_history_ends_with_warnings() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.merge(page(
            vec![warned(
                summary(FIRST, "running", true, false),
                &[WarningCode::SourceUnreadable],
            )],
            None,
        ));
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        assert_eq!(state.rows[0].summary.status, "succeeded-with-warnings");
    }

    #[test]
    fn a_reread_that_moves_a_queued_row_on_keeps_the_warnings_the_page_heard() {
        // The page read the run as queued, and its start was told before the
        // stream opened; a warning then reached the queued row. The read
        // that says running keeps that warning beside the history's own.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        state.apply(&UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        });
        let read = warned(
            summary(FIRST, "running", true, false),
            &[WarningCode::HookWarning],
        );
        state.merge(page(vec![read.clone()], None));
        let row = &state.rows[0];
        assert_eq!(
            row.summary.warning_codes,
            [WarningCode::HookWarning, WarningCode::SourceUnreadable]
        );
        assert_eq!(row.summary.status, "running");
        assert_eq!(row.summary.started_at, read.started_at, "the read's start");
    }

    #[test]
    fn the_end_the_store_has_replaces_the_end_the_page_heard() {
        // The page heard the end before it had every warning: the end
        // re-read is where the row learns how the run ended in full.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00.123456Z".to_owned(),
            warnings: Vec::new(),
        });
        assert_eq!(state.rows[0].summary.status, "succeeded");
        let mut ended = warned(succeeded_backup(FIRST), &[WarningCode::HookWarning]);
        ended.status = "succeeded-with-warnings".to_owned();
        state.merge(page(vec![ended.clone()], None));
        assert_eq!(state.rows[0].summary, ended);
        assert_eq!(state.rows[0].progress, None);
    }

    #[test]
    fn a_reread_behind_an_end_the_page_heard_adds_nothing_to_the_ended_row() {
        // The end came by an event before the store had it: the read still
        // says running. As an event's warning reaches only a row that has
        // not ended, so does a read's; the end re-read brings the store's end.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        let before = state.clone();
        state.merge(page(
            vec![warned(
                summary(FIRST, "running", true, false),
                &[WarningCode::HookWarning],
            )],
            None,
        ));
        assert_eq!(state, before);
    }

    #[test]
    fn an_end_the_store_has_is_taken_whole_over_the_warnings_the_page_heard() {
        // Of two ends the store's is the whole truth: a warning the page
        // heard and the store's end lacks is not kept, as it is for a row
        // the read moves on.
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply(&UiEvent::OperationWarning {
            operation: id(FIRST),
            code: WarningCode::SourceUnreadable,
            args: Vec::new(),
        });
        state.apply(&UiEvent::OperationSucceeded {
            operation: id(FIRST),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        });
        let mut ended = warned(succeeded_backup(FIRST), &[WarningCode::HookWarning]);
        ended.status = "succeeded-with-warnings".to_owned();
        state.merge(page(vec![ended.clone()], None));
        assert_eq!(state.rows[0].summary, ended);
    }

    #[test]
    fn every_2xx_answer_is_a_success_and_nothing_else_is() {
        for status in [200, 201, 202, 204, 299] {
            assert!(succeeded(status), "{status}");
        }
        for status in [0, 100, 199, 300, 400, 409, 422, 500, 503] {
            assert!(!succeeded(status), "{status}");
        }
    }

    #[test]
    fn the_end_of_a_run_asks_for_a_reread_and_nothing_else_does() {
        let operation = id(FIRST);
        let finished_at = "2026-11-09T10:05:00Z".to_owned();
        assert!(asks_for_a_reread(&UiEvent::OperationSucceeded {
            operation: operation.clone(),
            finished_at: finished_at.clone(),
            warnings: Vec::new(),
        }));
        assert!(asks_for_a_reread(&UiEvent::OperationFailed {
            operation: operation.clone(),
            code: ErrorCode::EngineUnavailable,
            args: Vec::new(),
            finished_at: finished_at.clone(),
            warnings: Vec::new(),
        }));
        assert!(
            asks_for_a_reread(&UiEvent::OperationCanceled {
                operation: operation.clone(),
                finished_at,
                warnings: Vec::new(),
            }),
            "a cancel, made elsewhere as much as here (#1518)"
        );
        for event in [
            UiEvent::OperationStarted {
                operation: operation.clone(),
                repository: None,
                started_at: "2026-11-09T10:00:01Z".to_owned(),
            },
            UiEvent::OperationProgress {
                operation: operation.clone(),
                step: None,
                unit: ProgressUnit::Count,
                current: 1,
                total: Some(3),
                at: None,
            },
            UiEvent::OperationWarning {
                operation,
                code: WarningCode::SourceUnreadable,
                args: Vec::new(),
            },
            UiEvent::MachineOnline {
                machine: "demo-agent".to_owned(),
                at: "2026-11-09T10:00:00Z".to_owned(),
            },
            UiEvent::MachineOffline {
                machine: "demo-agent".to_owned(),
                at: "2026-11-09T10:00:00Z".to_owned(),
            },
        ] {
            assert!(!asks_for_a_reread(&event), "{event:?}");
        }
    }

    /// A `Rereads::finish` that starts the next re-read at once.
    const AT_ONCE: Option<Duration> = Some(Duration::ZERO);

    #[test]
    fn an_end_starts_a_reread_when_none_is_out() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask(), "the first end reads at once");
        assert_eq!(
            rereads.finish(true),
            None,
            "an end told before it is in what it read"
        );
        assert!(rereads.ask(), "a later end reads again");
    }

    #[test]
    fn ends_during_a_reread_are_owed_one_more_and_only_one() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        assert!(!rereads.owes(), "the first is owed nothing after it");
        assert!(!rereads.ask(), "one re-read is out at a time");
        assert!(!rereads.ask(), "a third end shares the one owed");
        assert!(rereads.owes(), "the one out may have been read before them");
        assert_eq!(
            rereads.finish(true),
            AT_ONCE,
            "the owed re-read starts as the first ends"
        );
        assert!(!rereads.ask(), "and it is out in turn");
        assert_eq!(
            rereads.finish(true),
            AT_ONCE,
            "an end during it is owed one more"
        );
        assert_eq!(
            rereads.finish(true),
            None,
            "with nothing owed, the reading stops"
        );
        assert!(rereads.ask(), "and the next end starts it again");
    }

    /// A settle-poll's reading waits for the history as long as a re-read's
    /// does, never past the poll's end, and none is sent once the end has
    /// come (#1518).
    #[test]
    fn a_settle_polls_reading_waits_no_longer_than_a_reread_nor_past_its_end() {
        let millis = Duration::from_millis;
        let ends = millis(120_000);
        assert_eq!(settle_patience(ends, Duration::ZERO), Some(REREAD_PATIENCE));
        assert_eq!(
            settle_patience(ends, millis(110_000)),
            Some(REREAD_PATIENCE)
        );
        assert_eq!(settle_patience(ends, millis(110_001)), Some(millis(9_999)));
        assert_eq!(settle_patience(ends, millis(119_999)), Some(millis(1)));
        assert_eq!(settle_patience(ends, ends), None);
        assert_eq!(settle_patience(ends, millis(120_001)), None);
    }

    /// A start the page doesn't hold, as a scheduled run's, has the page read
    /// the history again; one it holds, one the history let go of, and any
    /// other news don't (#1518).
    #[test]
    fn a_start_the_page_doesnt_hold_asks_for_a_reread() {
        let started = |short: &str| UiEvent::OperationStarted {
            operation: id(short),
            repository: None,
            started_at: "2026-11-09T10:00:01Z".to_owned(),
        };
        let mut state = OperationsState::from_history(
            vec![
                summary(SECOND, "queued", false, false),
                succeeded_backup(FIRST),
            ],
            None,
        );
        state.apply(&UiEvent::OperationRemoved {
            operation: id("000000000003"),
        });
        assert!(state.misses_a_start(&started("000000000004")));
        assert!(!state.misses_a_start(&started(SECOND)), "held");
        assert!(!state.misses_a_start(&started(FIRST)), "held, ended");
        assert!(!state.misses_a_start(&started("000000000003")), "let go of");
        assert!(
            !state.misses_a_start(&UiEvent::OperationSucceeded {
                operation: id("000000000004"),
                finished_at: "2026-11-09T10:05:00Z".to_owned(),
                warnings: Vec::new(),
            }),
            "not a start"
        );
    }

    #[test]
    fn a_reread_that_gets_no_history_is_tried_again_three_times_later_each_time() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        assert_eq!(rereads.finish(false), Some(Duration::from_secs(1)));
        assert!(!rereads.ask(), "a try that waits is still out");
        assert_eq!(rereads.finish(false), Some(Duration::from_secs(2)));
        assert_eq!(rereads.finish(false), Some(Duration::from_secs(4)));
        assert_eq!(rereads.finish(false), None, "the tries ran out");
        assert!(rereads.ask(), "and the next end reads again");
    }

    #[test]
    fn a_reread_that_gets_the_history_starts_the_tries_over() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        assert_eq!(rereads.finish(false), Some(Duration::from_secs(1)));
        assert_eq!(rereads.finish(true), None);
        assert!(rereads.ask());
        assert_eq!(
            rereads.finish(false),
            Some(Duration::from_secs(1)),
            "the first try again of a new re-read waits the least"
        );
    }

    #[test]
    fn a_try_again_reads_the_ends_told_during_the_try_that_got_nothing() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        assert!(!rereads.ask(), "an end during the read is owed");
        assert_eq!(rereads.finish(false), Some(Duration::from_secs(1)));
        assert_eq!(
            rereads.finish(true),
            None,
            "the try again came after that end, so nothing more is owed"
        );
    }

    #[test]
    fn once_the_tries_run_out_an_end_told_during_the_last_reads_again_with_tries_of_its_own() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        for _ in 0..3 {
            assert!(rereads.finish(false).is_some());
        }
        assert!(!rereads.ask(), "an end during the last try");
        assert_eq!(rereads.finish(false), AT_ONCE);
        assert_eq!(
            rereads.finish(false),
            Some(Duration::from_secs(1)),
            "its own tries start over"
        );
    }

    #[test]
    fn a_reread_gives_up_only_on_its_last_try_with_none_owed() {
        let mut rereads = Rereads::default();
        assert!(rereads.ask());
        for _ in 0..3 {
            assert!(!rereads.gives_up(), "a try again is to come");
            assert!(rereads.finish(false).is_some());
        }
        assert!(rereads.gives_up(), "the last try");
        assert!(!rereads.ask(), "an end during the last try");
        assert!(!rereads.gives_up(), "the end owed reads again");
        assert_eq!(rereads.finish(false), AT_ONCE);
    }

    /// A `HistoryReads::reread_landed` that reads again after `seconds`.
    fn after(seconds: u64) -> Next {
        Next::After(Duration::from_secs(seconds))
    }

    #[test]
    fn the_newest_readings_answer_decides_what_the_page_shows() {
        let mut reads = HistoryReads::default();
        let refused = reads.start();
        assert_eq!(
            reads.landed(refused, Landed::Refused),
            PageStep::ShowRefusal
        );
        let lost = reads.start();
        assert_eq!(
            reads.landed(lost, Landed::Lost),
            PageStep::ShowUnreachable,
            "a fetch of the stream's round that gets no answer can't reach the daemon"
        );
        let read = reads.start();
        assert_eq!(reads.landed(read, Landed::Read), PageStep::ShowHistory);
    }

    // #117: the stream's fetch, out while a newer re-read is refused, gets no
    // answer; the refusal is the newer word on the history, and must not
    // hide behind the page's unreachable sentence.
    #[test]
    fn an_overtaken_fetch_leaves_the_page_as_it_is_whatever_it_got() {
        for got in [Landed::Lost, Landed::Read, Landed::Refused] {
            let mut reads = HistoryReads::default();
            let older = reads.start();
            assert!(reads.ask());
            let newer = reads.start();
            assert_eq!(
                reads.reread_landed(newer, Landed::Refused),
                (PageStep::ShowRefusal, after(1))
            );
            assert_eq!(reads.landed(older, got), PageStep::Keep, "{got:?}");
        }
    }

    // #117: a newer re-read that gets no answer says nothing of the history
    // or the daemon, so it overtakes nothing: the stream's fetch that gets
    // none after it still says the daemon can't be reached.
    #[test]
    fn a_fetch_with_no_answer_after_a_newer_reread_with_none_says_the_daemon_is_unreachable() {
        let mut reads = HistoryReads::default();
        let older = reads.start();
        assert!(reads.ask());
        let newer = reads.start();
        assert_eq!(
            reads.reread_landed(newer, Landed::Lost),
            (PageStep::Keep, after(1))
        );
        assert_eq!(reads.landed(older, Landed::Lost), PageStep::ShowUnreachable);
    }

    // Only a newer reading that has landed with the history or a refusal
    // overtakes an older one; one still out says nothing yet.
    #[test]
    fn an_older_answer_decides_while_the_newer_reading_is_still_out() {
        let mut reads = HistoryReads::default();
        let older = reads.start();
        assert!(reads.ask());
        let newer = reads.start();
        assert_eq!(reads.landed(older, Landed::Refused), PageStep::ShowRefusal);
        assert_eq!(
            reads.reread_landed(newer, Landed::Read),
            (PageStep::ShowHistory, Next::Stop)
        );
    }

    // A re-read is a refresh beside the stream: no answer to it leaves the
    // page's phase to the stream's round, while its history brings the
    // page back from the unreachable sentence.
    #[test]
    fn a_reread_that_gets_the_history_shows_it_after_the_daemon_could_not_be_reached() {
        let mut reads = HistoryReads::default();
        let lost = reads.start();
        assert_eq!(reads.landed(lost, Landed::Lost), PageStep::ShowUnreachable);
        assert!(reads.ask());
        let stamp = reads.start();
        assert_eq!(
            reads.reread_landed(stamp, Landed::Lost),
            (PageStep::Keep, after(1)),
            "no answer to a re-read says nothing new of the daemon"
        );
        let stamp = reads.start();
        assert_eq!(
            reads.reread_landed(stamp, Landed::Read),
            (PageStep::ShowHistory, Next::Stop)
        );
    }

    // #117: a re-read held back answers after the stream's reconnect was
    // refused; the history it read is older than that refusal.
    #[test]
    fn an_older_read_landing_after_a_newer_refusal_leaves_the_refusal_shown() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        let older = reads.start();
        let newer = reads.start();
        assert_eq!(reads.landed(newer, Landed::Refused), PageStep::ShowRefusal);
        assert_eq!(
            reads.reread_landed(older, Landed::Read),
            (PageStep::Keep, Next::Recheck(REFUSAL_RECHECK)),
            "the refusal stays, so the page reads again later"
        );
    }

    #[test]
    fn an_older_refusal_landing_after_a_newer_read_leaves_the_history_shown() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        let older = reads.start();
        let newer = reads.start();
        assert_eq!(reads.landed(newer, Landed::Read), PageStep::ShowHistory);
        assert_eq!(
            reads.reread_landed(older, Landed::Refused),
            (PageStep::Keep, Next::Stop),
            "an overtaken refusal counts as answered: the newer read has the history"
        );
    }

    #[test]
    fn a_refused_reread_is_tried_again_after_one_two_and_four_seconds_then_every_five() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        for next in [after(1), after(2), after(4), Next::Recheck(REFUSAL_RECHECK)] {
            let stamp = reads.start();
            assert_eq!(
                reads.reread_landed(stamp, Landed::Refused),
                (PageStep::ShowRefusal, next)
            );
        }
        assert_eq!(REFUSAL_RECHECK, Duration::from_secs(5));
        assert!(reads.recheck(), "the refusal is still shown");
        let stamp = reads.start();
        assert_eq!(
            reads.reread_landed(stamp, Landed::Refused),
            (PageStep::ShowRefusal, after(1)),
            "a recheck has tries of its own"
        );
    }

    #[test]
    fn a_reread_that_gets_the_history_clears_the_refusal_and_stops() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        let stamp = reads.start();
        assert_eq!(
            reads.reread_landed(stamp, Landed::Refused),
            (PageStep::ShowRefusal, after(1))
        );
        let stamp = reads.start();
        assert_eq!(
            reads.reread_landed(stamp, Landed::Read),
            (PageStep::ShowHistory, Next::Stop)
        );
    }

    #[test]
    fn a_reread_that_gets_no_answer_and_no_refusal_stops_once_its_tries_run_out() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        for next in [after(1), after(2), after(4), Next::Stop] {
            let stamp = reads.start();
            assert_eq!(
                reads.reread_landed(stamp, Landed::Lost),
                (PageStep::Keep, next)
            );
        }
    }

    #[test]
    fn a_recheck_stops_once_a_newer_read_has_cleared_the_refusal() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        for _ in 0..4 {
            let stamp = reads.start();
            reads.reread_landed(stamp, Landed::Refused);
        }
        let stamp = reads.start();
        assert_eq!(reads.landed(stamp, Landed::Read), PageStep::ShowHistory);
        assert!(!reads.recheck());
    }

    #[test]
    fn a_recheck_stops_when_another_reread_has_started_meanwhile() {
        let mut reads = HistoryReads::default();
        assert!(reads.ask());
        for _ in 0..4 {
            let stamp = reads.start();
            reads.reread_landed(stamp, Landed::Refused);
        }
        assert!(reads.ask(), "an end during the wait starts its own re-read");
        assert!(!reads.recheck(), "which carries on in the recheck's place");
    }

    /// The summary of the run `short`, `status`, queued at `queued_at`.
    fn queued_at(short: &str, status: &str, queued_at: &str) -> OperationSummaryDto {
        let mut summary = summary(short, status, status != "queued", false);
        summary.queued_at = queued_at.to_owned();
        summary
    }

    // A replayed event or an overlapping page can name one operation twice,
    // and the table keys its rows by operation: the state holds it once, as
    // the history first has it (#138).
    #[test]
    fn a_history_that_names_an_operation_twice_holds_it_once_as_first_named() {
        let state = OperationsState::from_history(
            vec![
                summary(FIRST, "running", true, false),
                summary(SECOND, "queued", false, false),
                summary(FIRST, "queued", false, false),
            ],
            None,
        );
        let ids: Vec<&str> = state
            .rows
            .iter()
            .map(|row| row.summary.id.as_str())
            .collect();
        assert_eq!(ids, [id(FIRST), id(SECOND)]);
        assert_eq!(state.rows[0].summary.status, "running");
    }

    #[test]
    fn a_merged_page_that_names_an_operation_twice_holds_it_once_with_its_live_update() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "queued", false, false)], None);
        state.apply(&UiEvent::OperationStarted {
            operation: id(FIRST),
            repository: Some("demo".to_owned()),
            started_at: "2026-11-09T10:00:02Z".to_owned(),
        });
        state.merge(page(
            vec![
                summary(FIRST, "queued", false, false),
                summary(SECOND, "queued", false, false),
                summary(FIRST, "queued", false, false),
            ],
            None,
        ));
        let ids: Vec<&str> = state
            .rows
            .iter()
            .map(|row| row.summary.id.as_str())
            .collect();
        assert_eq!(ids, [id(FIRST), id(SECOND)]);
        assert_eq!(
            state.rows[0].summary.status, "running",
            "the start heard live survives the page"
        );
        state.apply(&UiEvent::OperationProgress {
            operation: id(FIRST),
            step: None,
            unit: ProgressUnit::Count,
            current: 2,
            total: Some(5),
            at: None,
        });
        assert_eq!(state.rows.len(), 2);
        assert_eq!(
            state.rows[0]
                .progress
                .as_ref()
                .map(|progress| progress.current),
            Some(2)
        );
    }

    // Runs the page has not written yet come first, newest first by when
    // they were queued, as the time it is, not its text (#138).
    #[test]
    fn runs_the_page_lacks_come_newest_first_by_the_instant_they_were_queued() {
        const THIRD: &str = "000000000003";
        const FOURTH: &str = "000000000004";
        let mut state = OperationsState::from_history(
            vec![
                queued_at(FOURTH, "queued", "soon"),
                queued_at(FIRST, "running", "2026-11-10T21:00:00Z"),
                queued_at(SECOND, "running", "2026-11-10T21:00:00.5Z"),
                queued_at(THIRD, "queued", "2026-11-10T21:59:00+01:00"),
            ],
            None,
        );
        state.merge(page(Vec::new(), None));
        let ids: Vec<&str> = state
            .rows
            .iter()
            .map(|row| row.summary.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [id(SECOND), id(FIRST), id(THIRD), id(FOURTH)],
            "21:00:00.5 UTC, 21:00 UTC, 20:59 UTC, then a time that can't be read"
        );
    }

    /// `event`, numbered `seq` in the epoch `epoch`, as the daemon writes it.
    fn numbered(epoch: &str, seq: u64, event: UiEvent) -> SequencedEvent {
        SequencedEvent {
            epoch: epoch.to_owned(),
            seq,
            event,
        }
    }

    /// The frame of `event` on the events stream.
    fn frame(event: &SequencedEvent) -> String {
        serde_json::to_string(event).unwrap_or_else(|problem| panic!("a frame: {problem}"))
    }

    /// The start of the test operation `short`.
    fn started(short: &str) -> UiEvent {
        UiEvent::OperationStarted {
            operation: id(short),
            repository: None,
            started_at: "2026-11-09T10:00:01Z".to_owned(),
        }
    }

    /// The test operation `short` counted `current` of ten.
    fn counted(short: &str, current: u64) -> UiEvent {
        UiEvent::OperationProgress {
            operation: id(short),
            step: None,
            unit: ProgressUnit::Count,
            current,
            total: Some(10),
            at: None,
        }
    }

    /// The success of the test operation `short`.
    fn finished(short: &str) -> UiEvent {
        UiEvent::OperationSucceeded {
            operation: id(short),
            finished_at: "2026-11-09T10:05:00Z".to_owned(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn only_the_first_reading_of_the_history_is_the_persons() {
        let mut connection = Connection::default();
        assert!(connection.asks_for_the_person(), "the page opening");
        assert!(!connection.asks_for_the_person(), "a reconnect's");
        assert!(!connection.asks_for_the_person(), "and every one after");
    }

    #[test]
    fn the_first_history_builds_the_page_and_every_later_one_merges_into_it() {
        let mut connection = Connection::default();
        assert!(connection.builds());
        assert!(!connection.builds());
        assert!(!connection.builds());
    }

    #[test]
    fn the_wait_grows_until_a_stream_opens_and_starts_over_once_one_does() {
        let mut connection = Connection::default();
        assert_eq!(connection.wait(), Duration::from_secs(1));
        assert_eq!(connection.wait(), Duration::from_secs(2));
        connection.builds();
        assert_eq!(
            connection.wait(),
            Duration::from_secs(4),
            "a history read with no stream after it is a round that opened none"
        );
        connection.opened();
        assert_eq!(
            connection.wait(),
            Duration::from_secs(1),
            "a stream that opened, and dropped, starts the wait over"
        );
    }

    #[test]
    fn a_stream_resumes_after_the_last_position_the_page_read() {
        let mut connection = Connection::default();
        let base = "http://127.0.0.1:8080";
        assert_eq!(
            connection.events_url(base),
            "ws://127.0.0.1:8080/api/v1/events"
        );
        connection.heard(&frame(&numbered("e1", 7, started(FIRST))));
        assert_eq!(
            connection.events_url(base),
            "ws://127.0.0.1:8080/api/v1/events?after=e1.7"
        );
        let resync = EventStreamControl::Resync {
            reason: EventResyncReason::OtherEpoch,
            epoch: "e2".to_owned(),
            seq: 3,
        };
        connection.heard(&serde_json::to_string(&resync).unwrap_or_default());
        assert_eq!(
            connection.events_url(base),
            "ws://127.0.0.1:8080/api/v1/events?after=e2.3",
            "a resync says where the stream it starts stands"
        );
    }

    #[test]
    fn a_stream_that_resumes_after_no_position_has_the_history_read_once_it_opens() {
        let mut connection = Connection::default();
        assert!(
            connection.opened(),
            "the first stream can't replay what was told before it opened"
        );
        connection.heard(&frame(&numbered("e1", 1, started(FIRST))));
        assert!(
            !connection.opened(),
            "a stream that resumes after a position replays what followed it"
        );
    }

    #[test]
    fn a_resync_has_the_history_read_again() {
        let mut connection = Connection::default();
        let resync = EventStreamControl::Resync {
            reason: EventResyncReason::TooOld,
            epoch: "e1".to_owned(),
            seq: 300,
        };
        assert_eq!(
            connection.heard(&serde_json::to_string(&resync).unwrap_or_default()),
            Heard::Resync
        );
    }

    #[test]
    fn an_event_is_applied_and_an_end_has_the_history_read_again() {
        let mut connection = Connection::default();
        let start = numbered("e1", 1, started(FIRST));
        assert_eq!(
            connection.heard(&frame(&start)),
            Heard::Event {
                event: start,
                reread: false
            }
        );
        let end = numbered("e1", 2, finished(FIRST));
        assert_eq!(
            connection.heard(&frame(&end)),
            Heard::Event {
                event: end,
                reread: true
            },
            "the end carries no result: the history has it"
        );
    }

    #[test]
    fn a_frame_the_page_does_not_know_changes_nothing() {
        let mut connection = Connection::default();
        connection.heard(&frame(&numbered("e1", 4, started(FIRST))));
        let unnumbered = serde_json::to_string(&finished(FIRST)).unwrap_or_default();
        for unknown in ["{}", "not json", unnumbered.as_str()] {
            assert_eq!(connection.heard(unknown), Heard::Nothing, "{unknown}");
        }
        assert_eq!(
            connection.events_url("https://demo.example"),
            "wss://demo.example/api/v1/events?after=e1.4",
            "the position stays the last one the page read"
        );
    }

    /// The count of the running test operation `short`'s bar.
    fn count(state: &OperationsState, short: &str) -> Option<u64> {
        state
            .row(&id(short))
            .and_then(|row| row.progress)
            .map(|progress| progress.current)
    }

    #[test]
    fn a_numbered_event_at_or_before_the_last_a_row_merged_is_not_applied() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 3)));
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 1)));
        state.apply_sequenced(&numbered("e1", 4, counted(FIRST, 2)));
        assert_eq!(
            count(&state, FIRST),
            Some(3),
            "a replayed event is old news"
        );
        state.apply_sequenced(&numbered("e1", 6, counted(FIRST, 4)));
        assert_eq!(count(&state, FIRST), Some(4), "a newer one is not");
    }

    #[test]
    fn an_event_of_another_daemon_start_is_applied_whatever_its_number() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 3)));
        state.apply_sequenced(&numbered("e2", 1, counted(FIRST, 4)));
        assert_eq!(count(&state, FIRST), Some(4));
    }

    #[test]
    fn an_event_for_an_operation_the_page_lacks_leaves_no_position() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        let start = numbered("e1", 5, started(SECOND));
        state.apply_sequenced(&start);
        state.merge(page(
            vec![
                summary(SECOND, "queued", false, false),
                summary(FIRST, "running", true, false),
            ],
            None,
        ));
        state.apply_sequenced(&start);
        assert_eq!(
            state
                .row(&id(SECOND))
                .map(|row| row.summary.status.as_str()),
            Some("running"),
            "the start the page heard before it held the row still moves it"
        );
    }

    #[test]
    fn a_merge_forgets_the_position_of_every_row_it_drops() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 3)));
        state.apply_sequenced(&numbered("e1", 6, finished(FIRST)));
        state.merge(page(Vec::new(), None));
        assert!(
            state.row(&id(FIRST)).is_none(),
            "an end the page lacks goes"
        );
        assert!(
            state.event_positions.is_empty(),
            "and so does its position, or the positions would grow with the history"
        );
    }

    #[test]
    fn a_merge_keeps_the_position_of_every_row_it_keeps() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 3)));
        state.merge(page(vec![summary(FIRST, "running", true, false)], None));
        let merged = state.clone();
        // A stream that tells the fifth event again, with another count.
        state.apply_sequenced(&numbered("e1", 5, counted(FIRST, 4)));
        assert_eq!(
            state, merged,
            "a repeated frame changes nothing after a merge"
        );
    }

    /// The live event that a queued run left the history.
    fn removed(short: &str) -> UiEvent {
        UiEvent::OperationRemoved {
            operation: id(short),
        }
    }

    #[test]
    fn a_removed_run_leaves_the_page_and_a_read_from_before_brings_it_not_back() {
        let history = || {
            vec![
                summary(SECOND, "queued", false, false),
                summary(FIRST, "running", true, false),
            ]
        };
        let mut state = OperationsState::from_history(history(), None);
        state.apply_sequenced(&numbered("e1", 5, removed(SECOND)));
        assert!(
            state.row(&id(SECOND)).is_none(),
            "the queued row goes with the news"
        );
        // A read that was out before the removal still names the row.
        state.merge(page(history(), None));
        assert!(
            state.row(&id(SECOND)).is_none(),
            "a read from before the removal doesn't bring it back"
        );
        assert!(state.row(&id(FIRST)).is_some(), "and keeps every other row");
    }

    #[test]
    fn a_run_removed_before_the_page_held_it_stays_out_of_a_read_from_before() {
        let mut state =
            OperationsState::from_history(vec![summary(FIRST, "running", true, false)], None);
        state.apply_sequenced(&numbered("e1", 5, removed(SECOND)));
        state.merge(page(
            vec![
                summary(SECOND, "queued", false, false),
                summary(FIRST, "running", true, false),
            ],
            None,
        ));
        assert!(state.row(&id(SECOND)).is_none());
    }
}

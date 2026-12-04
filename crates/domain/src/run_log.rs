//! A run's log (technical design §3.1, §9 `op_logs`; §16, decision 204,
//! points 1 to 3): the lines an operation writes to the daemon log while it
//! runs, kept for that operation on its machine, masked as the daemon log
//! masks them (I4), numbered within the run from 1, and read a page at a
//! time, newest first, as the recent log is read
//! ([`daemon_log::read`]).
//!
//! How much is kept is bounded three ways: [`MAX_LINES`] a run, the newest
//! replacing the oldest, with a count of the lines let go; [`KEPT_FOR`]
//! after the run ends ([`ended`]); and [`MAX_BYTES`] of lines in all, each
//! counted with its row ([`line_bytes`]), the oldest runs' lines let go
//! first. Lines the daemon's logger couldn't hand over while the log was
//! busy are lost: counted apart, never numbered.

use jiff::{SignedDuration, Timestamp};

use crate::OperationId;
use crate::daemon_log::{self, LogFilter, LogLine, ReadCut};

/// The most lines a run keeps: past them, the newest replace the oldest.
pub const MAX_LINES: u64 = 5_000;

/// How long a run's lines are kept after the run ends.
pub const KEPT_FOR: SignedDuration = SignedDuration::from_hours(30 * 24);

/// The most bytes every run's log keeps in all, each line counted by
/// [`line_bytes`]: past them, the oldest runs' lines go first. One run is
/// never more than [`MAX_LINES`] lines of at most a line's caps, about
/// 21 MB, so the newest run's lines always fit.
pub const MAX_BYTES: u64 = 50_000_000;

/// What each kept line costs the store beyond its text: its row holds the
/// run's ID (36 bytes) twice, in the table and in its primary key's index,
/// its number, time and level, and SQLite's record and cell headers, a
/// little over 100 bytes in all. Counted with the text, so a run that
/// floods empty or short lines can't grow the store past [`MAX_BYTES`].
pub const LINE_ROW_BYTES: u64 = 128;

/// The bytes a kept line counts for against [`MAX_BYTES`]: its text, the
/// source's and the message's bytes, and [`LINE_ROW_BYTES`].
pub fn line_bytes(line: &LogLine) -> u64 {
    row_bytes(u64::try_from(line.weight()).unwrap_or(u64::MAX))
}

/// The bytes a kept line whose text is `text` bytes counts for against
/// [`MAX_BYTES`], as [`line_bytes`] counts them.
pub fn row_bytes(text: u64) -> u64 {
    text.saturating_add(LINE_ROW_BYTES)
}

/// The most lines one page of a run's log holds.
pub const PAGE_LINES: usize = 100;

/// One run's lines handed to its log at once, in the order written, and
/// `lost`, how many more it wrote after them that the daemon's logger let go
/// while the log was busy: counted, never numbered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunLines {
    pub operation: OperationId,
    pub lines: Vec<LogLine>,
    pub lost: u64,
}

/// What a run's log counts: `written`, the lines it numbered, from 1 in the
/// order written; `let_go`, how many of them the caps let go, the oldest
/// first; and `lost`, the lines lost while the log was busy, which were
/// never numbered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunCounts {
    pub written: u64,
    pub let_go: u64,
    pub lost: u64,
}

/// One page of a run's log: its lines, newest first, each numbered within
/// the run; `next`, the number to read the older lines below, when there are
/// any; and the run's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunLogPage {
    pub lines: Vec<LogLine>,
    pub next: Option<u64>,
    pub let_go: u64,
    pub lost: u64,
    pub written: u64,
}

impl RunLogPage {
    /// Whether every line the run numbered was let go: it numbered some,
    /// and the log keeps none of them.
    pub fn gone(&self) -> bool {
        self.written > 0 && self.let_go >= self.written
    }
}

/// The page of a run's log below `before`, when given, from `newest_first`,
/// the run's kept lines numbered below it, newest first: at most
/// [`PAGE_LINES`] of them within the recent log's read cap
/// ([`daemon_log::READ_MAX_BYTES`]), the number to read the next page below
/// when more are left, and the run's `counts`.
pub fn page<'a>(
    newest_first: impl IntoIterator<Item = &'a LogLine>,
    before: Option<u64>,
    counts: RunCounts,
) -> RunLogPage {
    let read = daemon_log::read(newest_first, &LogFilter::default(), before, PAGE_LINES);
    let next = match read.cut {
        Some(ReadCut::Lines | ReadCut::Bytes) => read.lines.last().map(|line| line.number()),
        None => None,
    };
    RunLogPage {
        lines: read.lines.into_iter().cloned().collect(),
        next,
        let_go: counts.let_go,
        lost: counts.lost,
        written: counts.written,
    }
}

/// The number of the oldest line a run that has written `written` lines
/// keeps under [`MAX_LINES`]: every line numbered below it is let go.
pub fn oldest_kept(written: u64) -> u64 {
    written.saturating_sub(MAX_LINES).saturating_add(1)
}

/// When a run's [`KEPT_FOR`] begins: when it ended (`finished_at`); for a
/// run that ended with no finish time, as recovery ends one the daemon's
/// crash cut off, when it wrote its newest line kept (`newest`), or when it
/// started (`started_at`) if it keeps none. A run still queued or running
/// (`finished` false) has no end yet.
pub fn ended(
    finished: bool,
    finished_at: Option<Timestamp>,
    newest: Option<Timestamp>,
    started_at: Option<Timestamp>,
) -> Option<Timestamp> {
    if finished {
        finished_at.or(newest).or(started_at)
    } else {
        None
    }
}

/// Whether the lines of a run that ended at `ended` are let go at `now`:
/// more than [`KEPT_FOR`] has passed since.
pub fn expired(ended: Timestamp, now: Timestamp) -> bool {
    now.duration_since(ended) > KEPT_FOR
}

#[cfg(test)]
mod tests;

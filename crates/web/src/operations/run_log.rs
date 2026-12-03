//! What an operation's page says of its run's log beside the lines it shows
//! (§16, decision 204, point 3): that every line of the run is gone, how
//! many of its oldest lines were let go, how many it lost while the log was
//! busy, or that it wrote none; and when each line it shows was written.
//! Which ones, and in which words, are decided here, on the host;
//! `operation_page.rs` renders them, once it has read the log.

use api::IanaZone;
use l10n::Localizer;

/// What the Log section says of the run's lines, beside those it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogNote {
    /// The run numbered lines and keeps none: 30 days after it ended, or the
    /// oldest runs' first once the logs of all runs pass 50 MB.
    Gone,
    /// The run let go of this many of its oldest lines, to keep within
    /// 5,000 lines a run.
    LetGo(u64),
    /// The run wrote this many more lines that were lost while the log was
    /// busy: never numbered, never kept.
    Lost(u64),
    /// The run wrote no line.
    NoLines,
}

/// What the section says of a run that numbered `written` lines, let go of
/// `let_go` of them and lost `lost` more: nothing when it keeps every line
/// it wrote.
pub(crate) fn notes(_written: u64, _let_go: u64, _lost: u64) -> Vec<LogNote> {
    todo!()
}

/// When a line of the run's log was written, its `at` as the daemon gave
/// it, written as the page's locale writes an instant in the viewer's
/// `zone`, as the operation's queued time is: the wire's own text stays
/// the `datetime` of the line's `<time>`.
pub(crate) fn written_at(_localizer: &Localizer, _at: &str, _zone: Option<&IanaZone>) -> String {
    todo!()
}

#[cfg(test)]
mod tests;

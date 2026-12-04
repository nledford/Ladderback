//! What a machine's page on the hub decides of a run's Log disclosure
//! (§16, decision 204, point 7): which runs have one, where it reads a
//! page from, what its panel is named on the page, and whether a reading
//! that brought no page is worth asking again. Decided here, on the host;
//! `machine_page/run_log.rs` renders it, with the lines table of the
//! operation's own page.

use api::{ErrorCode, LogLineDto, MachineOperationDto, MachineOutcomeDto};

/// Whether the run `row` has a Log disclosure: one that failed, or ended
/// with warnings. A running run, or one that ended clean, has none.
pub(crate) fn has_log(row: &MachineOperationDto) -> bool {
    todo!()
}

/// The hub's address of a page of the run `operation`'s log on the
/// machine `machine`: its newest lines, or those below the line numbered
/// `before`. Each ID is written as a path's segment.
pub(crate) fn log_url(base: &str, machine: &str, operation: &str, before: Option<u64>) -> String {
    todo!()
}

/// `text` with each character a path's segment can't hold as it is
/// percent-encoded, as `encodeURIComponent` writes it.
fn segment(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            written.push(char::from(byte));
        } else {
            written.push_str(&format!("%{byte:02X}"));
        }
    }
    written
}

/// The `id` of the panel the run `operation`'s disclosure shows, unique on
/// the page, which its button controls.
pub(crate) fn panel_id(operation: &str) -> String {
    todo!()
}

/// The `id` of the heading of the operations' table, which takes focus
/// back from the section when the run it shows has left the table.
pub(crate) const OPERATIONS_HEADING_ID: &str = "machine-operations-heading";

/// The `id` of the run `operation`'s Log button, unique on the page.
pub(crate) fn button_id(_operation: &str) -> String {
    todo!()
}

/// When the run a section shows happened, as its heading names it: when it
/// ended, or when it started if its end isn't known, each as the machine
/// reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RunTime {
    Ended(String),
    Started(String),
    Unknown,
}

/// The run whose log the section shows: its operation's ID, which keys
/// it, and when it happened, as it was when its Log was pressed. It stays
/// as the table is read again, and after the run leaves the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenLog {
    pub(crate) operation: String,
    pub(crate) when: RunTime,
}

/// The section after the Log button of the run `row` is pressed while
/// `open` shows: closed when it showed that run, and that run's in place
/// of any other's, one log at a time.
pub(crate) fn press(_open: Option<&OpenLog>, _row: &MachineOperationDto) -> Option<OpenLog> {
    todo!()
}

/// Whether the section shows the log of the run `operation`, as its Log
/// button's `aria-expanded` says.
pub(crate) fn expanded(_open: Option<&OpenLog>, _operation: &str) -> bool {
    todo!()
}

/// The `id` that takes focus as the section of the run `operation` closes
/// with "Back to the run": that run's Log button while `rows` shows it with
/// one, or else the operations' heading.
pub(crate) fn back_to(_operation: &str, _rows: &[MachineOperationDto]) -> String {
    todo!()
}

/// How a reading came back without a page: refused by the hub with its
/// code, or with no answer from the hub at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoPage {
    Refused(ErrorCode),
    Unreachable,
}

/// Whether a reading that came back as `no_page` may bring a page when
/// asked again soon: the hub didn't answer, or the machine didn't answer
/// in time, or was busy with other reads. One that is offline, runs a
/// release that sends no log, or turned its hub's commands off, won't
/// until that changes.
pub(crate) fn worth_again(no_page: NoPage) -> bool {
    todo!()
}

/// The disclosure's reading: whether one is on its way, and which page the
/// last one asked for, the one Try again reads again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    in_flight: bool,
    asked: Option<u64>,
}

impl Reading {
    /// Starts reading the page below `before` (the newest when `None`),
    /// unless a reading is already on its way: one at a time, so a page
    /// can't land under one it was meant to replace.
    pub(crate) fn begin(&mut self, before: Option<u64>) -> bool {
        todo!()
    }

    /// The reading on its way came back, with a page or without one.
    pub(crate) fn end(&mut self) {
        todo!()
    }

    /// Whether a reading is on its way.
    pub(crate) fn in_flight(self) -> bool {
        todo!()
    }

    /// The page Try again reads: the one the last reading asked for, so an
    /// older page that failed is read again, not the newest.
    pub(crate) fn again(self) -> Option<u64> {
        todo!()
    }
}

/// Joins the page `page`, read below `before`, to the lines `shown`: the
/// newest page replaces them, an older one goes under them. Gives how many
/// lines it brought.
pub(crate) fn join(shown: &mut Vec<LogLineDto>, before: Option<u64>, page: Vec<LogLineDto>) -> u64 {
    todo!()
}

/// Whether a reading of the page below `before` that brought no page lets
/// go of the lines shown: a refused newest page, on opening again, says
/// nothing of lines read earlier, which may be gone since. A refused older
/// page keeps the lines above it.
pub(crate) fn refusal_clears(before: Option<u64>) -> bool {
    todo!()
}

#[cfg(test)]
mod tests;

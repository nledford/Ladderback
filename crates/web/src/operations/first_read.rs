//! When an operation's page sends a first read again on its own, one that
//! reached no daemon: of the operation, or of the first page of its run's
//! log (§16, decision 204, point 3). The page reads it again each time its
//! events stream opens, as the pages that listen to it do; but an opening
//! that came while the read was still out found nothing to read again, so
//! the read's own failure acts on that opening, once. Decided here, on the
//! host; `operation_page.rs` sends the reads.

/// A first read, as the page sent it: after how many openings of its events
/// stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstRead {
    openings: u64,
}

impl FirstRead {
    /// A read sent once the events stream had opened `openings` times.
    pub(crate) fn sent(openings: u64) -> Self {
        Self { openings }
    }

    /// Whether the read, which reached no daemon, is sent again at once, the
    /// events stream having now opened `openings` times: once when it opened
    /// while the read was out, since the daemon answered that opening; never
    /// when it did not, so a daemon that stays away is not asked in a loop,
    /// and the stream's next opening asks again.
    pub(crate) fn again(self, openings: u64) -> bool {
        self.openings != openings
    }
}

/// Whether a log read is sent again immediately after its answer. Only a
/// failed first page can consume an opening that came while it was out;
/// failures of older pages remain the reader's to retry.
pub(crate) fn retry_log(
    sent: FirstRead,
    before: Option<u64>,
    answered: bool,
    openings: impl FnOnce() -> u64,
) -> bool {
    !answered && before.is_none() && sent.again(openings())
}

/// Whether a stream opening asks for the first log page again. Once any
/// page has been read, an unreachable older page remains the reader's to
/// retry. The effect's initial observation is not an opening.
pub(crate) fn reopen_log(
    seen: bool,
    read_once: impl FnOnce() -> bool,
    unreachable: impl FnOnce() -> bool,
) -> bool {
    seen && !read_once() && unreachable()
}

#[cfg(test)]
mod tests;

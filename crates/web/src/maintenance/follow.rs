//! The wait for a run to end (technical design §4.4): how often its status
//! is read, how long a silent daemon is waited for, and what the wait came
//! to.

use std::time::Duration;

use api::OperationDetailDto;

use super::end::{End, Findings};
use super::request::Kind;
use crate::backend::{ended, reconnect_backoff};

/// How long to wait before reading a running operation's status again,
/// after its `reads`-th read, counting from 1: a quarter of a second at
/// first, so a run that ends in a moment is told at once, then every second,
/// then every five, so a prune that takes an hour costs the daemon a few
/// hundred reads and not thousands.
pub(crate) fn poll_delay(reads: u32) -> Duration {
    if reads <= QUARTER_SECOND_READS {
        Duration::from_millis(250)
    } else if reads <= SECOND_READS {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(5)
    }
}

/// The last read a quarter of a second follows, and the last read a second
/// follows.
const QUARTER_SECOND_READS: u32 = 20;
const SECOND_READS: u32 = 80;

/// How many reads of a run's status may fail one after the other before the
/// wait gives up: with the back-off between them (1, 2, 4, 8, 16 and 30
/// seconds), a minute of a daemon that does not answer.
const MAX_MISSES: u32 = 7;

/// What the wait for an operation does after a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beat<'a> {
    /// Read again after this long.
    Again(Duration),
    /// The operation is over, as this read of it says.
    Ended(&'a OperationDetailDto),
    /// The daemon has not answered for too long to say how the run went.
    GaveUp,
}

/// The pace of the wait for one operation to end, whatever it runs: it
/// counts the reads and the misses, and says after each what comes next. A
/// maintenance run's wait and a restore's keep the same one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pace {
    reads: u32,
    misses: u32,
}

impl Pace {
    /// What comes after a read of the operation: `None` is a read that got
    /// no answer.
    pub(crate) fn after<'a>(&mut self, read: Option<&'a OperationDetailDto>) -> Beat<'a> {
        match read {
            Some(detail) if ended(&detail.operation.status) => Beat::Ended(detail),
            Some(_) => {
                self.misses = 0;
                self.reads = self.reads.saturating_add(1);
                Beat::Again(poll_delay(self.reads))
            }
            None => {
                self.misses = self.misses.saturating_add(1);
                if self.misses >= MAX_MISSES {
                    Beat::GaveUp
                } else {
                    Beat::Again(reconnect_backoff(self.misses))
                }
            }
        }
    }
}

/// What the wait for an operation came to, whatever it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Awaited {
    /// The operation ended, as its last read says.
    Ended(Box<OperationDetailDto>),
    /// The daemon stayed silent for too long to go on waiting.
    GaveUp,
    /// The page that waited is gone.
    Gone,
}

/// What the wait for a run came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Watched {
    /// The run ended, how, and what the page lists of what it found.
    Ended(End, Findings),
    /// The daemon stayed silent for too long to go on waiting.
    GaveUp,
    /// The page that waited is gone.
    Gone,
}

impl Watched {
    /// What the wait for a `kind` run came to.
    pub(crate) fn of(kind: Kind, awaited: Awaited) -> Watched {
        match awaited {
            Awaited::Ended(detail) => {
                Watched::Ended(End::read(kind, &detail.operation), Findings::of(&detail))
            }
            Awaited::GaveUp => Watched::GaveUp,
            Awaited::Gone => Watched::Gone,
        }
    }
}

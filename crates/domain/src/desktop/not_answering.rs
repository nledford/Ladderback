//! When the daemon doesn't answer the tray (decision 242, "When the daemon
//! can't serve it"): why, told apart by who holds the data folder's lock
//! and since when, and how long the tray waits before it tries again.

use crate::{SignedDuration, Timestamp};

use super::builds::Older;

/// How long after the installed service's process took the data folder's
/// lock it reads as starting: the lock is taken before the store, recovery
/// and the listeners. Held longer, it reads as running but not answering on
/// this machine.
pub const STARTING_FOR: SignedDuration = SignedDuration::from_mins(1);

/// How far ahead of this machine's clock a lock file's time may be and
/// still read as a start: two clocks a moment apart, never a time hours
/// ahead, which would read as starting for as long.
pub const LOCK_TIME_AHEAD: SignedDuration = SignedDuration::from_secs(5);

/// How often, at most, the tray reads the data folder's lock: reading it
/// takes the lock for a moment, which a daemon starting then is refused.
pub const LOCK_READ_EVERY: SignedDuration = SignedDuration::from_mins(1);

/// How long the tray waits before its first try to reach the daemon again,
/// after the events stream dropped or a try failed.
pub const FIRST_RECONNECT: SignedDuration = SignedDuration::from_secs(1);

/// The longest the tray waits between tries to reach the daemon.
pub const LONGEST_RECONNECT: SignedDuration = SignedDuration::from_secs(30);

/// How long an events stream lives, when it tells of nothing, before it
/// counts as one that held, so the backoff starts over after it: a daemon
/// that drops each stream at once is tried ever more slowly, up to
/// [`LONGEST_RECONNECT`], not every second.
pub const STREAM_HELD: SignedDuration = SignedDuration::from_mins(1);

/// A process, by the ID the operating system gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessId(u32);

impl ProcessId {
    pub const fn new(id: u32) -> Self {
        Self(id)
    }
}

/// Who holds the data folder's lock (§9), as the lock file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockHolder {
    /// No process holds it: no Ladderback program uses the data folder.
    Free,
    /// A process holds it: the one the lock file names, when it names one,
    /// since the lock file's time, when it can be read.
    Held {
        process: Option<ProcessId>,
        since: Option<Timestamp>,
    },
    /// The lock file couldn't be read, so who holds it can't be told.
    Unreadable,
}

/// Why the tray can't read Ladderback: a state, never an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CantRead {
    /// Ladderback is stopped: nothing holds the data folder.
    Stopped,
    /// The installed service's process took the data folder `since`, under
    /// [`STARTING_FOR`] ago, or up to [`LOCK_TIME_AHEAD`] ahead of now.
    Starting { since: Timestamp },
    /// The installed service's process holds the data folder, and is
    /// running but doesn't answer on this machine: it has no local socket,
    /// whose refusal Settings shows, or it serves one this build can't
    /// reach. `since` is when it took the data folder, when that can be
    /// read.
    RunningButNotAnswering { since: Option<Timestamp> },
    /// Another Ladderback program holds the data folder (a `serve` run by
    /// hand, `set-password`, an upgrade), by its process when the lock
    /// file names it.
    HeldByAnotherProgram {
        process: Option<ProcessId>,
        since: Option<Timestamp>,
    },
    /// Ladderback doesn't answer, and who holds the data folder can't be
    /// read.
    LockUnreadable,
    /// Ladderback answered, but its answer failed or couldn't be read: an
    /// error of its own, a read cut off after it connected, or an answer
    /// this build can't parse.
    AnswerUnreadable,
    /// Ladderback's Settings give this machine's programs no access to
    /// Backups.
    NoAccess,
    /// The daemon is a build the tray doesn't read.
    DifferentBuild { older: Older },
}

impl CantRead {
    /// Why a daemon that doesn't answer doesn't, at `now`: from who holds
    /// the data folder's lock, and the process of the installed service,
    /// when one is installed and runs.
    pub fn of(holder: LockHolder, service: Option<ProcessId>, now: Timestamp) -> Self {
        match holder {
            LockHolder::Free => Self::Stopped,
            LockHolder::Unreadable => Self::LockUnreadable,
            LockHolder::Held {
                process: Some(process),
                since,
            } if service == Some(process) => match since {
                Some(since)
                    if (-LOCK_TIME_AHEAD..STARTING_FOR).contains(&since.duration_until(now)) =>
                {
                    Self::Starting { since }
                }
                since => Self::RunningButNotAnswering { since },
            },
            LockHolder::Held { process, since } => Self::HeldByAnotherProgram { process, since },
        }
    }

    /// When this reading next changes on its own: a start reads as running
    /// but not answering on this machine [`STARTING_FOR`] after it took the
    /// lock.
    pub fn review_at(&self) -> Option<Timestamp> {
        match self {
            Self::Starting { since } => since.checked_add(STARTING_FOR).ok(),
            Self::Stopped
            | Self::RunningButNotAnswering { .. }
            | Self::HeldByAnotherProgram { .. }
            | Self::LockUnreadable
            | Self::AnswerUnreadable
            | Self::NoAccess
            | Self::DifferentBuild { .. } => None,
        }
    }
}

/// How long to wait before the next try to reach the daemon, after a wait
/// of `previous` (none after a stream that held, [`STREAM_HELD`]): [`FIRST_RECONNECT`],
/// doubled each time up to [`LONGEST_RECONNECT`].
pub fn reconnect_after(previous: Option<SignedDuration>) -> SignedDuration {
    previous.map_or(FIRST_RECONNECT, |previous| {
        previous
            .checked_mul(2)
            .map_or(LONGEST_RECONNECT, |doubled| doubled.min(LONGEST_RECONNECT))
    })
}

#[cfg(test)]
mod tests;

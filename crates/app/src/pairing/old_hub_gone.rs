//! `ladderback old-hub-gone` (technical design §7.3, I1; §16, decision
//! 213; #2078): the person says, at the machine's terminal, that the hub it
//! left is gone, which ends the hold after leaving at once. It runs under
//! the connection attempt's lock, from its read of the pin to the end of
//! the hold, so no pairing pins a hub meanwhile, and it ends only the hold
//! the person was shown.

use domain::Timestamp;
use domain::fleet::PublicKey;
use domain::maintenance::{HoldEnding, OldHubGone};

use super::AgentPairing;
use crate::ports::{Attempt, IdentityError, StoreError};

/// What the machine holds after leaving, as `old-hub-gone` finds it.
#[derive(Debug)]
pub enum HoldToEnd {
    /// A hold runs, or one can't be read: the person may end it.
    Running(RunningHold),
    /// The machine never left a hub: nothing holds it.
    NotHeld,
    /// The hold ran out at `until`.
    RanOut { until: Timestamp },
    /// The person said so already: this is the statement kept.
    Already(OldHubGone),
}

/// A hold the person may end, with the connection attempt's lock, held
/// until it is ended or dropped, so no pairing pins a hub meanwhile.
#[derive(Debug)]
pub struct RunningHold {
    ending: HoldEnding,
    attempt: Attempt,
}

impl RunningHold {
    /// The hold to end, as read.
    pub const fn ending(&self) -> &HoldEnding {
        &self.ending
    }
}

/// Why `old-hub-gone` ended nothing. Nothing changed in each case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OldHubGoneRefused {
    /// Another connection attempt runs, or the key files can't give one.
    Identity(IdentityError),
    /// The machine still pins the hub its hold names: `unpair` didn't
    /// finish, and runs again first.
    StillPaired { hub: PublicKey },
    /// The machine's pin of a hub can't be read, so it can't tell whether
    /// it still pins the hub its hold names.
    PinUnreadable(IdentityError),
    /// The statement kept can't be read.
    StatementUnreadable(StoreError),
    /// The hold ran out at `until` while the person was asked.
    RanOut { until: Timestamp },
    /// The hold kept is no longer the one shown.
    NotKept,
    /// The hold couldn't be ended.
    Store(StoreError),
}

impl AgentPairing {
    /// The hold after leaving `old-hub-gone` may end, read under the
    /// connection attempt's lock: the pin first, then the hold, then the
    /// statement, as `unpair` keeps the hold before it forgets the pin.
    pub async fn hold_to_end(&self) -> Result<HoldToEnd, OldHubGoneRefused> {
        todo!()
    }

    /// Ends `running`, as its person says the hub the machine left is
    /// gone, and keeps the statement of it in the same step.
    pub async fn end_hold(&self, running: RunningHold) -> Result<OldHubGone, OldHubGoneRefused> {
        let _ = running;
        todo!()
    }
}

#[cfg(test)]
mod tests;

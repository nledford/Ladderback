//! `ladderback old-hub-gone` (technical design §7.3, I1; §16, decision
//! 213; #2078): the person says, at the machine's terminal, that the hub it
//! left is gone, which ends the hold after leaving at once. It runs under
//! the connection attempt's lock, from its read of the pin to the end of
//! the hold, so no pairing pins a hub meanwhile, and it ends only the hold
//! the person was shown.

use domain::Timestamp;
use domain::fleet::{HubPin, PublicKey};
use domain::maintenance::{HoldAfterLeaving, HoldEnding, OldHubGone};

use super::AgentPairing;
use crate::ports::{Attempt, HoldEnded, IdentityError, StoreError};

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
    /// The machine still pins `hub`, a hub its hold covers: the one it
    /// names, or, for a hold naming none, one paired with before it began.
    /// `unpair` didn't finish, and runs again first.
    StillPaired { hub: PublicKey },
    /// The hold kept can't be read, and the machine pins `hub`, which may
    /// be the hub it left: `unpair` replaces the hold first.
    PairedHoldUnreadable { hub: PublicKey },
    /// The machine's pin of a hub can't be read, so it can't tell whether
    /// it still pins the hub its hold names.
    PinUnreadable(IdentityError),
    /// The statement kept can't be read.
    StatementUnreadable(StoreError),
    /// The hold ran out at `until` while the person was asked.
    RanOut { until: Timestamp },
    /// The hold kept is no longer the one shown.
    NotKept,
    /// The hold couldn't be read, as the store failed for now, or
    /// couldn't be ended.
    Store(StoreError),
}

impl AgentPairing {
    /// The hold after leaving `old-hub-gone` may end, read under the
    /// connection attempt's lock: the pin first, then the hold, then the
    /// statement, as `unpair` keeps the hold before it forgets the pin.
    pub async fn hold_to_end(&self) -> Result<HoldToEnd, OldHubGoneRefused> {
        let attempt = self
            .identity
            .begin_attempt()
            .await
            .map_err(OldHubGoneRefused::Identity)?;
        let pin = self
            .identity
            .pin()
            .await
            .map_err(OldHubGoneRefused::PinUnreadable)?;
        let now = self.clock.now();
        let hold = self.leases.hold_after_leaving().await;
        let statement = self
            .leases
            .old_hub_gone()
            .await
            .map_err(OldHubGoneRefused::StatementUnreadable)?;
        let hold = match hold {
            Ok(Some(hold)) => hold,
            Ok(None) => {
                return Ok(statement.map_or(HoldToEnd::NotHeld, HoldToEnd::Already));
            }
            // Only a damaged row is a hold that can't be read: one the
            // store couldn't reach now is read again, by running the
            // command again.
            Err(StoreError::Corrupt { .. }) => {
                // Which hub it names is unknown, so any pin may be of the
                // hub left: `unpair` replaces the hold first (#2078).
                if let Some(pin) = pin {
                    return Err(OldHubGoneRefused::PairedHoldUnreadable { hub: pin.hub_key });
                }
                return Ok(HoldToEnd::Running(RunningHold {
                    ending: HoldEnding::Unreadable,
                    attempt,
                }));
            }
            Err(error) => return Err(OldHubGoneRefused::Store(error)),
        };
        if let Some(pin) = pin
            && pinned_when_left(&hold, &pin)
        {
            return Err(OldHubGoneRefused::StillPaired { hub: pin.hub_key });
        }
        if hold.holds(now).is_none() {
            return Ok(HoldToEnd::RanOut { until: hold.until });
        }
        Ok(HoldToEnd::Running(RunningHold {
            ending: HoldEnding::Kept(hold),
            attempt,
        }))
    }

    /// Ends `running`, as its person says the hub the machine left is
    /// gone, and keeps the statement of it in the same step.
    pub async fn end_hold(&self, running: RunningHold) -> Result<OldHubGone, OldHubGoneRefused> {
        let RunningHold { ending, attempt } = running;
        let now = self.clock.now();
        if let HoldEnding::Kept(hold) = &ending
            && hold.holds(now).is_none()
        {
            return Err(OldHubGoneRefused::RanOut { until: hold.until });
        }
        let ended = self
            .leases
            .end_hold(&ending, now)
            .await
            .map_err(OldHubGoneRefused::Store)?;
        // The lock is let go only once the hold is ended, so no pairing
        // pinned a hub meanwhile.
        drop(attempt);
        match ended {
            HoldEnded::Ended(statement) => Ok(statement),
            HoldEnded::NotKept => Err(OldHubGoneRefused::NotKept),
        }
    }
}

/// Whether `pin` is of a hub `hold` covers, so the machine didn't finish
/// leaving it: the hub the hold names, or, for a hold naming none, a hub
/// paired with no later than it began. One paired with after is a later
/// hub (#2078).
fn pinned_when_left(hold: &HoldAfterLeaving, pin: &HubPin) -> bool {
    match hold.hub {
        Some(hub) => pin.hub_key == hub,
        None => pin.paired_at.is_none_or(|paired| paired <= hold.left_at),
    }
}

#[cfg(test)]
mod tests;

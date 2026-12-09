//! The hold after leaving a hub (technical design §7.3, I1; §16, decision
//! 213): a machine that leaves its hub with `ladderback unpair` maintains
//! nothing, on any repository, until every lease that hub could have
//! granted anyone has run out, an hour past its expiry included. The hub
//! grants nothing after the machine left it, if it is lost, and a machine
//! holds each lease it granted before at most [`LEASE_LIFE`] past its last
//! request, whatever expiry the hub signed, so the hold runs
//! [`HOLD_AFTER_LEAVING`] from the moment the machine left, on its own
//! clock. One hold covers the whole machine:
//! another machine of the old hub's fleet may still hold a lease on a
//! repository this one never held, nor asked for. Rules only: every time
//! is passed in.

use super::lease::{LEASE_GRACE, LEASE_LIFE};
use crate::fleet::PublicKey;
use crate::{SignedDuration, Timestamp};

/// How long the hold after leaving runs: a lease's life and the hour the
/// hub still counts it past its expiry.
pub const HOLD_AFTER_LEAVING: SignedDuration = LEASE_LIFE.saturating_add(LEASE_GRACE);

/// The hold a machine keeps once it left its hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldAfterLeaving {
    /// When the machine left the hub, on its own clock.
    pub left_at: Timestamp,
    /// When the hold ends, on the machine's own clock.
    pub until: Timestamp,
    /// The key of the hub left, when the machine could read its pin.
    pub hub: Option<PublicKey>,
}

impl HoldAfterLeaving {
    /// The hold of a machine that leaves the hub `hub` at `now`: until
    /// [`HOLD_AFTER_LEAVING`] from now, or the last time there is.
    pub fn on_leaving(hub: Option<PublicKey>, now: Timestamp) -> Self {
        Self {
            left_at: now,
            until: now
                .checked_add(HOLD_AFTER_LEAVING)
                .unwrap_or(Timestamp::MAX),
            hub,
        }
    }

    /// When the hold ends, while it still runs at `now`.
    pub fn holds(&self, now: Timestamp) -> Option<Timestamp> {
        (now < self.until).then_some(self.until)
    }
}

/// The hold after leaving that a person ends at the machine's terminal,
/// saying the hub it left is gone: the hold as it was read, so only that
/// one is ended, or one that can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEnding {
    /// The hold kept, as read.
    Kept(HoldAfterLeaving),
    /// A hold is kept, but it can't be read.
    Unreadable,
}

/// What the machine keeps once its person said, at its terminal, that the
/// hub it left is gone, ending its hold after leaving: their word, not
/// proof. It holds two times and a key, nothing secret (I4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OldHubGone {
    /// The key of the hub the hold named: none when the machine couldn't
    /// read its pin as it left, or couldn't read the hold.
    pub hub: Option<PublicKey>,
    /// When the person said so, on the machine's clock.
    pub stated_at: Timestamp,
    /// When the hold it ended would have run out: none for a hold that couldn't
    /// be read.
    pub hold_until: Option<Timestamp>,
}

impl OldHubGone {
    /// The statement that ends `ending` at `now`.
    pub fn stated(ending: &HoldEnding, now: Timestamp) -> Self {
        let _ = (ending, now);
        todo!()
    }

    /// When the statement stops mattering: when the hold it ended would
    /// have, or, for a hold that couldn't be read,
    /// [`HOLD_AFTER_LEAVING`] after it was made, or the last time there
    /// is.
    pub fn end(&self) -> Timestamp {
        todo!()
    }

    /// Whether the statement still stands at `now`.
    pub fn stands(&self, now: Timestamp) -> bool {
        let _ = now;
        todo!()
    }
}

#[cfg(test)]
mod tests;

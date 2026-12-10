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
//! repository this one never held, nor asked for. Its person may end it
//! early at the machine's terminal, saying that hub is gone, and the
//! machine keeps their word ([`OldHubGone`], #2078). Rules only: every time
//! is passed in.

use super::lease::{LEASE_GRACE, LEASE_LIFE};
use crate::fleet::PublicKey;
use crate::{AgentId, SignedDuration, Timestamp};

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

    /// The hold kept once the machine leaves again, as `self` says, over
    /// the hold `earlier` it kept, if any: `self` whole when no hold
    /// runs as it leaves. A hold that still runs is never shortened, and
    /// it now covers every hub left since the first of the two left at:
    /// it keeps that earlier time, and names the hub only when both name
    /// the same one, so ending it vouches for every hub left since (I1,
    /// #2078).
    #[must_use]
    pub fn after(self, earlier: Option<Self>) -> Self {
        match earlier {
            Some(earlier) if earlier.holds(self.left_at).is_some() => Self {
                left_at: earlier.left_at.min(self.left_at),
                until: earlier.until.max(self.until),
                hub: if earlier.hub == self.hub {
                    self.hub
                } else {
                    None
                },
            },
            _ => self,
        }
    }

    /// The hold kept once the machine leaves again over a hold that
    /// can't be read whole, naming no hub: over `times`, when it began and
    /// when it ends if those still read, as [`after`](Self::after) keeps
    /// it, so a clock set back never shortens it (I1); otherwise `self`.
    /// Safe then, since any earlier hold ran at most [`HOLD_AFTER_LEAVING`]
    /// from a leave that is past on a clock not set back (#2078).
    #[must_use]
    pub fn over_unreadable(self, times: Option<Self>) -> Self {
        Self {
            hub: None,
            ..self.after(times)
        }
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
        let (hub, hold_until) = match ending {
            HoldEnding::Kept(hold) => (hold.hub, Some(hold.until)),
            HoldEnding::Unreadable => (None, None),
        };
        Self {
            hub,
            stated_at: now,
            hold_until,
        }
    }

    /// When the statement stops mattering: when the hold it ended would
    /// have, or, for a hold that couldn't be read,
    /// [`HOLD_AFTER_LEAVING`] after it was made, or the last time there
    /// is.
    pub fn end(&self) -> Timestamp {
        self.hold_until.unwrap_or_else(|| {
            self.stated_at
                .checked_add(HOLD_AFTER_LEAVING)
                .unwrap_or(Timestamp::MAX)
        })
    }

    /// Whether the statement still stands at `now`.
    pub fn stands(&self, now: Timestamp) -> bool {
        now < self.end()
    }

    /// The statement a machine's `Hello` tells its hub, read where it
    /// enters (#2078): the hub it names, when its person said so and when
    /// the hold would have run out, on the machine's clock, which read
    /// `clock` as it sent the `Hello`. None for one no machine could have
    /// kept: a hold that ended before it was said, or more than
    /// [`HOLD_AFTER_LEAVING`] after, or said after the `Hello` that carries
    /// it. The hub takes the `Hello` either way.
    pub fn heard(
        hub: Option<PublicKey>,
        stated_at: Timestamp,
        hold_until: Option<Timestamp>,
        clock: Timestamp,
    ) -> Option<Self> {
        if stated_at > clock {
            return None;
        }
        if let Some(until) = hold_until {
            let latest = stated_at
                .checked_add(HOLD_AFTER_LEAVING)
                .unwrap_or(Timestamp::MAX);
            if until < stated_at || until > latest {
                return None;
            }
        }
        Some(Self {
            hub,
            stated_at,
            hold_until,
        })
    }

    /// When a hub that first heard the statement at `hub_now`, its own
    /// clock, in a `Hello` whose clock read `clock`, stops showing it: as
    /// long after `hub_now` as the statement still stood then by the
    /// machine's clock, never less than none nor more than
    /// [`HOLD_AFTER_LEAVING`], so a machine clock set ahead or behind
    /// stretches nothing; or the last time there is.
    pub fn shown_until(&self, hub_now: Timestamp, clock: Timestamp) -> Timestamp {
        let longest = hub_now
            .checked_add(HOLD_AFTER_LEAVING)
            .unwrap_or(Timestamp::MAX);
        let left = self
            .end()
            .duration_since(clock)
            .clamp(SignedDuration::ZERO, HOLD_AFTER_LEAVING);
        hub_now.checked_add(left).unwrap_or(longest)
    }
}

/// What a hub keeps of the statement a machine's `Hello` told it: the
/// machine's ID, the statement as the machine said it, on its clock, and
/// when the hub stops showing it, on the hub's own (#2078).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeardOldHubGone {
    pub agent_id: AgentId,
    pub statement: OldHubGone,
    pub shown_until: Timestamp,
}

impl HeardOldHubGone {
    /// Whether the hub still shows the statement at `now`, its own clock.
    pub fn shown(&self, now: Timestamp) -> bool {
        now < self.shown_until
    }
}

#[cfg(test)]
mod tests;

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

use std::collections::BTreeSet;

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

    /// The hold as the machine's `Hello` tells the hub it pins at `now`,
    /// on its own clock (#2078): what is left of it in whole seconds,
    /// rounded up, so the hub holds at least as long, capped as the hub
    /// caps it ([`ReportedHold::heard`]), and the hub it names; none once
    /// it has run out.
    pub fn reported(&self, now: Timestamp) -> Option<ReportedHold> {
        let left = self.holds(now)?.duration_since(now);
        let nanos = u128::try_from(left.as_nanos()).ok()?;
        let secs = u64::try_from(nanos.div_ceil(1_000_000_000)).unwrap_or(u64::MAX);
        ReportedHold::heard(secs, self.hub)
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

/// A hold after leaving as a machine's `Hello` tells its next hub
/// (#2078): how long it still runs, in whole seconds, so the two clocks
/// never have to agree, and the key of the hub it left, when it names one.
/// Made only by [`ReportedHold::heard`], so it never runs for 0 seconds or
/// longer than [`HOLD_AFTER_LEAVING`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportedHold {
    held_for_secs: u64,
    hub: Option<PublicKey>,
}

impl ReportedHold {
    /// The hold a `Hello` carries, read where it enters: none for 0
    /// seconds, and capped to [`HOLD_AFTER_LEAVING`], since no hub's lease
    /// runs longer; never refused for being too long, so the `Hello` is
    /// taken either way.
    pub fn heard(held_for_secs: u64, hub: Option<PublicKey>) -> Option<Self> {
        (held_for_secs > 0).then(|| Self {
            held_for_secs: held_for_secs.min(HOLD_AFTER_LEAVING.as_secs().unsigned_abs()),
            hub,
        })
    }

    /// How long the hold still runs, in whole seconds: at least 1, and at
    /// most [`HOLD_AFTER_LEAVING`].
    pub fn held_for_secs(&self) -> u64 {
        self.held_for_secs
    }

    /// The key of the hub the machine left, when it names one.
    pub fn hub(&self) -> Option<PublicKey> {
        self.hub
    }

    /// When the hold ends on a hub whose clock reads `hub_now`: that long
    /// after it, or the last time there is.
    pub fn until(&self, hub_now: Timestamp) -> Timestamp {
        i64::try_from(self.held_for_secs)
            .ok()
            .and_then(|secs| hub_now.checked_add(SignedDuration::from_secs(secs)).ok())
            .unwrap_or(Timestamp::MAX)
    }
}

/// What hearing a hold after leaving did to the end a hub keeps for that
/// machine (#2078).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// No hold ran for it, or the end kept couldn't be read: this one is
    /// kept, and the hub waits for the machine's next report.
    New,
    /// A hold ran, and this one ends later: the later end is kept.
    Extended,
    /// A hold ran that ends as late or later: nothing changed.
    Unchanged,
}

/// A hold after leaving as the hub keeps it, on its own clock (#2078): the
/// machine's ID, when the hold ends, and whether the hub still awaits the
/// machine's first report since the hold began, the machine being
/// approved, so it can't yet know which repositories that machine uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeardHoldAfterLeaving {
    pub agent_id: AgentId,
    pub until: Timestamp,
    pub awaited: bool,
}

impl HeardHoldAfterLeaving {
    /// Whether the hold still runs at `now`, the hub's clock.
    pub fn holds(&self, now: Timestamp) -> bool {
        now < self.until
    }
}

/// The hold among `holds` that refuses `claimant`'s claim on a repository
/// whose reports named `reporters`, at `now` (#2078): of every hold that
/// runs then, of a machine other than the claimant, that machine having
/// reported the repository or being awaited, the one that ends last.
pub fn latest_among(
    holds: &[HeardHoldAfterLeaving],
    reporters: &BTreeSet<AgentId>,
    claimant: AgentId,
    now: Timestamp,
) -> Option<HeardHoldAfterLeaving> {
    holds
        .iter()
        .filter(|hold| {
            hold.agent_id != claimant
                && hold.holds(now)
                && (hold.awaited || reporters.contains(&hold.agent_id))
        })
        .max_by_key(|hold| hold.until)
        .copied()
}

/// What the holds after leaving that run say of another machine's claim on
/// one repository, on the hub (#2078).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldOver {
    /// An approved machine held after leaving hasn't reported since its
    /// hold began, so the hub can't know whether it uses the repository:
    /// no lease is granted on it, as in the start window.
    Awaited,
    /// `machine`, which reported the repository, is held after leaving
    /// until `until`, the latest of such holds: another machine uses the
    /// repository, and a lease the claimant holds on it is let go.
    Reported { machine: AgentId, until: Timestamp },
}

/// What the holds among `holds` that run at `now` say of `claimant`'s
/// claim on a repository whose reports named `reporters` (#2078): of the
/// machines other than the claimant, the latest hold of one that reported
/// it; failing that, whether the hub awaits one's first report.
pub fn held_over(
    holds: &[HeardHoldAfterLeaving],
    reporters: &BTreeSet<AgentId>,
    claimant: AgentId,
    now: Timestamp,
) -> Option<HeldOver> {
    let mut running = holds
        .iter()
        .filter(|hold| hold.agent_id != claimant && hold.holds(now));
    let reported = running
        .clone()
        .filter(|hold| reporters.contains(&hold.agent_id))
        .max_by_key(|hold| hold.until);
    match reported {
        Some(hold) => Some(HeldOver::Reported {
            machine: hold.agent_id,
            until: hold.until,
        }),
        None => running
            .any(|hold| hold.awaited)
            .then_some(HeldOver::Awaited),
    }
}

#[cfg(test)]
mod tests;

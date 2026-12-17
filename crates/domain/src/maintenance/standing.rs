//! A paired machine's maintenance standing on each repository (technical
//! design §7.3, I1; §16, decision 210): whether it maintains the
//! repository now under a live lease from its hub, and when it doesn't but
//! asks to, why its maintenance is paused. One type answers for the
//! Snapshots page, the repository list and the notifications, so a new
//! reason can't ship without its words. Rules only: every fact and every
//! time is passed in.

use super::held::HeldLeases;
use super::lease::LeaseEpoch;
use super::leaving::HoldAfterLeaving;
use crate::fleet::Hostname;
use crate::planning::Maintenance;
use crate::{RepositoryId, Timestamp};

/// The most bytes of a holder's hostname a refusal carries on the wire, so
/// a `RepoGrants` of the most repositories a report names, each refused,
/// fits one frame: a longer name is cut at a character boundary
/// ([`Hostname::cut_to`]).
pub const MAX_HELD_BY_BYTES: usize = 63;

/// The hub's answer to a claim it didn't grant (`RepoGrants`, §7.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Another machine holds the repository's lease, named by its
    /// hostname, or uses the repository (`held_by` none).
    Refused { held_by: Option<Hostname> },
    /// The hub can't decide yet: it has just started and waits for other
    /// machines to report, or the claimant hasn't proved the lease it held.
    Deferred,
}

/// A verdict as the machine keeps it, whether its notification rules took a
/// refusal (`repo.claim_rejected`), and when, on the machine's clock, the
/// hub first refused it while it stays refused: none for a deferral, or for
/// a refusal a cache kept before it noted the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptVerdict {
    pub verdict: Verdict,
    pub told: bool,
    pub refused_at: Option<Timestamp>,
}

/// One claim the hub refused, as `RepoGrants` carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub repository: RepositoryId,
    pub held_by: Option<Hostname>,
}

/// Where a paired machine stands on maintaining one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintenanceStanding {
    /// It holds a live lease: at `epoch`, until `until` on its own clock.
    Maintaining { epoch: LeaseEpoch, until: Timestamp },
    /// It asks to maintain the repository and may not, for `reason`, since
    /// `since` on its own clock when it noted when.
    Paused {
        reason: PauseReason,
        since: Option<Timestamp>,
    },
    /// Its configuration doesn't ask it to maintain the repository; with
    /// `left_out`, its report to the hub is past the most one names and
    /// leaves the repository out, so the hub doesn't know the machine uses
    /// it, and refuses no other machine's claim on it as shared for this
    /// one (decision 156).
    NotOurs { left_out: bool },
}

/// Why a paired machine's maintenance of a repository is paused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseReason {
    /// The hub holds the machine pending: it grants nothing until a person
    /// approves it.
    AwaitingApproval,
    /// The hub hasn't granted a lease yet: no answer since the machine
    /// started asking, or the hub withholds every grant for now.
    AwaitingGrant,
    /// The hub refused the claim: `held_by` maintains the repository, or,
    /// with none, another machine uses it. `at` is when, on the machine's
    /// clock, the hub first refused it, none when the machine kept no time.
    Refused {
        held_by: Option<Hostname>,
        at: Option<Timestamp>,
    },
    /// The hub put off its answer (its start window, decision 157).
    Deferred,
    /// The repository is past the most one report names, so the hub never
    /// heard the claim.
    LeftOutOfReport,
    /// The entry records no repository ID, so the hub can't be asked.
    NoRecordedId,
    /// The repository couldn't be listed since `since`, so the machine
    /// can't show the hub that no other machine's snapshots are in it
    /// (decision 156).
    ListingFailing { since: Timestamp },
    /// The machine's lease ran out, and the hub hasn't renewed it.
    LeaseExpired,
    /// The machine left its hub, and the hold after leaving runs until
    /// `until` on its own clock (decision 213).
    HeldAfterLeaving { until: Timestamp },
    /// The machine can't read whether it left a hub, so it can't tell
    /// whether the hold after leaving runs, and maintains nothing until it
    /// can (decision 213).
    HoldAfterLeavingUnreadable,
    /// The machine saw two hubs recovered from one Recovery Kit, a forked
    /// recovery: it maintains nothing but checks, while it keeps renewing
    /// its leases, until a token pairs it again (decision 212).
    HubForked,
}

/// What the machine knows of one repository besides its leases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandingFacts {
    /// What the repository's entry asks for.
    pub request: Maintenance,
    /// Whether its hub holds the machine approved: none until it said so
    /// since the daemon started.
    pub approved: Option<bool>,
    /// Whether the repository is past the most one report names.
    pub left_out: bool,
    /// Since when listing the repository has failed, while it does.
    pub listing_failing_since: Option<Timestamp>,
    /// The hold the machine keeps since it left a hub, run out or not.
    pub held_after_leaving: Option<HoldAfterLeaving>,
    /// Whether the machine can't read whether it left a hub.
    pub hold_unreadable: bool,
    /// Since when the machine has kept a forked recovery, while it does.
    pub forked_since: Option<Timestamp>,
}

impl MaintenanceStanding {
    /// Where a paired machine whose leases are `held` stands on
    /// `repository`, known by its ID when its entry recorded one, at `now`
    /// on its own clock. The first reason that holds is given, in decision
    /// 210's order: a hold after leaving a hub comes first, or a hold the
    /// machine can't read, before even a live lease, since a new hub's
    /// grant doesn't end it (decision 213); then a forked recovery the
    /// machine keeps, which pauses it whatever else holds, but gives way to
    /// the hold, as a machine that left has no hub at all (decision 212);
    /// then an entry that records no repository ID says so, as no hub can
    /// be asked of it, pending or not; then a pending machine is told so
    /// before any other reason; and a listing that fails comes before the
    /// hub's refusal it causes (decision 156).
    pub fn of(
        held: &HeldLeases,
        repository: Option<&RepositoryId>,
        facts: &StandingFacts,
        now: Timestamp,
    ) -> Self {
        if facts.request != Maintenance::Local {
            return Self::NotOurs {
                left_out: facts.left_out,
            };
        }
        if facts.hold_unreadable {
            return Self::Paused {
                reason: PauseReason::HoldAfterLeavingUnreadable,
                since: None,
            };
        }
        if let Some(hold) = facts.held_after_leaving
            && let Some(until) = hold.holds(now)
        {
            return Self::Paused {
                reason: PauseReason::HeldAfterLeaving { until },
                since: Some(hold.left_at),
            };
        }
        if let Some(since) = facts.forked_since {
            return Self::Paused {
                reason: PauseReason::HubForked,
                since: Some(since),
            };
        }
        let Some(repository) = repository else {
            return Self::Paused {
                reason: PauseReason::NoRecordedId,
                since: None,
            };
        };
        if let Ok(epoch) = held.holds(repository, now)
            && let Some(lease) = held.lease(repository)
        {
            return Self::Maintaining {
                epoch,
                until: lease.ends_at,
            };
        }
        let reason = Self::reason(held, repository, facts);
        Self::Paused {
            reason,
            since: held.paused_since(repository, now),
        }
    }

    /// Why maintenance of `repository` is paused, the first that holds.
    fn reason(held: &HeldLeases, repository: &RepositoryId, facts: &StandingFacts) -> PauseReason {
        if facts.approved == Some(false) {
            return PauseReason::AwaitingApproval;
        }
        if facts.left_out {
            return PauseReason::LeftOutOfReport;
        }
        if let Some(since) = facts.listing_failing_since {
            return PauseReason::ListingFailing { since };
        }
        let kept = held.verdict(repository);
        match kept.map(|kept| &kept.verdict) {
            Some(Verdict::Refused { held_by }) => PauseReason::Refused {
                held_by: held_by.clone(),
                at: kept.and_then(|kept| kept.refused_at),
            },
            Some(Verdict::Deferred) => PauseReason::Deferred,
            None if held.lease(repository).is_some() => PauseReason::LeaseExpired,
            None => PauseReason::AwaitingGrant,
        }
    }
}

#[cfg(test)]
mod tests;

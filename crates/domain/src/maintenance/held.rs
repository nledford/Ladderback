//! A paired machine's own leases (technical design §7.3, I1; §16, decision
//! 151): [`HeldLeases`], the leases its hub granted it and the highest lease
//! it has seen for each repository, its epoch floor. A paired machine runs
//! a forget, a prune, a check or an adoption only while it holds a live
//! lease on the repository. Whether one is live is judged on the hub's
//! time: each grant carries the hub's clock when it was signed, and the
//! lease's end is moved onto the machine's own wall clock by the time
//! between the two, so a machine whose clock runs days off stops when the
//! hub counts the lease out, and time asleep still counts. Rules only:
//! every time is passed in. While it holds no live lease on a repository it
//! asks to maintain, its maintenance of it is paused ([`Pause`]), and a
//! pause that has lasted [`PAUSE_ALERT_AFTER`] is told once.

use std::collections::BTreeMap;

use super::lease::{LEASE_LIFE, LeaseEpoch};
use super::leaving::HoldAfterLeaving;
use super::recovery::ReportedFloor;
use super::standing::{KeptVerdict, MAX_HELD_BY_BYTES, Refusal, Verdict};
use crate::fleet::{Hostname, Signature};
use crate::{RepositoryId, SignedDuration, Timestamp};

/// How long a paired machine's maintenance of a repository stays paused
/// before the machine tells its notification rules
/// (`repo.maintenance_paused`, §11): 14 days, two lease lives, so a laptop
/// away from its hub for a week or a hub down a few days stays quiet.
pub const PAUSE_ALERT_AFTER: SignedDuration = SignedDuration::from_hours(14 * 24);

/// The machine's maintenance of a repository, paused for want of a lease:
/// since when, and whether its notification rules were told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pause {
    pub since: Timestamp,
    pub alerted: bool,
}

/// The highest lease a machine has seen for one repository, ordered by the
/// hub's recovery number, its generation, then the lease's epoch (§7.3, "A
/// rewound hub"). A grant below it is refused (`epoch-lower`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochFloor {
    pub recovery_number: u32,
    pub generation: u64,
    pub epoch: LeaseEpoch,
}

/// One lease in the hub's grants: until `expires_at` on the hub's clock,
/// with the hub key's signature over the entry alone (`lease-entry`), which
/// the machine keeps as proof of its floor (decision 137).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub repository: RepositoryId,
    pub epoch: LeaseEpoch,
    pub expires_at: Timestamp,
    pub signature: Signature,
}

/// The hub's signed answer to one machine's report (`RepoGrants`, §7.2):
/// every lease the hub counts it as holding, at the hub's `generation`,
/// with the hub's clock when it signed them, and its verdict on each other
/// claim the report made: refused, naming the holder when one machine
/// holds it, or deferred (§7.3, decision 210).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoGrants {
    pub generation: u64,
    pub signed_at: Timestamp,
    pub grants: Vec<Grant>,
    pub refused: Vec<Refusal>,
    pub deferred: Vec<RepositoryId>,
}

impl RepoGrants {
    /// `self` with the hub's `verdicts` on the claims it didn't grant, each
    /// holder's hostname cut to [`MAX_HELD_BY_BYTES`] so the answer fits
    /// one frame.
    #[must_use]
    pub fn with_verdicts(self, verdicts: Vec<(RepositoryId, Verdict)>) -> Self {
        let mut refused = self.refused;
        let mut deferred = self.deferred;
        for (repository, verdict) in verdicts {
            match verdict {
                Verdict::Refused { held_by } => refused.push(Refusal {
                    repository,
                    held_by: held_by.map(|name| name.cut_to(MAX_HELD_BY_BYTES)),
                }),
                Verdict::Deferred => deferred.push(repository),
            }
        }
        Self {
            refused,
            deferred,
            ..self
        }
    }
}

/// A lease the machine holds: its epoch, and when it runs out on the
/// machine's own wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldLease {
    pub epoch: LeaseEpoch,
    pub ends_at: Timestamp,
}

/// Why the machine may not maintain a repository: a paired machine for want
/// of its hub's lease, or a hub for want of its own claim in its registry
/// (§7.3, I1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoLease {
    /// The hub granted it no lease on the repository, or none the machine
    /// took.
    NoneHeld,
    /// Its lease ran out on the hub's time.
    RanOut,
    /// The machine is a hub recovered onto an empty data folder, and its
    /// recovery hold still runs: it runs no maintenance of its own until
    /// the hold has run (§7.3, decision 185).
    RecoveryHold,
    /// The machine is a hub whose recovery hold file is there but can't be
    /// read: it runs no maintenance of its own until a person mends the
    /// file and restarts the hub (§7.3, decision 185).
    HoldUnreadable,
    /// On a hub: a machine paired with it holds the repository's lease, so
    /// the hub's own claim was refused until that lease is released or
    /// runs out. `machine` names the holder by its hostname.
    HeldBy { machine: String },
    /// On a hub: a machine removed from it still holds the repository's
    /// lease, which binds until it runs out, as the removed machine may
    /// still be maintaining the repository (I1).
    HeldByRemoved,
    /// On a hub: it has just started, and no lease binds the repository,
    /// so its own claim waits until each of `machines`, the hostnames of
    /// the machines whose reports named the repository, has reported, or
    /// the start window has passed (decisions 137, 178 and 207).
    HubStarting { machines: Vec<String> },
    /// On a hub: it is in recovery mode, so it claims nothing for itself
    /// either (decision 137).
    HubRecovering,
    /// The machine left its hub, and the hold after leaving runs until
    /// `until` on its own clock: it maintains nothing until then, whether
    /// it stands alone or a new hub granted it a lease (§7.3, decision
    /// 213).
    HeldAfterLeaving { until: Timestamp },
    /// The machine can't read whether it left a hub, so it can't tell
    /// whether the hold after leaving runs: it maintains nothing, paired or
    /// not, until it can (I1; decision 213).
    HoldAfterLeavingUnreadable,
    /// The machine saw two hubs recovered from one Recovery Kit, a forked
    /// recovery: it runs nothing but checks, though it keeps renewing its
    /// leases, until a token pairs it again (decision 212).
    HubForked,
    /// The hub's own maintenance, while a machine that left its previous
    /// hub is held after leaving until `until` on the hub's clock, and
    /// reported the repository or hasn't reported since: that hub's other
    /// machines may still maintain it under its leases (§7.3, I1; #2078).
    /// `machine` is its hostname, a removed machine's as its tombstone
    /// keeps it, or none.
    HeldForMachineThatLeft {
        machine: Option<String>,
        until: Timestamp,
    },
}

/// How many machines a message says a hub waits for, by name: the rest
/// are counted only.
pub const NAMED_MACHINES: usize = 5;

/// How many `machines` there are, and the first [`NAMED_MACHINES`] of them
/// separated by commas, as a message names them.
pub fn named_machines(machines: &[String]) -> (u64, String) {
    (
        u64::try_from(machines.len()).unwrap_or(u64::MAX),
        machines
            .iter()
            .take(NAMED_MACHINES)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// How a machine's pin reads as its maintenance is judged: no hub, a hub,
/// its pin keeping a forked recovery or not (decision 212), or a pin that
/// can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedHub {
    /// It pins no hub: it isn't paired.
    NoHub,
    /// It pins a hub; `forked` while the pin keeps a forked recovery.
    Hub { forked: bool },
    /// Its pin can't be read.
    Unreadable,
}

/// What a machine's maintenance of a repository needs once nothing refuses
/// it outright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaintenanceNeeds {
    /// Nothing: the machine isn't paired, and maintains what it asks for.
    Nothing,
    /// A live lease on the repository ([`HeldLeases::holds`]).
    Lease,
}

/// What a machine's maintenance needs at `now`, on its own clock, before
/// its leases are read (§7.3, I1): while `left`, its hold after leaving a
/// hub, runs, it is refused, paired or not, whatever a new hub granted
/// (decision 213); a machine that pins no hub needs nothing; a paired one
/// needs a lease. A pin that keeps a forked recovery, or can't be read,
/// allows only a run that `reads_only`, a check, as its fork may be the
/// line it can't read (decision 212). A forked machine that then left is
/// held after leaving, the stronger fact, as it has no hub at all, and the
/// hold refuses even a check.
pub fn maintenance_needs(
    left: Option<&HoldAfterLeaving>,
    pinned: PinnedHub,
    reads_only: bool,
    now: Timestamp,
) -> Result<MaintenanceNeeds, NoLease> {
    if let Some(until) = left.and_then(|hold| hold.holds(now)) {
        return Err(NoLease::HeldAfterLeaving { until });
    }
    match pinned {
        PinnedHub::NoHub => Ok(MaintenanceNeeds::Nothing),
        PinnedHub::Hub { forked: true } if !reads_only => Err(NoLease::HubForked),
        PinnedHub::Unreadable if !reads_only => Err(NoLease::NoneHeld),
        PinnedHub::Hub { .. } | PinnedHub::Unreadable => Ok(MaintenanceNeeds::Lease),
    }
}

/// A grant refused because it lies below the epoch floor (`epoch-lower`):
/// the hub was rewound, or restored from an older copy. The machine holds
/// no lease on the repository until a grant at or above the floor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpochLower {
    pub repository: RepositoryId,
    pub floor: EpochFloor,
    pub granted: EpochFloor,
}

/// The proof of a floor: the expiry and hub signature of the lease entry
/// that set it, which the machine reports back with the floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloorProof {
    pub expires_at: Timestamp,
    pub signature: Signature,
}

/// A paired machine's leases, epoch floors, paused maintenance and its
/// hub's last verdict on each claim it didn't grant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldLeases {
    leases: BTreeMap<RepositoryId, HeldLease>,
    floors: BTreeMap<RepositoryId, EpochFloor>,
    paused: BTreeMap<RepositoryId, Pause>,
    proofs: BTreeMap<RepositoryId, FloorProof>,
    verdicts: BTreeMap<RepositoryId, KeptVerdict>,
}

impl HeldLeases {
    /// The leases, floors and proofs a cache kept.
    pub fn from_parts(
        leases: impl IntoIterator<Item = (RepositoryId, HeldLease)>,
        floors: impl IntoIterator<Item = (RepositoryId, EpochFloor)>,
        proofs: impl IntoIterator<Item = (RepositoryId, FloorProof)>,
    ) -> Self {
        Self {
            leases: leases.into_iter().collect(),
            floors: floors.into_iter().collect(),
            paused: BTreeMap::new(),
            verdicts: BTreeMap::new(),
            proofs: proofs.into_iter().collect(),
        }
    }

    /// `self` with the pauses a cache kept in place of its own.
    #[must_use]
    pub fn with_pauses(self, pauses: impl IntoIterator<Item = (RepositoryId, Pause)>) -> Self {
        Self {
            paused: pauses.into_iter().collect(),
            ..self
        }
    }

    pub fn pauses(&self) -> impl Iterator<Item = (&RepositoryId, &Pause)> {
        self.paused.iter()
    }

    /// `self` with the verdicts a cache kept in place of its own.
    #[must_use]
    pub fn with_verdicts(
        self,
        verdicts: impl IntoIterator<Item = (RepositoryId, KeptVerdict)>,
    ) -> Self {
        Self {
            verdicts: verdicts.into_iter().collect(),
            ..self
        }
    }

    pub fn verdicts(&self) -> impl Iterator<Item = (&RepositoryId, &KeptVerdict)> {
        self.verdicts.iter()
    }

    /// The hub's last verdict on the machine's claim of `repository`, when
    /// it didn't grant it.
    pub fn verdict(&self, repository: &RepositoryId) -> Option<&KeptVerdict> {
        self.verdicts.get(repository)
    }

    /// The lease the machine keeps on `repository`, live or not.
    pub fn lease(&self, repository: &RepositoryId) -> Option<&HeldLease> {
        self.leases.get(repository)
    }

    /// Each refusal the machine's notification rules haven't taken yet
    /// (`repo.claim_rejected`), by repository, with the holder it names.
    pub fn untold_refusals(&self) -> Vec<(RepositoryId, Option<Hostname>)> {
        self.verdicts
            .iter()
            .filter_map(|(repository, kept)| match &kept.verdict {
                Verdict::Refused { held_by } if !kept.told => {
                    Some((repository.clone(), held_by.clone()))
                }
                Verdict::Refused { .. } | Verdict::Deferred => None,
            })
            .collect()
    }

    /// Notes that the notification rules took the refusal of the claim of
    /// `repository`, so it isn't told again while the hub refuses it.
    pub fn told_refusal(&mut self, repository: &RepositoryId) {
        if let Some(kept) = self.verdicts.get_mut(repository)
            && matches!(kept.verdict, Verdict::Refused { .. })
        {
            kept.told = true;
        }
    }

    /// Since when the machine's maintenance of `repository` is paused at
    /// `now`, on its own clock: never while it holds a live lease on it;
    /// else since the pause it noted, or, when it noted none yet, since its
    /// lease ran out. `None` when it holds no lease and noted no pause: the
    /// next [`watch`](Self::watch) notes one.
    pub fn paused_since(&self, repository: &RepositoryId, now: Timestamp) -> Option<Timestamp> {
        if self.holds(repository, now).is_ok() {
            return None;
        }
        self.paused
            .get(repository)
            .map(|pause| pause.since)
            .or_else(|| self.leases.get(repository).map(|lease| lease.ends_at))
    }

    /// Notes at `now` the pause of each repository of `maintained`, those
    /// the machine asks to maintain, on which it holds no live lease: since
    /// its lease ran out, or since `now` when it holds none, a pause noted
    /// before keeping its date. Every other pause is dropped, so the next
    /// grant clears one. Returns each pause a watch before this one noted
    /// that has now lasted [`PAUSE_ALERT_AFTER`] and wasn't
    /// [`told`](Self::told) yet, by repository and since when. A pause
    /// this watch first notes isn't returned, however old: a machine that
    /// starts or wakes long after its lease ran out asks its hub before the
    /// next watch, and the hub's grant may end the pause first.
    pub fn watch<'a>(
        &mut self,
        maintained: impl IntoIterator<Item = &'a RepositoryId>,
        now: Timestamp,
    ) -> Vec<(RepositoryId, Timestamp)> {
        let mut paused = BTreeMap::new();
        let mut due = Vec::new();
        for repository in maintained {
            if self.holds(repository, now).is_ok() {
                continue;
            }
            let kept = self.paused.get(repository).copied();
            let pause = kept.unwrap_or(Pause {
                since: self
                    .leases
                    .get(repository)
                    .map_or(now, |lease| lease.ends_at),
                alerted: false,
            });
            // A date no clock can hold is never due.
            let lasted = pause
                .since
                .checked_add(PAUSE_ALERT_AFTER)
                .is_ok_and(|at| now >= at);
            if kept.is_some() && lasted && !pause.alerted {
                due.push((repository.clone(), pause.since));
            }
            paused.insert(repository.clone(), pause);
        }
        self.paused = paused;
        due
    }

    /// Notes that the notification rules were told of the pause of
    /// `repository` since `since`, so no watch returns it again. A pause
    /// that ended, or one since another date, is left as it is.
    pub fn told(&mut self, repository: &RepositoryId, since: Timestamp) {
        if let Some(pause) = self
            .paused
            .get_mut(repository)
            .filter(|pause| pause.since == since)
        {
            pause.alerted = true
        }
    }

    /// Notes at `now` that maintenance of `repository` was just turned on
    /// (`maintained`) or off here (#1671). Turned on while the machine holds
    /// no live lease on it, it is paused from `now`, a pause noted before
    /// keeping its date, so pages say it at once rather than after the next
    /// [`watch`](Self::watch); maintenance that wasn't asked for wasn't
    /// paused, so a lease that ran out before doesn't date it. Turned off,
    /// its pause is dropped.
    pub fn turned(&mut self, repository: &RepositoryId, maintained: bool, now: Timestamp) {
        if !maintained {
            self.paused.remove(repository);
        } else if self.holds(repository, now).is_err() && !self.paused.contains_key(repository) {
            self.paused.insert(
                repository.clone(),
                Pause {
                    since: now,
                    alerted: false,
                },
            );
        }
    }

    pub fn leases(&self) -> impl Iterator<Item = (&RepositoryId, &HeldLease)> {
        self.leases.iter()
    }

    pub fn floors(&self) -> impl Iterator<Item = (&RepositoryId, &EpochFloor)> {
        self.floors.iter()
    }

    pub fn proofs(&self) -> impl Iterator<Item = (&RepositoryId, &FloorProof)> {
        self.proofs.iter()
    }

    /// The proof of the floor on `repository`, when the machine keeps one.
    pub fn proof(&self, repository: &RepositoryId) -> Option<&FloorProof> {
        self.proofs.get(repository)
    }

    /// Whether the machine reports a floor on `repository`: one it keeps
    /// with its proof, as [`Self::reported_floor`] tells at any time.
    pub fn has_floor(&self, repository: &RepositoryId) -> bool {
        self.floors.contains_key(repository) && self.proofs.contains_key(repository)
    }

    /// What the machine reports of its floor on `repository` at `now`, on
    /// its own clock: the floor's epoch with its proof, and whether it still
    /// holds the lease at that epoch. Nothing for a floor with no proof.
    pub fn reported_floor(
        &self,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Option<ReportedFloor> {
        let floor = self.floors.get(repository)?;
        let proof = self.proofs.get(repository)?;
        Some(ReportedFloor {
            epoch: floor.epoch,
            expires_at: proof.expires_at,
            signature: proof.signature,
            held: self.holds(repository, now) == Ok(floor.epoch),
        })
    }

    /// Takes `grants`, the hub's answer to a request the machine sent at
    /// `asked_at` on its own clock, under the hub's recovery number
    /// `recovery_number`, as every lease it holds: a lease it held and the
    /// grants don't name is let go. Each grant's end is moved onto the
    /// machine's clock from `asked_at` by the time between the hub's
    /// signing and its expiry, never more than [`LEASE_LIFE`]: a hub whose
    /// clock once ran fast keeps the later expiry it gave then, and no
    /// machine holds a lease longer than the hold after leaving a hub
    /// assumes (I1; decision 213). The hub signed after the request left, so
    /// the machine's view of the hub's time runs ahead of it, never behind.
    /// A grant below the repository's floor is refused and returned, and
    /// the machine holds no lease on that repository; the others raise it.
    pub fn take(
        &mut self,
        grants: &RepoGrants,
        recovery_number: u32,
        asked_at: Timestamp,
    ) -> Vec<EpochLower> {
        let mut refused = Vec::new();
        let mut leases = BTreeMap::new();
        for grant in &grants.grants {
            let granted = EpochFloor {
                recovery_number,
                generation: grants.generation,
                epoch: grant.epoch,
            };
            let floor = self
                .floors
                .entry(grant.repository.clone())
                .or_insert(granted);
            if granted < *floor {
                refused.push(EpochLower {
                    repository: grant.repository.clone(),
                    floor: *floor,
                    granted,
                });
                continue;
            }
            *floor = granted;
            self.proofs.insert(
                grant.repository.clone(),
                FloorProof {
                    expires_at: grant.expires_at,
                    signature: grant.signature,
                },
            );
            // A life no clock can hold comes from no hub this version
            // speaks to: the machine holds nothing on it.
            let life = grants
                .signed_at
                .duration_until(grant.expires_at)
                .min(LEASE_LIFE);
            let Ok(ends_at) = asked_at.checked_add(life) else {
                continue;
            };
            leases.insert(
                grant.repository.clone(),
                HeldLease {
                    epoch: grant.epoch,
                    ends_at,
                },
            );
        }
        self.leases = leases;
        self.verdicts = self.answered(grants, asked_at);
        refused
    }

    /// The verdicts `grants` gives, asked at `asked_at` on the machine's
    /// clock, each refusal that stays refused keeping whether its
    /// notification rules took it and when the hub first refused it.
    fn answered(
        &self,
        grants: &RepoGrants,
        asked_at: Timestamp,
    ) -> BTreeMap<RepositoryId, KeptVerdict> {
        let refusals = grants.refused.iter().map(|refusal| {
            let kept_refusal = self
                .verdicts
                .get(&refusal.repository)
                .filter(|kept| matches!(kept.verdict, Verdict::Refused { .. }));
            let told = kept_refusal.is_some_and(|kept| kept.told);
            // The wire carries the hub's clock; the request instant is the
            // machine's corresponding time for this answer. A refusal that
            // stays refused keeps the time the hub first refused it.
            let refused_at = kept_refusal
                .and_then(|kept| kept.refused_at)
                .unwrap_or(asked_at);
            let verdict = Verdict::Refused {
                held_by: refusal.held_by.clone(),
            };
            (
                refusal.repository.clone(),
                KeptVerdict {
                    verdict,
                    told,
                    refused_at: Some(refused_at),
                },
            )
        });
        let deferrals = grants.deferred.iter().map(|repository| {
            let verdict = Verdict::Deferred;
            let kept = KeptVerdict {
                verdict,
                told: false,
                refused_at: None,
            };
            (repository.clone(), kept)
        });
        refusals.chain(deferrals).collect()
    }

    /// The epoch of the lease the machine holds on `repository` at `now`,
    /// on its own clock.
    pub fn holds(&self, repository: &RepositoryId, now: Timestamp) -> Result<LeaseEpoch, NoLease> {
        let lease = self.leases.get(repository).ok_or(NoLease::NoneHeld)?;
        if now < lease.ends_at {
            Ok(lease.epoch)
        } else {
            Err(NoLease::RanOut)
        }
    }

    /// Lets go of the lease on `repository` at `epoch`, once the hub has
    /// its release (`ReleaseAck`); the floor stays.
    pub fn released(&mut self, repository: &RepositoryId, epoch: LeaseEpoch) {
        if self
            .leases
            .get(repository)
            .is_some_and(|lease| lease.epoch == epoch)
        {
            self.leases.remove(repository);
        }
    }
}

#[cfg(test)]
mod tests;

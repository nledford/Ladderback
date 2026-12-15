//! The hub's registry of maintenance owners (technical design §7.3, I1;
//! §16, decision 147): [`RepositoryOwnership`], the aggregate that holds one
//! repository's lease and the epochs given for it. Among the agents paired
//! to a hub, each repository, known by its rustic repository ID, has at most
//! one maintenance owner. An agent claims it by reporting the repository
//! with the request `local`; the first claim is granted a lease of
//! [`LEASE_LIFE`], numbered by an epoch that only rises, and each later
//! report of its holder renews it. Rules only: every time is the hub's, read
//! through the `Clock` port, and whether another agent uses the repository
//! is passed in.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use super::{HeardHoldAfterLeaving, HeldOver, ReportedFloor, StartWindow};
use crate::planning::Maintenance;
use crate::{AgentId, RepositoryId, SignedDuration, Timestamp};

/// How long a lease runs from its grant or its last renewal (§7.3).
pub const LEASE_LIFE: SignedDuration = SignedDuration::from_hours(7 * 24);

/// How long past a lease's expiry the hub still counts it, before it grants
/// the repository to another agent (decision 147). The holder stops at the
/// expiry itself, judged on the hub's time (decision 120, "Time"), so a
/// holder whose clock drifted by less than this since it last heard the hub
/// has stopped before anyone else may start.
pub const LEASE_GRACE: SignedDuration = SignedDuration::from_hours(1);

/// How long the hub counts an agent's report of a repository as that agent
/// using it: as long as a lease runs, so an agent gone for longer stops
/// keeping others from maintaining the repository, as a holder gone for
/// longer stops holding it.
pub const REPORT_LIFE: SignedDuration = LEASE_LIFE;

/// A lease's number among the leases given for one repository: 1 for the
/// first, and each later lease's above every one before it, so a machine
/// can tell a newer grant from an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LeaseEpoch(NonZeroU64);

impl LeaseEpoch {
    /// The first lease's epoch.
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    /// The epoch `number` names; none for 0.
    pub const fn new(number: u64) -> Option<Self> {
        match NonZeroU64::new(number) {
            Some(number) => Some(Self(number)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// The epoch after this one; none past the last.
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// The hub's grant of a repository's maintenance to one agent, until
/// `expires_at` on the hub's clock unless renewed (§7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub holder: AgentId,
    pub epoch: LeaseEpoch,
    pub expires_at: Timestamp,
}

impl Lease {
    /// Whether the hub still counts the lease at `now`: until
    /// [`LEASE_GRACE`] past its expiry.
    pub fn binds(&self, now: Timestamp) -> bool {
        before_end(self.expires_at, LEASE_GRACE, now)
    }

    /// When the hub stops counting the lease: [`LEASE_GRACE`] past its
    /// expiry, so it [`binds`](Self::binds) at every instant before;
    /// the last time there is when that lies past it (decision 210).
    pub fn binds_until(&self) -> Timestamp {
        self.expires_at
            .checked_add(LEASE_GRACE)
            .unwrap_or(Timestamp::MAX)
    }
}

/// What an agent reports of one repository it uses (§7.2, `ReposSnapshot`):
/// its request, and whether the repository holds another agent's tagged
/// snapshots, which the agent sees and the hub can't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryReport {
    pub repository: RepositoryId,
    pub request: Maintenance,
    pub holds_other_agents_snapshots: bool,
    /// The machine's epoch floor on the repository, with its proof, when
    /// the hub granted it a lease on it (§7.3, decision 137).
    pub floor: Option<ReportedFloor>,
}

impl RepositoryReport {
    /// Whether another agent uses the repository: `others_report`, another
    /// approved agent reported it within [`REPORT_LIFE`], or the repository
    /// holds another agent's tagged snapshots. Only the hub may maintain a
    /// repository several agents use, since only it sees all their backups.
    pub fn shared(&self, others_report: bool) -> bool {
        others_report || self.holds_other_agents_snapshots
    }
}

/// Whether an agent's report made at `reported_at` still counts at `now`
/// ([`REPORT_LIFE`]).
pub fn report_counts(reported_at: Timestamp, now: Timestamp) -> bool {
    before_end(reported_at, REPORT_LIFE, now)
}

/// Whether `now` comes before `start` plus `span`; always past the last
/// time there is, so what runs that long never ends.
fn before_end(start: Timestamp, span: SignedDuration, now: Timestamp) -> bool {
    start.checked_add(span).ok().is_none_or(|end| now < end)
}

/// One agent's report of every repository it uses: one entry for each
/// repository, ordered by its ID. A report that names a repository twice
/// keeps the last entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryReports(Vec<RepositoryReport>);

impl RepositoryReports {
    pub fn new(entries: impl IntoIterator<Item = RepositoryReport>) -> Self {
        let by_repository: BTreeMap<RepositoryId, RepositoryReport> = entries
            .into_iter()
            .map(|entry| (entry.repository.clone(), entry))
            .collect();
        Self(by_repository.into_values().collect())
    }

    pub fn entries(&self) -> &[RepositoryReport] {
        &self.0
    }
}

/// What the hub decided of an agent's report of one repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The agent claimed it, and was granted this new lease.
    Granted(Lease),
    /// The agent holds the lease, which now runs until its new expiry.
    Renewed(Lease),
    /// The agent holds the lease, and it is not renewed: another agent uses
    /// the repository. It runs out at its expiry, and then nobody maintains
    /// the repository until a person makes the hub its owner (§7.3).
    Unrenewed(Lease),
    /// The agent claimed it and was granted nothing.
    Refused(ClaimRefused),
    /// The report asks for no lease (`hub` or `none`). A lease the agent
    /// holds isn't renewed; it ends when the agent releases it or at its
    /// expiry.
    NoClaim,
}

impl ClaimOutcome {
    /// The refusal a machine is shown and told of (`repo.claim_rejected`;
    /// decision 210): another machine holds the lease, or uses the
    /// repository, as a machine held after leaving that reported it does
    /// (#2078). None for a grant, a claim the hub put off, or no claim.
    pub fn refused_for(&self) -> Option<RefusedFor> {
        match self {
            Self::Refused(ClaimRefused::HeldByAnother(holder)) => Some(RefusedFor::HeldBy(*holder)),
            Self::Refused(ClaimRefused::Shared | ClaimRefused::HeldAfterLeaving { .. }) => {
                Some(RefusedFor::Shared)
            }
            Self::Refused(_)
            | Self::Granted(_)
            | Self::Renewed(_)
            | Self::Unrenewed(_)
            | Self::NoClaim => None,
        }
    }

    /// Whether the hub put the claim off for a state of its own: its start
    /// window, recovery mode or recovery hold. What refused the claim
    /// before may still hold, so its refusal is kept as it was, told or not
    /// (decision 210).
    pub fn put_off_by_the_hub(&self) -> bool {
        matches!(
            self,
            Self::Refused(ClaimRefused::Starting | ClaimRefused::Recovering | ClaimRefused::Held)
        )
    }
}

/// A claim the hub refused while what refuses it holds, as a machine is
/// shown it (decision 210), as against one it put off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusedFor {
    /// This machine holds the repository's lease.
    HeldBy(AgentId),
    /// Another machine uses the repository, so only the hub may maintain it.
    Shared,
}

/// Why a claim was granted nothing (`repo.claim_rejected`, §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimRefused {
    /// Another agent holds the repository's lease.
    HeldByAnother(AgentId),
    /// Another agent uses the repository ([`RepositoryReport::shared`]).
    Shared,
    /// The hub has just started, and an agent that used the repository at
    /// the start hasn't reported since ([`StartWindow`]): no repository
    /// changes owner until it has (§7.3, decision 137).
    Starting,
    /// The binding lease is the claimant's, but its report didn't prove it
    /// still holds it: no checked floor at the lease's epoch that it holds
    /// (§7.3, decision 194). It may have released the lease after the
    /// backup a restored hub started from, and another agent been granted
    /// the repository since.
    Unproven,
    /// Every epoch has been given. A hub never gives that many; only a
    /// tampered database could hold the last.
    EpochsSpent,
    /// The hub is in recovery mode: a machine proved a lease above what it
    /// counts, so it grants and renews nothing until a person confirms the
    /// old hub is stopped or gone ([`HubRecovery`](super::HubRecovery),
    /// §7.3, decision 137).
    Recovering,
    /// The hub was recovered onto an empty data folder from its Recovery
    /// Kit, and its recovery hold hasn't run its 7 days and an hour on the
    /// hub's monotonic clock: it grants and renews nothing, so every lease
    /// the dead hub granted has lapsed first. Nothing ends it early, not the
    /// start window nor a person's confirmation (§7.3, decision 185).
    Held,
    /// The claim, while `machine`, which left its previous hub, is held
    /// after leaving until `until` on the hub's clock: that hub's other
    /// machines may still maintain the repository under its leases (§7.3,
    /// I1; #2078). The hub's own claim is refused so while the machine
    /// either reported the repository or hasn't reported since the hold
    /// began; another machine's, while the machine reported it, and a
    /// machine is shown it as another machine using the repository.
    HeldAfterLeaving { machine: AgentId, until: Timestamp },
}

/// What the hub knows of other machines' use of a repository one machine
/// claims (§7.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Others {
    /// Another machine uses it ([`RepositoryReport::shared`]).
    pub shared: bool,
    /// What the holds after leaving that run say of it
    /// ([`held_over`](super::held_over), #2078).
    pub held: Option<HeldOver>,
}

/// Why the hub's own maintenance of a repository may not run now, judged
/// without claiming it (decision 207, #2078).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnRefused {
    /// `machine`, which left its previous hub, is held after leaving until
    /// `until` on the hub's clock, and reported the repository or hasn't
    /// reported since its hold began.
    HeldAfterLeaving { machine: AgentId, until: Timestamp },
    /// Another machine's lease binds the repository.
    HeldBy(AgentId),
}

impl From<HeardHoldAfterLeaving> for OwnRefused {
    /// A hold after leaving refuses the hub's own maintenance whatever
    /// binds, so a caller that reads the hold first answers with it without
    /// reading the registry's ownership.
    fn from(held: HeardHoldAfterLeaving) -> Self {
        Self::HeldAfterLeaving {
            machine: held.agent_id,
            until: held.until,
        }
    }
}

/// A release refused: the agent holds no lease of that epoch, so nothing
/// changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReleaseRefused;

/// The hub's record of one repository's maintenance owner: the last epoch
/// given for it, and the lease given at that epoch until its holder
/// releases it (§7.3, I1). The lease is kept after it stops binding, and a
/// repository removed and reported again keeps its epochs, so they only
/// rise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryOwnership {
    pub repository: RepositoryId,
    pub last_epoch: Option<LeaseEpoch>,
    pub lease: Option<Lease>,
}

impl RepositoryOwnership {
    /// A repository no lease was ever given for.
    pub const fn new(repository: RepositoryId) -> Self {
        Self {
            repository,
            last_epoch: None,
            lease: None,
        }
    }

    /// The lease that binds at `now`, if any.
    pub fn binding(&self, now: Timestamp) -> Option<&Lease> {
        self.lease.as_ref().filter(|lease| lease.binds(now))
    }

    /// Decides `agent`'s report of this repository, which asks for
    /// `request`, at `now`; `shared` when another agent uses it
    /// ([`RepositoryReport::shared`]).
    ///
    /// A claim (`local`) while another agent's lease binds is refused; one
    /// for a repository another agent uses is granted nothing, and its
    /// holder's lease is no longer renewed. Otherwise the holder's lease is
    /// renewed for [`LEASE_LIFE`] from `now`, never to an earlier expiry
    /// than it had, so a hub clock set back can't shorten a lease its holder
    /// was told of; and with no lease binding, a new one is granted at the
    /// next epoch.
    fn claim(
        &mut self,
        agent: AgentId,
        request: Maintenance,
        shared: bool,
        now: Timestamp,
    ) -> ClaimOutcome {
        if request != Maintenance::Local {
            return ClaimOutcome::NoClaim;
        }
        match self.binding(now).copied() {
            Some(lease) if lease.holder != agent => {
                ClaimOutcome::Refused(ClaimRefused::HeldByAnother(lease.holder))
            }
            Some(lease) if shared => ClaimOutcome::Unrenewed(lease),
            Some(lease) => ClaimOutcome::Renewed(self.renew(lease, now)),
            None if shared => ClaimOutcome::Refused(ClaimRefused::Shared),
            None => match self.grant(agent, now) {
                Ok(granted) => ClaimOutcome::Granted(granted),
                Err(why) => ClaimOutcome::Refused(why),
            },
        }
    }

    /// `lease` renewed for [`LEASE_LIFE`] from `now`, never to an earlier
    /// expiry than it had, and kept.
    fn renew(&mut self, lease: Lease, now: Timestamp) -> Lease {
        let renewed = Lease {
            expires_at: lease.expires_at.max(lease_end(now)),
            ..lease
        };
        self.lease = Some(renewed);
        renewed
    }

    /// A new lease for `agent` at the epoch after the last one given, kept;
    /// refused once every epoch was given.
    fn grant(&mut self, agent: AgentId, now: Timestamp) -> Result<Lease, ClaimRefused> {
        let next = match self.last_epoch {
            None => Some(LeaseEpoch::FIRST),
            Some(last) => last.next(),
        };
        let epoch = next.ok_or(ClaimRefused::EpochsSpent)?;
        let granted = Lease {
            holder: agent,
            epoch,
            expires_at: lease_end(now),
        };
        self.last_epoch = Some(epoch);
        self.lease = Some(granted);
        Ok(granted)
    }

    /// Decides a claim once the hub has started, `held` being the epoch of
    /// the lease the claimant's report proved it still holds on this
    /// repository: while `window` holds the repository, a claim with no
    /// lease binding is refused; at any time, the holder's lease is renewed
    /// only when it proved that lease's epoch (decision 194).
    ///
    /// `others` says whether other machines use the repository, and what
    /// the holds after leaving that run say of it (#2078): while a held
    /// machine's report named it, a claim is refused for that hold, the
    /// claimant's own binding lease included, so the hub's answer leaves
    /// the lease out and its holder lets it go, while the registry keeps it
    /// binding until it runs out; while an approved held machine hasn't
    /// reported, a claim with no lease binding is refused as in the start
    /// window.
    pub fn claim_proving(
        &mut self,
        window: &StartWindow,
        agent: AgentId,
        request: Maintenance,
        others: Others,
        held: Option<LeaseEpoch>,
        now: Timestamp,
    ) -> ClaimOutcome {
        if request != Maintenance::Local {
            return ClaimOutcome::NoClaim;
        }
        let reported = match others.held {
            Some(HeldOver::Reported { machine, until }) => {
                Some(ClaimRefused::HeldAfterLeaving { machine, until })
            }
            Some(HeldOver::Awaited) | None => None,
        };
        match (self.binding(now), reported) {
            (Some(lease), Some(refused)) if lease.holder == agent => ClaimOutcome::Refused(refused),
            (Some(lease), _) if lease.holder == agent && held != Some(lease.epoch) => {
                ClaimOutcome::Refused(ClaimRefused::Unproven)
            }
            (None, _)
                if window.holds(&self.repository) || others.held == Some(HeldOver::Awaited) =>
            {
                ClaimOutcome::Refused(ClaimRefused::Starting)
            }
            (None, Some(refused)) => ClaimOutcome::Refused(refused),
            _ => self.claim(agent, request, others.shared, now),
        }
    }

    /// Decides the hub's own claim, `hub` being its own machine ID, as its
    /// own maintenance of this repository starts at `now` (§7.3, I1): the
    /// hub claims through the registry it decides machines' claims in, so
    /// one owner holds the repository and machines' claims see it. A lease
    /// another machine holds refuses it while that lease binds, whether or
    /// not that machine was removed since. The hub's own lease is renewed
    /// for [`LEASE_LIFE`] from `now`, never to an earlier expiry. With no
    /// lease binding, a claim is refused while `window` still waits for one
    /// of `reporters`, the machines whose reports the hub records as having
    /// named this repository or held a lease on it
    /// ([`StartWindow::awaited_by_hub`]); otherwise the hub is granted a new
    /// lease at the next epoch (decision 207).
    ///
    /// Before any of that, while `held`, the hold after leaving of a
    /// machine that reported the repository or hasn't reported since it
    /// began ([`latest_among`](super::latest_among)), the claim is refused
    /// naming that machine and the hold's end, and nothing changes: no
    /// lease is granted or renewed, whoever's binds (#2078).
    ///
    /// Unlike a machine's claim, it isn't refused because other machines
    /// use the repository, as the hub is the owner several machines share
    /// (§7.3, "Owner"), and it proves nothing, as the registry is the hub's
    /// own.
    pub fn claim_by_hub(
        &mut self,
        window: &StartWindow,
        reporters: &BTreeSet<AgentId>,
        held: Option<HeardHoldAfterLeaving>,
        hub: AgentId,
        now: Timestamp,
    ) -> Result<Lease, ClaimRefused> {
        if let Some(held) = held {
            return Err(ClaimRefused::HeldAfterLeaving {
                machine: held.agent_id,
                until: held.until,
            });
        }
        match self.binding(now).copied() {
            Some(lease) if lease.holder != hub => Err(ClaimRefused::HeldByAnother(lease.holder)),
            Some(lease) => Ok(self.renew(lease, now)),
            None if !window.awaited_by_hub(reporters).is_empty() => Err(ClaimRefused::Starting),
            None => self.grant(hub, now),
        }
    }

    /// Whether the hub's own maintenance, `hub` being its own machine ID,
    /// may run on this repository at `now`, judged without claiming it, as
    /// a prune asks at its first delete, renewing nothing (decisions 161 and
    /// 207): refused while `held`, the hold after leaving of a machine that
    /// reported the repository or hasn't reported since it began
    /// ([`latest_among`](super::latest_among), #2078), then while another
    /// machine's lease binds; otherwise the epoch of the hub's own binding
    /// lease, or none when no lease binds.
    pub fn own_maintenance(
        &self,
        held: Option<HeardHoldAfterLeaving>,
        hub: AgentId,
        now: Timestamp,
    ) -> Result<Option<LeaseEpoch>, OwnRefused> {
        if let Some(held) = held {
            return Err(held.into());
        }
        match self.binding(now) {
            None => Ok(None),
            Some(lease) if lease.holder == hub => Ok(Some(lease.epoch)),
            Some(lease) => Err(OwnRefused::HeldBy(lease.holder)),
        }
    }

    /// Ends the lease `agent` holds at `epoch`, at its holder's signed
    /// release (`ReleaseAck`, §7.2), so the repository may be granted again
    /// before the lease runs out. A release by another agent or of another
    /// epoch is refused and changes nothing.
    pub fn release(&mut self, agent: AgentId, epoch: LeaseEpoch) -> Result<(), ReleaseRefused> {
        match self.lease {
            Some(lease) if lease.holder == agent && lease.epoch == epoch => {
                self.lease = None;
                Ok(())
            }
            _ => Err(ReleaseRefused),
        }
    }
}

/// The expiry of a lease granted or renewed at `now`: [`LEASE_LIFE`] later,
/// or the last time there is.
fn lease_end(now: Timestamp) -> Timestamp {
    now.checked_add(LEASE_LIFE).unwrap_or(Timestamp::MAX)
}

#[cfg(test)]
mod properties;
#[cfg(test)]
mod tests;

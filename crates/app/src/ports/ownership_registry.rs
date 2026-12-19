use std::collections::BTreeSet;

use async_trait::async_trait;
use domain::maintenance::{
    ClaimOutcome, ClaimRefused, Heard, HeardHoldAfterLeaving, HubRecovery, Lease, LeaseEpoch,
    ProvenFloor, RefusedFor, ReleaseRefused, RepositoryOwnership, RepositoryReports, StartWindow,
};
use domain::{AgentId, RepositoryId, Timestamp};

use super::StoreError;

/// What the hub decided of one repository in an agent's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimDecision {
    pub repository: RepositoryId,
    pub outcome: ClaimOutcome,
}

/// What became of an agent's report in the registry (#1710).
#[derive(Debug, PartialEq, Eq)]
pub enum ReportKept {
    /// The report's step committed: what was decided of each repository,
    /// and the receipt that says the report is stored.
    Stored(ReportReceipt, Vec<ClaimDecision>),
    /// The machine was removed since the hub read it: nothing was kept or
    /// decided, its floors included.
    MachineGone,
}

/// Proof that a report's step committed. By convention only an adapter
/// builds one, right after its commit, so the hub's mirror of what is
/// stored (the start window's wait) changes only once the store holds the
/// report; the compiler doesn't enforce it, the `OwnershipRegistry`
/// contract and `a_machine_removed_during_its_own_report_is_still_waited_for`
/// do.
#[derive(Debug, PartialEq, Eq)]
pub struct ReportReceipt(());

impl ReportReceipt {
    /// The receipt of a step that has just committed.
    #[must_use]
    pub const fn committed() -> Self {
        Self(())
    }
}

/// A claim refused in a machine's last report, as the hub keeps it
/// (decision 210): why, whether the hub's notification rules were told of
/// it, and its number, given when the claim entered the refusal and never
/// given again, so a refusal entered anew is told of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptRefusal {
    pub machine: AgentId,
    pub repository: RepositoryId,
    pub refused_for: RefusedFor,
    pub told: bool,
    pub number: u64,
}

/// The hub's registry of maintenance owners (technical design §7.3, I1):
/// each repository's [`RepositoryOwnership`], the last report of each
/// approved agent, and every repository each agent, removed or not, has
/// ever reported or held a lease on, kept in its database. Times are the
/// hub's, kept to the millisecond.
#[async_trait]
pub trait OwnershipRegistry: Send + Sync {
    /// Takes `reports` as every repository `agent` uses, in place of its
    /// last report, and decides each with
    /// [`RepositoryOwnership::claim_proving`] in `window` at `now`, with the
    /// epoch `proven` shows it still holds there (`held_epoch`),
    /// shared when another agent's report of it still counts
    /// (`domain::maintenance::report_counts`) or the report says so,
    /// keeping what it decided. Each repository is decided and kept in one
    /// step with the reports it was decided on, so of two claims that
    /// race, one is granted and the other sees it (I1). Each repository it
    /// names joins the agent's [`reporters`](Self::reporters) for good.
    ///
    /// First it hears `proven`, the floors of the report whose proof the
    /// hub checked ([`HubRecovery::hear`]), in the same step: once any
    /// lies above what the hub counts, the hub is in recovery mode, and
    /// every repository is decided with [`HubRecovery::decide`] instead,
    /// changing no ownership, until [`end_recovery`](Self::end_recovery).
    /// So is every repository while `elsewhere`, the hub having started on
    /// another machine than the one its data folder records, whatever its
    /// floors: only the recovery handover ends that (decision 137).
    ///
    /// Each claim it refuses ([`ClaimOutcome::refused_for`]) is kept with the
    /// report. One the agent's last report refused too keeps that refusal's
    /// number and whether it was told; any other enters a refusal under a
    /// new number, untold. A claim the hub put off for a state of its own
    /// ([`ClaimOutcome::put_off_by_the_hub`]) keeps the refusal its last
    /// report kept, as it was (decision 210).
    ///
    /// In the same step, it ends the hub's wait for the agent's first
    /// report since its hold after leaving began, if one is kept, whatever
    /// the report names, an empty one included
    /// ([`holds_after_leaving`](Self::holds_after_leaving), #2078). Then
    /// it decides each claim with what the other machines' holds after
    /// leaving that run say of the repository, given its reporters
    /// (`domain::maintenance::held_over`), both read in that step: a claim
    /// on what a held machine ever reported is refused for its hold, the
    /// claimant's own lease left binding, and while an approved held
    /// machine hasn't reported, a claim with no lease binding is put off.
    ///
    /// Of an agent removed since the hub read it, it keeps nothing, its
    /// floors included, and decides nothing: [`ReportKept::MachineGone`],
    /// never a stored report, whatever the report names (#1710).
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<ReportKept, StoreError>;

    /// Decides the hub's own claim on `repository`, `hub` being its own
    /// machine ID, at `now` in `window`, with
    /// [`RepositoryOwnership::claim_by_hub`] and the repository's
    /// [`reporters`](Self::reporters) as they are in the same step,
    /// keeping what it decided, in the one step [`report`](Self::report)
    /// decides machines' claims in: of the hub's claim and a machine's that
    /// race, one is granted and the other sees its lease (I1, #2027). In
    /// recovery mode, or while `elsewhere`, it is refused with
    /// [`ClaimRefused::Recovering`] and changes nothing.
    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError>;

    /// Keeps that `agent`, which left its previous hub, is held after
    /// leaving until `until` on the hub's clock, as its `Hello` said at
    /// `now` (#2078), in one step: the later of `until` and the end kept
    /// wins, so hearing it again never shortens it. With no hold running
    /// for the agent at `now`, or an end kept that can't be read, `until`
    /// is kept and the hub awaits the agent's next report ([`Heard::New`]).
    /// [`report`](Self::report) ends that wait for its agent, in its own
    /// step. A removed agent's hold is kept too.
    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<Heard, StoreError>;

    /// Ends the hold after leaving kept for `agent`, as its person said
    /// the hub it left is gone (#2078). Ending one no longer kept changes
    /// nothing. Whether one was kept to end.
    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError>;

    /// Every hold after leaving that still runs at `now`, by machine, each
    /// awaited while its machine is approved and hasn't reported since it
    /// began (#2078). [`claim_own`](Self::claim_own) reads them in its own
    /// step, and refuses the hub's claim on a repository while one of a
    /// machine whose reports named it, or an awaited one, runs
    /// ([`latest_among`](domain::maintenance::latest_among)).
    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError>;

    /// The hold after leaving that keeps `hub` from maintaining
    /// `repository` at `now`, if one does (#2078): of the
    /// [`holds_after_leaving`](Self::holds_after_leaving) and the
    /// repository's [`reporters`](Self::reporters), read together in one
    /// step, the one [`latest_among`](domain::maintenance::latest_among)
    /// picks. Read apart, a held machine's `Hello` and its report could
    /// both land between the two reads, and neither would show its hold
    /// (I1). It decides as [`claim_own`](Self::claim_own) does, writing
    /// nothing.
    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<HeardHoldAfterLeaving>, StoreError>;

    /// Every agent whose report ever named `repository`, whatever it asked
    /// for: those the hub's own claim on it may wait for after the hub's
    /// start (decision 207). An agent's entries stay when it is removed:
    /// the start window, not the removal, ends the wait for it.
    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError>;

    /// The floors that hold the hub in recovery mode: none outside it.
    async fn recovery(&self) -> Result<HubRecovery, StoreError>;

    /// Ends recovery mode, at a person's confirmation that the old hub is
    /// stopped or gone: each kept floor is taken with
    /// [`RepositoryOwnership::recover`] and the floors are dropped, in one
    /// step. Whether the hub was in recovery mode.
    async fn end_recovery(&self) -> Result<bool, StoreError>;

    /// Every repository each agent's last report named, however long ago
    /// the hub took it: what the hub's start window waits on (§7.3).
    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError>;

    /// Ends the lease `agent` holds on `repository` at `epoch`
    /// ([`RepositoryOwnership::release`]), in one step.
    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError>;

    /// Every claim the machines' last reports were refused, by machine and
    /// repository: a removed machine's go with it.
    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError>;

    /// Marks told each refusal numbered in `told`, as
    /// [`refusals`](Self::refusals) read it: a refusal since ended, or
    /// entered anew under another number, is left as it is.
    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError>;

    /// The repository's ownership: a new one when no agent ever reported it.
    async fn ownership(&self, repository: &RepositoryId)
    -> Result<RepositoryOwnership, StoreError>;
}

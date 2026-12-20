//! The hub's registry of repository maintenance owners (technical design
//! §7.3, I1; §16, decision 147): an approved agent's report of the
//! repositories it uses is decided at the hub's time, granting, renewing or
//! refusing each lease, and its holder's release ends one early. A pending
//! agent's report changes nothing, so it holds no lease and refuses no other
//! agent's claim (decision 120, "What pending means"). From its start, the
//! hub moves no repository to a new owner until every agent that used it,
//! and every agent approved at the start, has reported, or the start window
//! has passed on its monotonic clock (decisions 137, 157 and 178). A new
//! grant is on the drive's permanent storage before it is given to be
//! signed (decision 178). While the recovery hold runs after a recovery
//! onto an empty data folder, every claim is refused before anything is
//! written, and no start window or confirmation ends it (decision 185).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use domain::fleet::{GENERATION, Hostname};
use domain::maintenance::{
    ClaimOutcome, ClaimRefused, Heard, HeardHoldAfterLeaving, Lease, LeaseEpoch, NoLease,
    OwnRefused, ProvenFloor, ReleaseRefused, ReportedHold, RepositoryReports, StartWindow, Verdict,
};
use domain::planning::Maintenance;
use domain::{AgentId, RepositoryId, SignedDuration, Timestamp};

use crate::ports::{
    AgentRegistry, ClaimDecision, Clock, DriveFlush, KeptRefusal, OwnershipRegistry, ReportKept,
    ReportReceipt, StoreError,
};
use crate::recovery_hold::{CountedHold, HoldStanding};

/// What became of an agent's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reported {
    /// The agent is approved: what the hub decided of each repository.
    Decided(Vec<ClaimDecision>),
    /// The agent is pending, or the hub has no record of it: nothing was
    /// kept or decided.
    NotApproved,
}

/// What the hub answers an agent's `ReposSnapshot` with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Granting {
    /// Every lease the agent holds and claimed, at the hub's `generation`,
    /// decided at `signed_at` on its clock, and the hub's verdict on each
    /// other claim: `RepoGrants`, once signed (decision 210).
    Leases {
        generation: u64,
        signed_at: Timestamp,
        leases: Vec<(RepositoryId, Lease)>,
        verdicts: Vec<(RepositoryId, Verdict)>,
    },
    /// The hub is in recovery mode: it grants and renews nothing, and the
    /// agent keeps what it holds until it runs out (`GrantsWithheld`).
    Withheld,
    /// The hub's recovery hold runs: it grants and renews nothing, and the
    /// agent keeps what it holds until it runs out, as in recovery mode
    /// (`GrantsWithheld`; decision 185).
    Held,
    /// The agent is pending, or the hub has no record of it.
    NotApproved,
}

/// What a person's confirmation that the old hub is stopped or gone came
/// to (decision 137).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryEnd {
    /// The hub was in recovery mode, and no longer is.
    Ended,
    /// The hub wasn't in recovery mode.
    NotRecovering,
    /// The hub started on another machine than the one its data folder
    /// records, so the confirmation changed nothing: only the recovery
    /// handover, which `hub-recover` signs with the recovery seed, ends
    /// its recovery mode.
    NeedsHandover,
}

/// The hub's side of repository ownership. Made once at the hub's start,
/// which opens its start window.
pub struct RepositoryOwners {
    agents: Arc<dyn AgentRegistry>,
    owners: Arc<dyn OwnershipRegistry>,
    clock: Arc<dyn Clock>,
    /// The drive the registry is on, flushed before a new grant goes out.
    drive: Arc<dyn DriveFlush>,
    /// The hub's monotonic time at its start.
    started: SignedDuration,
    /// The start window, once [`open`](Self::open) or the first report
    /// since the start read it.
    window: Mutex<Option<StartWindow>>,
    /// Whether the hub started on another machine than the one its data
    /// folder records: in recovery mode until the recovery handover
    /// records this machine's identifier, at a later start (decision 137).
    elsewhere: bool,
    /// The recovery hold, when the hub keeps one: none, in tests that
    /// don't need it.
    hold: Option<Arc<CountedHold>>,
    /// The machine the hub runs as and its hostname, when the daemon named
    /// it: a refusal its own lease holds names it.
    own: Option<(AgentId, Hostname)>,
}

impl RepositoryOwners {
    pub fn new(
        agents: Arc<dyn AgentRegistry>,
        owners: Arc<dyn OwnershipRegistry>,
        clock: Arc<dyn Clock>,
        drive: Arc<dyn DriveFlush>,
    ) -> Self {
        Self {
            started: clock.monotonic(),
            agents,
            owners,
            clock,
            drive,
            window: Mutex::new(None),
            elsewhere: false,
            hold: None,
            own: None,
        }
    }

    /// The hub as it started on another machine than the one its data
    /// folder records, when `elsewhere`, as the check of the machine
    /// identifier at its start found (decision 137): in recovery mode for
    /// as long as it runs, whatever its floors, and a person's
    /// confirmation doesn't end it.
    #[must_use]
    pub fn on_another_machine(self, elsewhere: bool) -> Self {
        Self { elsewhere, ..self }
    }

    /// The hub that runs as the machine `hub` under `hostname`, so a
    /// refusal of a claim its own lease holds names it (decision 210).
    #[must_use]
    pub fn named(self, hub: AgentId, hostname: Hostname) -> Self {
        Self {
            own: Some((hub, hostname)),
            ..self
        }
    }

    /// The hub under `hold`, its recovery hold since its start, which
    /// refuses every claim while it runs (decision 185).
    #[must_use]
    pub fn with_hold(self, hold: Arc<CountedHold>) -> Self {
        Self {
            hold: Some(hold),
            ..self
        }
    }

    /// Reads the start window now, at the hub's start, so it waits for
    /// every agent approved before the start and none approved since.
    /// Until it is called, the first report since the start reads it.
    pub async fn open(&self) -> Result<(), StoreError> {
        let read = self.read_window().await?;
        self.kept_window().get_or_insert(read);
        Ok(())
    }

    /// Takes `reports` as every repository `agent` uses, with `proven`, the
    /// floors among them whose proof the hub checked, and decides each at
    /// the hub's now when the agent is approved. It flushes nothing, so a
    /// grant it decides mustn't be sent: [`grant`](Self::grant) gives what
    /// is sent.
    pub async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
    ) -> Result<Reported, StoreError> {
        let decided = self
            .decide(agent, reports, proven, self.clock.now(), self.held())
            .await?;
        Ok(decided.map_or(Reported::NotApproved, Reported::Decided))
    }

    /// Decides `reports` as [`report`](Self::report) does, and gives every
    /// lease `agent` then holds and claimed (granted, renewed or left to
    /// run out), decided at the hub's now, for the hub to sign; none for an
    /// agent that isn't approved. A lease it holds on a repository it no
    /// longer claims is left out: it ends at the agent's release or its
    /// expiry. In recovery mode it gives nothing, and the agent keeps what
    /// it holds until it runs out (decision 137); nor while the recovery
    /// hold runs (decision 185).
    pub async fn grant(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
    ) -> Result<Granting, StoreError> {
        let now = self.clock.now();
        let held = self.held();
        let Some(decided) = self.decide(agent, reports, proven, now, held).await? else {
            return Ok(Granting::NotApproved);
        };
        if held {
            return Ok(Granting::Held);
        }
        if self.recovering().await? {
            return Ok(Granting::Withheld);
        }
        let mut given = Vec::new();
        let mut verdicts = Vec::new();
        for decision in decided {
            match decision.outcome {
                ClaimOutcome::Granted(lease) => given.push((decision.repository, lease, true)),
                ClaimOutcome::Renewed(lease) | ClaimOutcome::Unrenewed(lease) => {
                    given.push((decision.repository, lease, false));
                }
                ClaimOutcome::Refused(refused) => {
                    verdicts.push((decision.repository, self.verdict(refused).await?));
                }
                ClaimOutcome::NoClaim => {}
            }
        }
        // A new grant goes out only once the drive holds it, so a power
        // cut can't take back a grant a machine holds. A grant stored but
        // not given, because what follows failed or the call was dropped,
        // never goes out later as a renewal: its agent never held it, so
        // it can't prove it (decision 194).
        if given.iter().any(|(_, _, new)| *new) {
            self.drive.flush().await?;
        }
        Ok(Granting::Leases {
            generation: GENERATION,
            signed_at: now,
            leases: given
                .into_iter()
                .map(|(repository, lease, _)| (repository, lease))
                .collect(),
            verdicts,
        })
    }

    /// The verdict a machine is told of a claim refused for `refused`
    /// (decision 210): refused, naming the holder by its hostname, the hub
    /// by its own and a removed machine by none, or naming none when other
    /// machines use the repository, a machine held after leaving that
    /// reported it among them (#2078); deferred while the hub can't decide.
    async fn verdict(&self, refused: ClaimRefused) -> Result<Verdict, StoreError> {
        Ok(match refused {
            ClaimRefused::HeldByAnother(holder) => Verdict::Refused {
                held_by: self.hostname(holder).await?,
            },
            // Other machines use the repository: a machine still held after
            // leaving its previous hub reported it, so its hold refuses
            // another machine's claim (#2078).
            ClaimRefused::Shared | ClaimRefused::HeldAfterLeaving { .. } => {
                Verdict::Refused { held_by: None }
            }
            ClaimRefused::Starting
            | ClaimRefused::Unproven
            | ClaimRefused::EpochsSpent
            | ClaimRefused::Recovering
            | ClaimRefused::Held => Verdict::Deferred,
        })
    }

    /// Each claim the machines' last reports were refused and that wasn't
    /// told yet (decision 210).
    pub(crate) async fn untold_refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        let mut refusals = self.owners.refusals().await?;
        refusals.retain(|refusal| !refusal.told);
        Ok(refusals)
    }

    /// Every claim the machines' last reports were refused, told or not
    /// (decision 210).
    pub(crate) async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        self.owners.refusals().await
    }

    /// Marks told each refusal numbered in `told`.
    pub(crate) async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.owners.refusals_told(told).await
    }

    /// The hostname of the machine `agent`, the hub's own when it runs as
    /// it; none for a machine removed since.
    pub(crate) async fn hostname(&self, agent: AgentId) -> Result<Option<Hostname>, StoreError> {
        if let Some((hub, hostname)) = &self.own
            && *hub == agent
        {
            return Ok(Some(hostname.clone()));
        }
        Ok(self
            .agents
            .agent(agent)
            .await?
            .map(|record| record.hostname))
    }

    /// The lease that binds `repository` at `now`, if any (decision 210).
    pub(crate) async fn binding_lease(
        &self,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<Lease>, StoreError> {
        Ok(self
            .owners
            .ownership(repository)
            .await?
            .binding(now)
            .copied())
    }

    /// Whether the hub is in recovery mode (decision 137): it started on
    /// another machine, or a machine proved a floor above its count.
    pub async fn recovering(&self) -> Result<bool, StoreError> {
        Ok(self.elsewhere || self.owners.recovery().await?.is_on())
    }

    /// Whether only the recovery handover, `hub-recover`, ends recovery
    /// mode: the hub started on another machine than its data folder
    /// records, where a person's confirmation changes nothing (decision
    /// 137).
    pub fn needs_handover(&self) -> bool {
        self.elsewhere
    }

    /// Ends recovery mode, at a person's confirmation that the old hub is
    /// stopped or gone: each counter rises to the floor proved for it, and
    /// a lease still held at it is its holder's again. On another machine
    /// the confirmation changes nothing: only the recovery handover, which
    /// `hub-recover` signs, ends recovery mode there (decision 137).
    pub async fn end_recovery(&self) -> Result<RecoveryEnd, StoreError> {
        if self.elsewhere {
            return Ok(RecoveryEnd::NeedsHandover);
        }
        Ok(if self.owners.end_recovery().await? {
            RecoveryEnd::Ended
        } else {
            RecoveryEnd::NotRecovering
        })
    }

    /// What the hub decided of `reports` at `now`, when `agent` is approved.
    /// While the recovery hold runs, each claim is refused and nothing is
    /// written: no report is kept, and no lease granted or renewed.
    async fn decide(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: domain::Timestamp,
        held: bool,
    ) -> Result<Option<Vec<ClaimDecision>>, StoreError> {
        match self.agents.agent(agent).await? {
            Some(record) if !record.is_pending() => {
                if held {
                    return Ok(Some(refused_while_held(reports)));
                }
                let window = self.window(agent).await?;
                match self
                    .owners
                    .report(agent, reports, proven, now, &window, self.elsewhere)
                    .await?
                {
                    ReportKept::Stored(receipt, decided) => {
                        self.heard(agent, &receipt);
                        Ok(Some(decided))
                    }
                    // Removed since it was read: nothing was stored, so the
                    // window still waits for it, and it is answered as a
                    // machine the hub doesn't approve (#1710).
                    ReportKept::MachineGone => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }

    /// Whether the recovery hold runs now (decision 185).
    fn held(&self) -> bool {
        self.hold.as_ref().is_some_and(|hold| hold.holds())
    }

    /// How the recovery hold stands now: none on a hub that keeps none.
    pub fn hold(&self) -> HoldStanding {
        self.hold
            .as_ref()
            .map_or(HoldStanding::None, |hold| hold.standing())
    }

    /// The start window as `agent`'s report finds it: the one
    /// [`open`](Self::open) read, or read from the registry at the first
    /// report since the start, holding nothing once its time has passed,
    /// and waiting for `agent` no more in this copy only. The kept window
    /// stops waiting for it once its report is stored, so a report that
    /// fails, or is dropped, opens nothing.
    async fn window(&self, agent: AgentId) -> Result<StartWindow, StoreError> {
        let read = if self.kept_window().is_none() {
            Some(self.read_window().await?)
        } else {
            None
        };
        let since_start = self.clock.monotonic().saturating_sub(self.started);
        let mut window = {
            let mut kept = self.kept_window();
            let window = kept.get_or_insert_with(|| read.unwrap_or_default());
            window.pass(since_start);
            window.clone()
        };
        window.heard(agent);
        Ok(window)
    }

    /// The start window as the registries hold it now: every repository
    /// each agent's last report named, and every approved agent.
    async fn read_window(&self) -> Result<StartWindow, StoreError> {
        let approved = self
            .agents
            .agents()
            .await?
            .into_iter()
            .filter(|record| !record.is_pending())
            .map(|record| record.agent_id);
        Ok(StartWindow::new(
            self.owners.reported_uses().await?,
            approved,
        ))
    }

    /// `agent`'s report is stored, as its receipt proves: the kept window
    /// waits for it no more (#1710).
    fn heard(&self, agent: AgentId, _stored: &ReportReceipt) {
        if let Some(window) = self.kept_window().as_mut() {
            window.heard(agent);
        }
    }

    fn kept_window(&self) -> MutexGuard<'_, Option<StartWindow>> {
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The hub's own claim on `repository`, `hub` being its own machine ID,
    /// as its own maintenance of the repository starts (§7.3, I1; #2027):
    /// decided at the hub's now in its start window, in the registry's one
    /// step with machines' claims, so of the hub and a machine only one
    /// holds the repository, and machines' claims see the hub's lease. The
    /// epoch of the lease the hub then holds, or why not: another machine
    /// holds it (named by its hostname, or a removed machine), the start
    /// window still waits for machines whose reports named it (named by
    /// their hostnames; decision 207), or the hub is in recovery mode or
    /// under its recovery hold.
    pub async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
    ) -> Result<Result<LeaseEpoch, NoLease>, StoreError> {
        if self.held() {
            return Ok(Err(NoLease::RecoveryHold));
        }
        let window = self.window(hub).await?;
        let decided = self
            .owners
            .claim_own(hub, repository, self.clock.now(), &window, self.elsewhere)
            .await?;
        Ok(match decided {
            Ok(lease) => Ok(lease.epoch),
            Err(ClaimRefused::HeldByAnother(holder)) => Err(self.held_by(holder).await?),
            Err(ClaimRefused::Starting) => Err(self.starting(repository, &window).await?),
            Err(ClaimRefused::Recovering) => Err(NoLease::HubRecovering),
            Err(ClaimRefused::Held) => Err(NoLease::RecoveryHold),
            Err(ClaimRefused::HeldAfterLeaving { machine, until }) => {
                Err(NoLease::HeldForMachineThatLeft {
                    machine: self.known_as(machine).await?,
                    until,
                })
            }
            Err(
                refused @ (ClaimRefused::Shared
                | ClaimRefused::Unproven
                | ClaimRefused::EpochsSpent),
            ) => {
                return Err(StoreError::Corrupt {
                    detail: format!(
                        "the registry refused the hub's own claim as {refused:?}, which only a \
                         tampered database holds"
                    ),
                });
            }
        })
    }

    /// Keeps that `agent`, which left its previous hub, is held after
    /// leaving as its `Hello` told: until `held` from the hub's now, the
    /// later end winning (#2078). The drive is flushed before this
    /// returns, whether or not the end kept changed, so a `Welcome` signed
    /// after it never answers a hold a power cut could take back, even one
    /// whose first flush failed. What hearing it did.
    pub async fn hear_hold(&self, agent: AgentId, held: ReportedHold) -> Result<Heard, StoreError> {
        let now = self.clock.now();
        let heard = self
            .owners
            .hear_hold_after_leaving(agent, held.until(now), now)
            .await?;
        self.drive.flush().await?;
        Ok(heard)
    }

    /// Ends the hold after leaving kept for `agent`, as its person said
    /// the hub it left is gone (#2078). The drive is flushed before this
    /// returns, whether or not a hold was still kept to end, so a power
    /// cut doesn't bring back a hold the machine was told had ended, even
    /// one whose first flush failed. Whether a hold was kept to end.
    pub async fn end_hold(&self, agent: AgentId) -> Result<bool, StoreError> {
        let ended = self.owners.end_hold_after_leaving(agent).await?;
        self.drive.flush().await?;
        Ok(ended)
    }

    /// Every hold after leaving the hub keeps that still runs at `now`, by
    /// machine, as its Machines page lists them (#2078).
    pub async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
        self.owners.holds_after_leaving(now).await
    }

    /// Whether [`claim_own`](Self::claim_own) would grant the hub
    /// `repository` now, judged without claiming it or writing anything, as
    /// an assessment asks before the run takes its slot (decision 207): the
    /// epoch of the hub's own lease when one binds, `None` when the hub
    /// would be granted a new one, and otherwise refused as the claim
    /// would be. The claim itself, in the slot, may still be refused.
    pub async fn would_claim(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
    ) -> Result<Result<Option<LeaseEpoch>, NoLease>, StoreError> {
        if self.held() {
            return Ok(Err(NoLease::RecoveryHold));
        }
        let judged = self.own_lease(hub, repository).await?;
        if !matches!(judged, Ok(None)) {
            return Ok(judged);
        }
        let window = self.window(hub).await?;
        let reporters = self.owners.reporters(repository).await?;
        if window.awaited_by_hub(&reporters).is_empty() {
            return Ok(Ok(None));
        }
        Ok(Err(self.starting(repository, &window).await?))
    }

    /// Whether the hub's own maintenance may run on `repository` now,
    /// judged without claiming it: the epoch of the hub's own lease when it
    /// holds one, `None` when no lease binds, and refused while the hub is
    /// in recovery mode, while a machine whose reports named the
    /// repository, or one approved that hasn't reported since, is held
    /// after leaving its previous hub (#2078), or while another machine's
    /// lease binds, naming it. A prune asks it at its first delete, as a
    /// machine asks of its lease, renewing nothing (decision 161).
    pub async fn own_lease(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
    ) -> Result<Result<Option<LeaseEpoch>, NoLease>, StoreError> {
        if self.recovering().await? {
            return Ok(Err(NoLease::HubRecovering));
        }
        let now = self.clock.now();
        // The holds and the repository's reporters are read together, in
        // one step: read apart, a held machine's `Hello` and its report
        // could both land between the two reads, and neither read would
        // show its hold (I1).
        let held = self
            .owners
            .hold_after_leaving_over(hub, repository, now)
            .await?;
        // A hold refuses whatever binds, so the registry's ownership is read
        // only when none runs: a hold still refuses as the hold when that
        // read would fail.
        let judged = match held {
            Some(held) => Err(OwnRefused::from(held)),
            None => self
                .owners
                .ownership(repository)
                .await?
                .own_maintenance(None, hub, now),
        };
        Ok(match judged {
            Ok(epoch) => Ok(epoch),
            Err(OwnRefused::HeldAfterLeaving { machine, until }) => {
                Err(NoLease::HeldForMachineThatLeft {
                    machine: self.known_as(machine).await?,
                    until,
                })
            }
            Err(OwnRefused::HeldBy(holder)) => Err(self.held_by(holder).await?),
        })
    }

    /// When the hub's own lease on `repository` ends, `hub` being its own
    /// machine ID, while the hub holds one that binds now and its own
    /// maintenance may run under it ([`Self::own_lease`]): a backup of the
    /// hub's then takes its deadline from the hub's `keep-delete`, until
    /// then (#2185). None when it holds none, nobody holding it included,
    /// as a machine may be granted it at any time.
    pub async fn own_lease_end(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
    ) -> Result<Option<Timestamp>, StoreError> {
        if self.held() || !matches!(self.own_lease(hub, repository).await?, Ok(Some(_))) {
            return Ok(None);
        }
        let now = self.clock.now();
        Ok(self
            .owners
            .ownership(repository)
            .await?
            .binding(now)
            .filter(|lease| lease.holder == hub && now < lease.expires_at)
            .map(|lease| lease.expires_at))
    }

    /// Why the hub's own maintenance waits for `holder`'s lease: named by
    /// its hostname, or as a removed machine when the hub has no record of
    /// it, whose lease binds until it runs out (I1).
    async fn held_by(&self, holder: AgentId) -> Result<NoLease, StoreError> {
        Ok(match self.agents.agent(holder).await? {
            Some(record) => NoLease::HeldBy {
                machine: record.hostname.as_str().to_owned(),
            },
            None => NoLease::HeldByRemoved,
        })
    }

    /// Why the hub's own claim on `repository` waits in `window`: the
    /// hostnames of the machines whose reports named it that haven't
    /// reported since the start, a machine removed since named by the
    /// hostname its tombstone keeps (decision 207).
    async fn starting(
        &self,
        repository: &RepositoryId,
        window: &StartWindow,
    ) -> Result<NoLease, StoreError> {
        let reporters = self.owners.reporters(repository).await?;
        let mut machines = Vec::new();
        for agent in window.awaited_by_hub(&reporters) {
            machines.extend(self.known_as(agent).await?);
        }
        Ok(NoLease::HubStarting { machines })
    }

    /// The hostname of the machine `agent`, a machine removed since named
    /// by the hostname its tombstone keeps; none when the hub has no record
    /// of it.
    async fn known_as(&self, agent: AgentId) -> Result<Option<String>, StoreError> {
        let hostname = match self.agents.agent(agent).await? {
            Some(record) => Some(record.hostname),
            None => self
                .agents
                .tombstone(agent)
                .await?
                .map(|kept| kept.hostname),
        };
        Ok(hostname.map(|hostname| hostname.as_str().to_owned()))
    }

    /// Ends the lease `agent` holds on `repository` at `epoch`, at its
    /// signed release.
    pub async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.owners.release(agent, repository, epoch).await
    }
}

/// What the hub decides of `reports` while its recovery hold runs: each
/// claim refused as held, and every other report claims nothing (decision
/// 185).
fn refused_while_held(reports: &RepositoryReports) -> Vec<ClaimDecision> {
    reports
        .entries()
        .iter()
        .map(|report| ClaimDecision {
            repository: report.repository.clone(),
            outcome: match report.request {
                Maintenance::Local => ClaimOutcome::Refused(ClaimRefused::Held),
                Maintenance::Hub | Maintenance::None => ClaimOutcome::NoClaim,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests;

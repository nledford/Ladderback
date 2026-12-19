use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use domain::fleet::{AgentStatus, Leaving};
use domain::maintenance::{
    ClaimRefused, Heard, HeardHoldAfterLeaving, HubRecovery, Lease, LeaseEpoch, Others,
    ProvenFloor, RefusedFor, ReleaseRefused, RepositoryOwnership, RepositoryReport,
    RepositoryReports, StartWindow, held_epoch, held_over, latest_among, report_counts,
};
use domain::{AgentId, RepositoryId, Timestamp};

use crate::ports::{
    AgentRegistry, ClaimDecision, KeptRefusal, OwnershipRegistry, ReportKept, ReportReceipt,
    StoreError,
};

/// The hub's registry of maintenance owners in memory, for use-case tests
/// and acceptance scenarios: one instance stands for one database. One lock
/// covers a whole report, so reports that race are decided one after the
/// other, as the store's transactions are.
#[derive(Default)]
pub struct InMemoryOwnershipRegistry {
    kept: Mutex<Kept>,
    agents: Agents,
    /// Whether the next report's machine is removed as the report starts.
    remove_next: AtomicBool,
}

/// The registry of machines a hub's own registry reads whether a machine
/// is approved from, as the store joins its machines; none, and no
/// machine is approved.
#[derive(Clone, Default)]
struct Agents(Option<Arc<dyn AgentRegistry>>);

impl Agents {
    /// The machines a person has approved, as the agent registry reads
    /// now.
    async fn approved(&self) -> Result<BTreeSet<AgentId>, StoreError> {
        let Some(agents) = &self.0 else {
            return Ok(BTreeSet::new());
        };
        Ok(agents
            .agents()
            .await?
            .into_iter()
            .filter(|agent| matches!(agent.status, AgentStatus::Approved { .. }))
            .map(|agent| agent.agent_id)
            .collect())
    }
}

#[derive(Clone, Debug, Default)]
struct Kept {
    owners: BTreeMap<RepositoryId, RepositoryOwnership>,
    /// Each agent's last report, and when the hub took it.
    reports: BTreeMap<AgentId, (Vec<RepositoryReport>, Timestamp)>,
    /// Every repository each agent has ever reported, a removed one's
    /// included.
    reporters: BTreeMap<RepositoryId, BTreeSet<AgentId>>,
    /// The floors that hold the hub in recovery mode.
    recovery: HubRecovery,
    /// The claims each agent's last report was refused.
    refusals: BTreeMap<(AgentId, RepositoryId), Refusal>,
    /// The number the last refusal entered was given.
    last_refusal: u64,
    /// Each machine's hold after leaving, as heard: when it ends, on the
    /// hub's clock, and whether the machine reported since it began.
    holds: BTreeMap<AgentId, HoldKept>,
}

/// A hold after leaving as kept.
#[derive(Clone, Copy, Debug)]
struct HoldKept {
    until: Timestamp,
    reported: bool,
}

impl Kept {
    /// Every hold that runs at `now`, each awaited while its machine is
    /// among `approved` and hasn't reported since it began.
    fn holds(&self, approved: &BTreeSet<AgentId>, now: Timestamp) -> Vec<HeardHoldAfterLeaving> {
        self.holds
            .iter()
            .map(|(agent, hold)| HeardHoldAfterLeaving {
                agent_id: *agent,
                until: hold.until,
                awaited: !hold.reported && approved.contains(agent),
            })
            .filter(|hold| hold.holds(now))
            .collect()
    }
}

/// A refusal as kept: why, whether it was told, and its number.
#[derive(Clone, Copy, Debug)]
struct Refusal {
    refused_for: RefusedFor,
    told: bool,
    number: u64,
}

impl InMemoryOwnershipRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The registry as it asks `agents` whether a machine is approved, as
    /// the store reads its machines: only an approved machine's hold after
    /// leaving awaits its report (#2078).
    #[must_use]
    pub fn with_agents(self, agents: Arc<dyn AgentRegistry>) -> Self {
        Self {
            agents: Agents(Some(agents)),
            ..self
        }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy of everything this registry holds now, as a backup of the
    /// hub's database holds it: restoring the backup is opening the copy.
    pub fn backup(&self) -> Self {
        Self {
            kept: Mutex::new(self.kept().clone()),
            agents: self.agents.clone(),
            remove_next: AtomicBool::new(false),
        }
    }

    /// Removes the machine whose report comes next from the agent
    /// registry, and forgets its last report, as that report starts: a
    /// person removing it after the hub read it as approved (#1710).
    pub fn removes_at_next_report(&self) {
        self.remove_next.store(true, Ordering::SeqCst);
    }

    /// Removes `agent` as a person does, when told to at its report.
    async fn remove_if_told(&self, agent: AgentId, now: Timestamp) -> Result<(), StoreError> {
        if !self.remove_next.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        if let Some(agents) = &self.agents.0
            && let Some(record) = agents.agent(agent).await?
        {
            agents
                .remove(agent, record.key, Leaving::Removed, now)
                .await?
                .map_err(|refused| StoreError::Corrupt {
                    detail: format!("the removal was refused: {refused:?}"),
                })?;
        }
        self.forget(agent);
        Ok(())
    }

    /// Forgets `agent`'s last report and its refusals, as the store does
    /// when a person removes it: it stays a reporter of what it reported,
    /// and a lease it holds stays, binding until it runs out (I1, decision
    /// 207).
    pub fn forget(&self, agent: AgentId) {
        let mut kept = self.kept();
        kept.reports.remove(&agent);
        kept.refusals.retain(|(machine, _), _| *machine != agent);
    }
}

#[async_trait]
impl OwnershipRegistry for InMemoryOwnershipRegistry {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<ReportKept, StoreError> {
        self.remove_if_told(agent, now).await?;
        // A machine the agent registry no longer knows was removed since the
        // hub read it: nothing is kept, as the store's foreign key refuses it.
        if let Some(agents) = &self.agents.0
            && agents.agent(agent).await?.is_none()
        {
            return Ok(ReportKept::MachineGone);
        }
        // The approved machines are read first, as `claim_own` reads them;
        // the holds after leaving and the reporters under the one lock.
        let approved = self.agents.approved().await?;
        let mut kept = self.kept();
        // The agent's report ends the hub's wait for it, its hold after
        // leaving's (#2078).
        if let Some(hold) = kept.holds.get_mut(&agent) {
            hold.reported = true;
        }
        let held_after_leaving = kept.holds(&approved, now);
        let Kept {
            owners,
            reports: taken,
            reporters,
            recovery,
            refusals,
            last_refusal,
            ..
        } = &mut *kept;
        // Elsewhere, every repository is decided as in recovery mode, and
        // no floor is kept for it.
        let heard = if elsewhere { &[][..] } else { proven };
        for floor in heard {
            let ownership = owners
                .get(&floor.repository)
                .cloned()
                .unwrap_or_else(|| RepositoryOwnership::new(floor.repository.clone()));
            recovery.hear(&ownership, floor);
        }
        taken.insert(agent, (reports.entries().to_vec(), now));
        for entry in reports.entries() {
            reporters
                .entry(entry.repository.clone())
                .or_default()
                .insert(agent);
        }
        let none = BTreeSet::new();
        let decided: Vec<ClaimDecision> = reports
            .entries()
            .iter()
            .map(|entry| {
                if elsewhere || recovery.is_on() {
                    return ClaimDecision {
                        repository: entry.repository.clone(),
                        outcome: recovery.decide(entry.request),
                    };
                }
                let others_report = taken.iter().any(|(other, (entries, at))| {
                    *other != agent
                        && report_counts(*at, now)
                        && entries.iter().any(|e| e.repository == entry.repository)
                });
                let outcome = owners
                    .entry(entry.repository.clone())
                    .or_insert_with(|| RepositoryOwnership::new(entry.repository.clone()))
                    .claim_proving(
                        window,
                        agent,
                        entry.request,
                        Others {
                            shared: entry.shared(others_report),
                            held: held_over(
                                &held_after_leaving,
                                reporters.get(&entry.repository).unwrap_or(&none),
                                agent,
                                now,
                            ),
                        },
                        held_epoch(proven, &entry.repository),
                        now,
                    );
                ClaimDecision {
                    repository: entry.repository.clone(),
                    outcome,
                }
            })
            .collect();
        // A claim refused again keeps its refusal's number and whether it
        // was told, and one the hub put off keeps its refusal as it was
        // (decision 210).
        let (before, others): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(refusals)
            .into_iter()
            .partition(|((machine, _), _)| *machine == agent);
        *refusals = others;
        for decision in &decided {
            let key = (agent, decision.repository.clone());
            let was = before.get(&key);
            let kept = match (decision.outcome.refused_for(), was) {
                (Some(refused_for), Some(was)) => Refusal {
                    refused_for,
                    ..*was
                },
                (Some(refused_for), None) => {
                    *last_refusal = last_refusal.checked_add(1).ok_or(StoreError::Corrupt {
                        detail: "every refusal number was given".to_owned(),
                    })?;
                    Refusal {
                        refused_for,
                        told: false,
                        number: *last_refusal,
                    }
                }
                (None, Some(was)) if decision.outcome.put_off_by_the_hub() => *was,
                (None, _) => continue,
            };
            refusals.insert(key, kept);
        }
        Ok(ReportKept::Stored(ReportReceipt::committed(), decided))
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        // The approved machines are read first, as the store reads them in
        // the claim's own transaction.
        let approved = self.agents.approved().await?;
        let mut kept = self.kept();
        if elsewhere || kept.recovery.is_on() {
            return Ok(Err(ClaimRefused::Recovering));
        }
        let held_after_leaving = kept.holds(&approved, now);
        let Kept {
            owners, reporters, ..
        } = &mut *kept;
        let reporters = reporters.get(repository).cloned().unwrap_or_default();
        let held = latest_among(&held_after_leaving, &reporters, hub, now);
        Ok(owners
            .entry(repository.clone())
            .or_insert_with(|| RepositoryOwnership::new(repository.clone()))
            .claim_by_hub(window, &reporters, held, hub, now))
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<Heard, StoreError> {
        let mut kept = self.kept();
        let running = kept
            .holds
            .get(&agent)
            .map(|hold| hold.until)
            .filter(|end| now < *end);
        let (heard, kept_until) = match running {
            Some(end) if until > end => (Heard::Extended, until),
            Some(end) => (Heard::Unchanged, end),
            None => (Heard::New, until),
        };
        let hold = kept.holds.entry(agent).or_insert(HoldKept {
            until,
            reported: false,
        });
        hold.until = kept_until;
        if heard == Heard::New {
            hold.reported = false;
        }
        Ok(heard)
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        Ok(self.kept().holds.remove(&agent).is_some())
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
        let approved = self.agents.approved().await?;
        Ok(self.kept().holds(&approved, now))
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<HeardHoldAfterLeaving>, StoreError> {
        // The approved machines are read first, as `claim_own` reads them;
        // the holds and the reporters under the one lock.
        let approved = self.agents.approved().await?;
        let kept = self.kept();
        let holds = kept.holds(&approved, now);
        let none = BTreeSet::new();
        let reporters = kept.reporters.get(repository).unwrap_or(&none);
        Ok(latest_among(&holds, reporters, hub, now))
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        Ok(self
            .kept()
            .reporters
            .get(repository)
            .cloned()
            .unwrap_or_default())
    }

    async fn recovery(&self) -> Result<HubRecovery, StoreError> {
        Ok(self.kept().recovery.clone())
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        let mut kept = self.kept();
        let recovery = std::mem::take(&mut kept.recovery);
        for floor in recovery.floors() {
            kept.owners
                .entry(floor.repository.clone())
                .or_insert_with(|| RepositoryOwnership::new(floor.repository.clone()))
                .recover(floor);
        }
        Ok(recovery.is_on())
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        Ok(self
            .kept()
            .reports
            .iter()
            .flat_map(|(agent, (entries, _))| {
                entries
                    .iter()
                    .map(|entry| (*agent, entry.repository.clone()))
            })
            .collect())
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        Ok(self
            .kept()
            .owners
            .get_mut(repository)
            .map_or(Err(ReleaseRefused), |owner| owner.release(agent, epoch)))
    }

    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        Ok(self
            .kept()
            .refusals
            .iter()
            .map(|((machine, repository), refusal)| KeptRefusal {
                machine: *machine,
                repository: repository.clone(),
                refused_for: refusal.refused_for,
                told: refusal.told,
                number: refusal.number,
            })
            .collect())
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        let mut kept = self.kept();
        for refusal in kept.refusals.values_mut() {
            if told.contains(&refusal.number) {
                refusal.told = true;
            }
        }
        Ok(())
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        Ok(self
            .kept()
            .owners
            .get(repository)
            .cloned()
            .unwrap_or_else(|| RepositoryOwnership::new(repository.clone())))
    }
}

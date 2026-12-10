use std::sync::{Mutex, PoisonError};

use domain::maintenance::{Heard, HeardHoldAfterLeaving, ReportedHold};

use super::*;
use crate::ports::DriveFlush;

const THREE_DAYS: u64 = 3 * 24 * 3600;

fn three_days() -> ReportedHold {
    ReportedHold {
        held_for_secs: THREE_DAYS,
        hub: None,
    }
}

fn days_from(now: Timestamp, days: i64) -> Timestamp {
    now.checked_add(SignedDuration::from_hours(days * 24))
        .unwrap()
}

/// A hub on `registry`, which asks `agents` whether a machine is approved.
fn hub_asking(
    agents: &Arc<InMemoryAgentRegistry>,
    clock: &Arc<FakeClock>,
) -> (RepositoryOwners, Arc<InMemoryOwnershipRegistry>) {
    let registry = Arc::new(InMemoryOwnershipRegistry::new().with_agents(agents.clone()));
    (
        hub_of(agents.clone(), registry.clone(), clock.clone()),
        registry,
    )
}

/// The hub's claim, its assessment and a prune's first delete are each
/// refused with `refused`, and no epoch of `repository` was given.
async fn all_refused(
    hub: &RepositoryOwners,
    registry: &InMemoryOwnershipRegistry,
    repository: &RepositoryId,
    refused: &NoLease,
) {
    assert_eq!(
        hub.would_claim(the_hub(), repository).await.unwrap(),
        Err(refused.clone()),
        "the assessment"
    );
    assert_eq!(
        hub.own_lease(the_hub(), repository).await.unwrap(),
        Err(refused.clone()),
        "a prune's first delete"
    );
    assert_eq!(
        hub.claim_own(the_hub(), repository).await.unwrap(),
        Err(refused.clone()),
        "the claim"
    );
    assert_eq!(
        registry.ownership(repository).await.unwrap().last_epoch,
        None,
        "no epoch was given"
    );
}

/// While a machine that reported the repository is held after leaving its
/// previous hub, the hub's own claim, its assessment and a prune's first
/// delete are refused, naming the machine by its hostname and when the
/// hold ends on the hub's clock (I1, #2078).
#[tokio::test]
async fn i1_the_hubs_own_maintenance_is_refused_while_a_machine_that_reported_it_is_held() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let (hub, registry) = hub_asking(&agents, &clock);
    hub.open().await.unwrap();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.hear_hold(laptop, three_days()).await.unwrap(),
        Heard::New
    );
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    let refused = NoLease::HeldForMachineThatLeft {
        machine: Some("machine-1".to_owned()),
        until: days_from(clock.now(), 3),
    };
    all_refused(&hub, &registry, &photos(), &refused).await;
    clock.advance(SignedDuration::from_hours(3 * 24));
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Ok(LeaseEpoch::FIRST),
        "granted once the hold has run"
    );
}

/// Until an approved machine held after leaving reports, the hub can't
/// know which repositories it uses: its own maintenance of every one is
/// refused, naming the machine; its report ends that (I1, #2078).
#[tokio::test]
async fn i1_until_a_held_machine_reports_the_hubs_own_maintenance_of_any_repository_is_refused() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let (hub, registry) = hub_asking(&agents, &clock);
    hub.open().await.unwrap();
    let other = RepositoryId::parse(&"b".repeat(64)).unwrap();
    assert_eq!(
        hub.hear_hold(laptop, three_days()).await.unwrap(),
        Heard::New
    );
    let refused = NoLease::HeldForMachineThatLeft {
        machine: Some("machine-1".to_owned()),
        until: days_from(clock.now(), 3),
    };
    all_refused(&hub, &registry, &other, &refused).await;
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.would_claim(the_hub(), &other).await.unwrap(),
        Ok(None),
        "a repository it didn't report, once it reported"
    );
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(refused),
        "what it reported stays held"
    );
}

/// A refusal for a held machine names it by its hostname, a removed
/// machine by the hostname its tombstone keeps, and one the hub has no
/// record of by none (#2078).
#[tokio::test]
async fn a_refusal_for_a_held_machine_names_its_hostname_its_tombstones_or_none() {
    use crate::ports::AgentRegistry as _;

    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let (hub, registry) = hub_asking(&agents, &clock);
    hub.open().await.unwrap();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    hub.hear_hold(laptop, three_days()).await.unwrap();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    let removed = agents
        .remove(
            laptop,
            PublicKey::from_bytes([1; 32]).unwrap(),
            domain::fleet::Leaving::Removed,
            clock.now(),
        )
        .await
        .unwrap();
    assert!(removed.is_ok(), "{removed:?}");
    registry.forget(laptop);
    let until = days_from(clock.now(), 3);
    all_refused(
        &hub,
        &registry,
        &photos(),
        &NoLease::HeldForMachineThatLeft {
            machine: Some("machine-1".to_owned()),
            until,
        },
    )
    .await;

    let unknown = AgentId::from_uuid(Uuid::from_u128(0x77));
    let other = RepositoryId::parse(&"b".repeat(64)).unwrap();
    let names_other = RepositoryReports::new([RepositoryReport {
        repository: other.clone(),
        request: Maintenance::Hub,
        holds_other_agents_snapshots: false,
        floor: None,
    }]);
    let window = StartWindow::default();
    registry
        .report(unknown, &names_other, &[], clock.now(), &window, false)
        .await
        .unwrap();
    registry
        .hear_hold_after_leaving(unknown, until, clock.now())
        .await
        .unwrap();
    registry
        .report(unknown, &names_other, &[], clock.now(), &window, false)
        .await
        .unwrap();
    all_refused(
        &hub,
        &registry,
        &other,
        &NoLease::HeldForMachineThatLeft {
            machine: None,
            until,
        },
    )
    .await;
}

/// Saying the hub a machine left is gone ends the hold the hub keeps for
/// it: its own maintenance is decided as before (#2078).
#[tokio::test]
async fn an_ended_hold_lets_the_hub_maintain_again() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let (hub, _) = hub_asking(&agents, &clock);
    hub.open().await.unwrap();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    hub.hear_hold(laptop, three_days()).await.unwrap();
    hub.end_hold(laptop).await.unwrap();
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Ok(LeaseEpoch::FIRST)
    );
}

/// The hub's registry in memory as a power cut finds it: what it held at
/// its last flush, and nothing written since.
struct PowerCut {
    live: Mutex<Arc<InMemoryOwnershipRegistry>>,
    durable: Mutex<Arc<InMemoryOwnershipRegistry>>,
    flushed: Mutex<usize>,
}

impl PowerCut {
    fn new(registry: InMemoryOwnershipRegistry) -> Self {
        let durable = Arc::new(registry.backup());
        Self {
            live: Mutex::new(Arc::new(registry)),
            durable: Mutex::new(durable),
            flushed: Mutex::new(0),
        }
    }

    fn live(&self) -> Arc<InMemoryOwnershipRegistry> {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The power goes: the registry holds what the last flush put on the
    /// drive.
    fn power_cut(&self) {
        let durable = self
            .durable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backup();
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(durable);
    }

    fn flushed(&self) -> usize {
        *self.flushed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl DriveFlush for PowerCut {
    async fn flush(&self) -> Result<(), StoreError> {
        let copy = self.live().backup();
        *self.durable.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(copy);
        *self.flushed.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ok(())
    }
}

#[async_trait]
impl OwnershipRegistry for PowerCut {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Vec<ClaimDecision>, StoreError> {
        self.live()
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        self.live()
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<Heard, StoreError> {
        self.live().hear_hold_after_leaving(agent, until, now).await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<(), StoreError> {
        self.live().end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
        self.live().holds_after_leaving(now).await
    }

    async fn reporters(
        &self,
        repository: &RepositoryId,
    ) -> Result<std::collections::BTreeSet<AgentId>, StoreError> {
        self.live().reporters(repository).await
    }

    async fn recovery(&self) -> Result<domain::maintenance::HubRecovery, StoreError> {
        self.live().recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        self.live().end_recovery().await
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        self.live().reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.live().release(agent, repository, epoch).await
    }

    async fn refusals(&self) -> Result<Vec<crate::ports::KeptRefusal>, StoreError> {
        self.live().refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.live().refusals_told(told).await
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        self.live().ownership(repository).await
    }
}

/// A hold, new or moved later, is on the drive before hearing it returns,
/// so the `Welcome` signed after it never answers a hold a power cut takes
/// back; a hold heard again with no later end flushes nothing (I1, #2078,
/// plan H4).
#[tokio::test]
async fn i1_a_new_or_extended_hold_is_flushed_before_it_is_answered() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let drive = Arc::new(PowerCut::new(
        InMemoryOwnershipRegistry::new().with_agents(agents.clone()),
    ));
    let hub = RepositoryOwners::new(agents.clone(), drive.clone(), clock.clone(), drive.clone());
    hub.open().await.unwrap();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    let first_end = days_from(clock.now(), 3);
    assert_eq!(
        hub.hear_hold(laptop, three_days()).await.unwrap(),
        Heard::New
    );
    drive.power_cut();
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldForMachineThatLeft {
            machine: Some("machine-1".to_owned()),
            until: first_end,
        }),
        "a new hold outlives the power cut"
    );

    clock.advance(SignedDuration::from_hours(24));
    assert_eq!(
        hub.hear_hold(laptop, three_days()).await.unwrap(),
        Heard::Extended
    );
    drive.power_cut();
    clock.advance(SignedDuration::from_hours(2 * 24) + SignedDuration::from_secs(1));
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldForMachineThatLeft {
            machine: Some("machine-1".to_owned()),
            until: days_from(first_end, 1),
        }),
        "an extension outlives the power cut"
    );

    let flushed = drive.flushed();
    assert_eq!(
        hub.hear_hold(
            laptop,
            ReportedHold {
                held_for_secs: 60,
                hub: None,
            }
        )
        .await
        .unwrap(),
        Heard::Unchanged
    );
    assert_eq!(drive.flushed(), flushed, "nothing moved, nothing flushed");
}

/// A registry whose first read of a repository's reporters, as an
/// assessment makes it, first runs a held machine's `Hello` and its report
/// of that repository, as a sync that lands between the assessment's reads
/// does.
struct SyncBetweenReads {
    registry: InMemoryOwnershipRegistry,
    laptop: AgentId,
    until: Timestamp,
    now: Timestamp,
    ran: AtomicBool,
}

#[async_trait]
impl OwnershipRegistry for SyncBetweenReads {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Vec<ClaimDecision>, StoreError> {
        self.registry
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        self.registry
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<Heard, StoreError> {
        self.registry
            .hear_hold_after_leaving(agent, until, now)
            .await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<(), StoreError> {
        self.registry.end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<HeardHoldAfterLeaving>, StoreError> {
        self.registry.holds_after_leaving(now).await
    }

    async fn reporters(
        &self,
        repository: &RepositoryId,
    ) -> Result<std::collections::BTreeSet<AgentId>, StoreError> {
        if !self.ran.swap(true, Ordering::SeqCst) {
            self.registry
                .hear_hold_after_leaving(self.laptop, self.until, self.now)
                .await?;
            self.registry
                .report(
                    self.laptop,
                    &reports(Maintenance::Hub),
                    &[],
                    self.now,
                    &StartWindow::default(),
                    false,
                )
                .await?;
        }
        self.registry.reporters(repository).await
    }

    async fn recovery(&self) -> Result<domain::maintenance::HubRecovery, StoreError> {
        self.registry.recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        self.registry.end_recovery().await
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        self.registry.reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.registry.release(agent, repository, epoch).await
    }

    async fn refusals(&self) -> Result<Vec<crate::ports::KeptRefusal>, StoreError> {
        self.registry.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.registry.refusals_told(told).await
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        self.registry.ownership(repository).await
    }
}

/// An assessment reads a repository's reporters before the holds, the
/// reverse of the order a held machine's sync writes them in, so a
/// reporter it sees has its hold seen: a sync landing between its reads
/// still refuses it (I1, #2078; plan §6).
#[tokio::test]
async fn i1_an_assessment_reads_the_reporters_before_the_holds() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let until = days_from(clock.now(), 3);
    let registry = Arc::new(SyncBetweenReads {
        registry: InMemoryOwnershipRegistry::new().with_agents(agents.clone()),
        laptop,
        until,
        now: clock.now(),
        ran: AtomicBool::new(false),
    });
    let hub = RepositoryOwners::new(
        agents,
        registry,
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    );
    hub.open().await.unwrap();
    assert_eq!(
        hub.would_claim(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldForMachineThatLeft {
            machine: Some("machine-1".to_owned()),
            until,
        })
    );
}

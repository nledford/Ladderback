use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use domain::fleet::{AgentRecord, AgentStatus, Hostname, PublicKey};
use domain::maintenance::{ClaimRefused, Lease, RepositoryOwnership, RepositoryReport};
use domain::planning::Maintenance;
use domain::{Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, InMemoryAgentRegistry, InMemoryDriveFlush, InMemoryOwnershipRegistry,
};

/// The in-memory registry, whose next report fails once told to, which
/// answers the hub's own claim with `own` when it holds one, and whose
/// ownerships can't be read when `unreadable`.
struct FailingReport {
    registry: InMemoryOwnershipRegistry,
    fail: AtomicBool,
    own: Option<ClaimRefused>,
    unreadable: bool,
}

impl FailingReport {
    fn new(registry: InMemoryOwnershipRegistry) -> Self {
        Self {
            registry,
            fail: AtomicBool::new(false),
            own: None,
            unreadable: false,
        }
    }
}

fn locked() -> StoreError {
    StoreError::Unavailable {
        detail: "the database is locked".to_owned(),
    }
}

#[async_trait]
impl OwnershipRegistry for FailingReport {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: domain::Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<ReportKept, StoreError> {
        if self.fail.swap(false, Ordering::SeqCst) {
            return Err(locked());
        }
        self.registry
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: domain::Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        if let Some(refused) = self.own {
            return Ok(Err(refused));
        }
        self.registry
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<domain::maintenance::Heard, StoreError> {
        self.registry
            .hear_hold_after_leaving(agent, until, now)
            .await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        self.registry.end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry.holds_after_leaving(now).await
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry
            .hold_after_leaving_over(hub, repository, now)
            .await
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

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        if self.unreadable {
            return Err(locked());
        }
        self.registry.ownership(repository).await
    }

    async fn reporters(
        &self,
        repository: &RepositoryId,
    ) -> Result<std::collections::BTreeSet<AgentId>, StoreError> {
        self.registry.reporters(repository).await
    }

    async fn refusals(&self) -> Result<Vec<crate::ports::KeptRefusal>, StoreError> {
        self.registry.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.registry.refusals_told(told).await
    }
}

fn machine(agents: &InMemoryAgentRegistry, n: u8, now: Timestamp) -> AgentId {
    let agent_id = AgentId::from_uuid(Uuid::from_u128(u128::from(n)));
    agents.hold(AgentRecord {
        agent_id,
        key: PublicKey::from_bytes([n; 32]).unwrap(),
        hostname: Hostname::parse(&format!("machine-{n}")).unwrap(),
        status: AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    agent_id
}

fn photos() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

fn reports(request: Maintenance) -> RepositoryReports {
    RepositoryReports::new([RepositoryReport {
        repository: photos(),
        request,
        holds_other_agents_snapshots: false,
        floor: None,
    }])
}

#[tokio::test]
async fn a_report_that_wasnt_stored_doesnt_end_the_start_window() {
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ));
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let nas = machine(&agents, 2, clock.now());
    let registry = InMemoryOwnershipRegistry::new();
    registry
        .report(
            laptop,
            &reports(Maintenance::None),
            &[],
            clock.now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    // Past the report's life, so only the start window keeps "photos".
    clock.advance(SignedDuration::from_hours(8 * 24));
    let registry = FailingReport::new(registry);
    registry.fail.store(true, Ordering::SeqCst);
    let registry = Arc::new(registry);
    let hub = RepositoryOwners::new(
        agents,
        registry,
        clock,
        Arc::new(InMemoryDriveFlush::default()),
    );

    assert!(
        hub.report(laptop, &reports(Maintenance::None), &[])
            .await
            .is_err()
    );
    let refused = hub
        .report(nas, &reports(Maintenance::Local), &[])
        .await
        .unwrap();

    assert_eq!(
        refused,
        Reported::Decided(vec![ClaimDecision {
            repository: photos(),
            outcome: ClaimOutcome::Refused(ClaimRefused::Starting),
        }])
    );
}

/// A person removes a machine while the hub decides its report: the
/// report isn't stored, so the start window still waits for the machine,
/// which may hold a lease the hub lost, and the machine is answered with
/// nothing (I1, decision 178, #1710).
#[tokio::test]
async fn a_machine_removed_during_its_own_report_is_still_waited_for() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let nas = machine(&agents, 2, clock.now());
    let registry = InMemoryOwnershipRegistry::new().with_agents(agents.clone());
    registry
        .report(
            laptop,
            &reports(Maintenance::None),
            &[],
            clock.now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    // Past the report's life, so only the start window keeps "photos".
    clock.advance(SignedDuration::from_hours(8 * 24));
    registry.removes_at_next_report();
    let hub = RepositoryOwners::new(
        agents.clone(),
        Arc::new(registry),
        clock,
        Arc::new(InMemoryDriveFlush::default()),
    );
    hub.open().await.unwrap();

    let removed = hub
        .grant(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert_eq!(removed, Granting::NotApproved, "nothing is signed for it");
    let refused = hub
        .report(nas, &reports(Maintenance::Local), &[])
        .await
        .unwrap();

    assert_eq!(
        refused,
        Reported::Decided(vec![ClaimDecision {
            repository: photos(),
            outcome: ClaimOutcome::Refused(ClaimRefused::Starting),
        }]),
        "the window still waits for the removed laptop"
    );
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

/// The leases the hub gives to be signed.
fn given(granting: Granting) -> Vec<(RepositoryId, Lease)> {
    match granting {
        Granting::Leases { leases, .. } => leases,
        Granting::Withheld | Granting::Held | Granting::NotApproved => Vec::new(),
    }
}

/// `holder`'s floor on `repository` at `lease`, checked and still held.
fn proof(holder: AgentId, repository: &RepositoryId, lease: Lease) -> ProvenFloor {
    ProvenFloor {
        repository: repository.clone(),
        holder,
        epoch: lease.epoch,
        expires_at: lease.expires_at,
        held: true,
        outranked: false,
    }
}

/// The hub opens its start window when it starts: it waits for every
/// machine approved before then, which may hold a lease the hub lost with
/// its last commits, and for none approved since, which can't (§16,
/// decision 178).
#[tokio::test]
async fn the_start_window_waits_for_every_machine_approved_before_the_start_and_none_since() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let nas = machine(&agents, 2, clock.now());
    let hub = RepositoryOwners::new(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    );
    hub.open().await.unwrap();
    let _tablet = machine(&agents, 3, clock.now());

    let refused = hub
        .report(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert_eq!(
        refused,
        Reported::Decided(vec![ClaimDecision {
            repository: photos(),
            outcome: ClaimOutcome::Refused(ClaimRefused::Starting),
        }]),
        "the NAS hasn't reported since the start"
    );
    hub.report(nas, &RepositoryReports::new([]), &[])
        .await
        .unwrap();
    let granted = hub
        .report(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert!(
        matches!(
            &granted,
            Reported::Decided(decided)
                if matches!(decided.as_slice(), [ClaimDecision { outcome: ClaimOutcome::Granted(_), .. }])
        ),
        "the tablet, approved since the start, isn't waited for: {granted:?}"
    );
}

/// A new grant is on the drive's permanent storage before the hub gives
/// it to be signed and sent, so a power cut can't take back a grant a
/// machine holds; a renewal isn't flushed, and a grant whose flush fails
/// isn't given, then or later: its machine can't prove it holds it, so it
/// is never renewed (§16, decisions 178 and 194).
#[tokio::test]
async fn a_new_grant_is_flushed_before_it_is_given_to_be_signed_and_a_renewal_isnt() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let drive = Arc::new(InMemoryDriveFlush::default());
    let hub = RepositoryOwners::new(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        drive.clone(),
    );
    hub.open().await.unwrap();
    let laptop = machine(&agents, 1, clock.now());

    drive.fail(StoreError::Unavailable {
        detail: "the drive".to_owned(),
    });
    assert!(
        hub.grant(laptop, &reports(Maintenance::Local), &[])
            .await
            .is_err(),
        "a grant whose flush failed isn't given to be signed"
    );
    drive.recover();
    assert_eq!(
        given(
            hub.grant(laptop, &reports(Maintenance::Local), &[])
                .await
                .unwrap()
        ),
        Vec::new(),
        "nor later, as a renewal of a lease its machine never held"
    );
    assert_eq!(drive.flushed(), 0);

    let tablet = machine(&agents, 2, clock.now());
    let books = RepositoryId::parse(&"b".repeat(64)).unwrap();
    let other = RepositoryReports::new([RepositoryReport {
        repository: books.clone(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor: None,
    }]);
    let granted = given(hub.grant(tablet, &other, &[]).await.unwrap());
    let [(_, lease)] = granted.as_slice() else {
        panic!("one grant: {granted:?}");
    };
    assert_eq!(drive.flushed(), 1, "a new grant");
    let renewed = given(
        hub.grant(tablet, &other, &[proof(tablet, &books, *lease)])
            .await
            .unwrap(),
    );
    assert_eq!(renewed.len(), 1);
    assert_eq!(drive.flushed(), 1, "a renewal");
}

/// I1: a hub that started on another machine than the one its data folder
/// records is in recovery mode from its start: it grants and renews
/// nothing, keeps no lease for the claim, and a person's confirmation
/// doesn't end it; only the recovery handover does (decision 137).
#[tokio::test]
async fn i1_a_hub_started_on_another_machine_grants_nothing_and_a_confirmation_doesnt_end_it() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = RepositoryOwners::new(
        agents.clone(),
        registry.clone(),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    )
    .on_another_machine(true);
    hub.open().await.unwrap();
    let laptop = machine(&agents, 1, clock.now());

    assert!(hub.recovering().await.unwrap(), "in recovery mode at once");
    assert_eq!(
        hub.grant(laptop, &reports(Maintenance::Local), &[])
            .await
            .unwrap(),
        Granting::Withheld
    );
    assert_eq!(
        registry.ownership(&photos()).await.unwrap().lease,
        None,
        "no lease is kept for the claim"
    );
    assert_eq!(
        hub.end_recovery().await.unwrap(),
        RecoveryEnd::NeedsHandover
    );
    assert!(hub.recovering().await.unwrap(), "recovery mode stays on");
    assert!(hub.needs_handover(), "only the recovery handover ends it");
}

/// On its own machine, a confirmation ends recovery mode, and says when
/// there was none to end.
#[tokio::test]
async fn on_its_own_machine_a_confirmation_ends_recovery_mode() {
    let clock = clock();
    let hub = RepositoryOwners::new(
        Arc::new(InMemoryAgentRegistry::new()),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    )
    .on_another_machine(false);
    assert!(!hub.recovering().await.unwrap());
    assert!(!hub.needs_handover());
    assert_eq!(
        hub.end_recovery().await.unwrap(),
        RecoveryEnd::NotRecovering
    );
}

/// The hub's own machine ID, which no machine paired with it has.
fn the_hub() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0x40b))
}

/// A hub with no recovery hold, on its own machine, whose start window
/// waits for nobody.
fn hub_of(
    agents: Arc<InMemoryAgentRegistry>,
    registry: Arc<InMemoryOwnershipRegistry>,
    clock: Arc<FakeClock>,
) -> RepositoryOwners {
    RepositoryOwners::new(
        agents,
        registry,
        clock,
        Arc::new(InMemoryDriveFlush::default()),
    )
}

/// While a machine holds the repository's lease, the hub's own claim is
/// refused naming the machine by its hostname, or by its machine ID when
/// the hub has no record of it, and the machine's lease is as it was
/// (I1, #2027).
#[tokio::test]
async fn i1_the_hubs_own_claim_names_the_machine_that_holds_the_repository() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    let granted = given(
        hub.grant(laptop, &reports(Maintenance::Local), &[])
            .await
            .unwrap(),
    );
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldBy {
            machine: "machine-1".to_owned()
        })
    );
    assert_eq!(
        registry.ownership(&photos()).await.unwrap().lease,
        granted.first().map(|(_, lease)| *lease),
        "the machine's lease is as it was"
    );

    // A lease held by a machine the hub has no record of.
    let unknown = AgentId::from_uuid(Uuid::from_u128(0x77));
    let other = RepositoryId::parse(&"b".repeat(64)).unwrap();
    registry
        .report(
            unknown,
            &RepositoryReports::new([RepositoryReport {
                repository: other.clone(),
                request: Maintenance::Local,
                holds_other_agents_snapshots: false,
                floor: None,
            }]),
            &[],
            clock.now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    assert_eq!(
        hub.claim_own(the_hub(), &other).await.unwrap(),
        Err(NoLease::HeldByRemoved)
    );
}

/// The hub's own claim is granted a repository nobody holds, and renewed
/// at its next start; [`RepositoryOwners::own_lease`] then answers its
/// epoch without renewing it, `None` once it has lapsed, and the holder
/// once a machine was granted it since (I1, decision 161).
#[tokio::test]
async fn i1_the_hubs_own_lease_is_answered_without_renewing_it() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    assert_eq!(hub.own_lease(the_hub(), &photos()).await.unwrap(), Ok(None));
    let first = hub.claim_own(the_hub(), &photos()).await.unwrap();
    assert_eq!(first, Ok(LeaseEpoch::FIRST));
    let kept = registry.ownership(&photos()).await.unwrap().lease;
    clock.advance(SignedDuration::from_hours(24));
    assert_eq!(
        hub.own_lease(the_hub(), &photos()).await.unwrap(),
        Ok(Some(LeaseEpoch::FIRST))
    );
    assert_eq!(
        registry.ownership(&photos()).await.unwrap().lease,
        kept,
        "asking renews nothing"
    );
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Ok(LeaseEpoch::FIRST),
        "the hub's own lease is renewed, at the same epoch"
    );

    clock.advance(domain::maintenance::LEASE_LIFE + domain::maintenance::LEASE_GRACE);
    assert_eq!(
        hub.own_lease(the_hub(), &photos()).await.unwrap(),
        Ok(None),
        "the hub's lease has lapsed"
    );
    let laptop = machine(&agents, 1, clock.now());
    hub.grant(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.own_lease(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldBy {
            machine: "machine-1".to_owned()
        })
    );
}

/// After its start, the hub's own claim waits for its start window as a
/// machine's does, giving no epoch (decisions 137 and 178).
#[tokio::test]
async fn the_hubs_own_claim_waits_for_its_start_window() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    registry
        .report(
            laptop,
            &reports(Maintenance::Hub),
            &[],
            clock.now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let hub = hub_of(agents, registry.clone(), clock.clone());
    hub.open().await.unwrap();
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HubStarting {
            machines: vec!["machine-1".to_owned()]
        })
    );
    assert_eq!(
        registry.ownership(&photos()).await.unwrap().last_epoch,
        None
    );
    hub.report(laptop, &reports(Maintenance::Hub), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.claim_own(the_hub(), &photos()).await.unwrap(),
        Ok(LeaseEpoch::FIRST),
        "granted once the machine that used it has reported"
    );
}

/// A hub in recovery mode, or under its recovery hold, claims nothing for
/// itself and writes nothing (I1; decisions 137 and 185).
#[tokio::test]
async fn i1_a_recovering_or_held_hub_claims_nothing_for_itself() {
    use crate::fakes::InMemoryIdentity;
    use crate::ports::Identity as _;

    let clock = clock();
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let elsewhere = hub_of(
        Arc::new(InMemoryAgentRegistry::new()),
        registry.clone(),
        clock.clone(),
    )
    .on_another_machine(true);
    assert_eq!(
        elsewhere.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HubRecovering)
    );
    assert_eq!(
        elsewhere.own_lease(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HubRecovering)
    );

    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(clock.now()))
        .await
        .unwrap();
    let hold = Arc::new(CountedHold::read(identity, clock.clone()).await);
    let held = hub_of(
        Arc::new(InMemoryAgentRegistry::new()),
        registry.clone(),
        clock.clone(),
    )
    .with_hold(hold);
    assert_eq!(
        held.claim_own(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::RecoveryHold)
    );
    assert_eq!(
        registry.ownership(&photos()).await.unwrap().last_epoch,
        None,
        "no epoch was given"
    );
}

/// A hub on `registry`, otherwise as [`hub_of`] makes it.
fn hub_on(
    agents: Arc<InMemoryAgentRegistry>,
    registry: Arc<FailingReport>,
    clock: Arc<FakeClock>,
) -> RepositoryOwners {
    RepositoryOwners::new(
        agents,
        registry,
        clock,
        Arc::new(InMemoryDriveFlush::default()),
    )
}

/// The hub's own claim answered as only a tampered registry could is an
/// error, and one answered as held by the recovery hold is refused as
/// that; neither stores anything (I1, #2027).
#[tokio::test]
async fn i1_the_hubs_own_claim_answered_as_held_or_corrupt_is_refused_storing_nothing() {
    for refused in [
        ClaimRefused::Held,
        ClaimRefused::Shared,
        ClaimRefused::Unproven,
        ClaimRefused::EpochsSpent,
    ] {
        let registry = Arc::new(FailingReport {
            own: Some(refused),
            ..FailingReport::new(InMemoryOwnershipRegistry::new())
        });
        let hub = hub_on(
            Arc::new(InMemoryAgentRegistry::new()),
            registry.clone(),
            clock(),
        );
        let claimed = hub.claim_own(the_hub(), &photos()).await;
        if refused == ClaimRefused::Held {
            assert_eq!(claimed.unwrap(), Err(NoLease::RecoveryHold));
        } else {
            assert!(
                matches!(claimed, Err(StoreError::Corrupt { .. })),
                "{refused:?}: {claimed:?}"
            );
        }
        assert_eq!(
            registry.registry.ownership(&photos()).await.unwrap(),
            RepositoryOwnership::new(photos()),
            "{refused:?}: nothing was stored"
        );
    }
}

/// An assessment judges the hub's own claim without making it: granted a
/// repository no machine reported, its own lease's epoch, refused while a
/// machine holds the repository or the start window waits for a machine
/// that reported it, an error when the registry can't be read, and in
/// every case nothing stored (I1; decision 207).
#[tokio::test]
async fn i1_an_assessment_judges_the_hubs_own_claim_storing_nothing() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let laptop = machine(&agents, 1, clock.now());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    registry
        .report(
            laptop,
            &reports(Maintenance::None),
            &[],
            clock.now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    let other = RepositoryId::parse(&"b".repeat(64)).unwrap();
    assert_eq!(
        hub.would_claim(the_hub(), &other).await.unwrap(),
        Ok(None),
        "no machine reported it"
    );
    assert_eq!(
        hub.would_claim(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HubStarting {
            machines: vec!["machine-1".to_owned()]
        })
    );
    for repository in [&other, &photos()] {
        assert_eq!(
            registry.ownership(repository).await.unwrap().last_epoch,
            None,
            "nothing was stored"
        );
    }

    let granted = hub.claim_own(the_hub(), &other).await.unwrap();
    assert_eq!(granted, Ok(LeaseEpoch::FIRST));
    assert_eq!(
        hub.would_claim(the_hub(), &other).await.unwrap(),
        Ok(Some(LeaseEpoch::FIRST)),
        "its own lease"
    );
    hub.report(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert_eq!(
        hub.would_claim(the_hub(), &photos()).await.unwrap(),
        Err(NoLease::HeldBy {
            machine: "machine-1".to_owned()
        })
    );

    let unreadable = hub_on(
        agents,
        Arc::new(FailingReport {
            unreadable: true,
            ..FailingReport::new(InMemoryOwnershipRegistry::new())
        }),
        clock,
    );
    assert!(
        unreadable.would_claim(the_hub(), &other).await.is_err(),
        "a registry that can't be read refuses"
    );
}

fn music() -> RepositoryId {
    RepositoryId::parse(&"c".repeat(64)).unwrap()
}

/// The hub's verdicts on the claims of `granting` it didn't grant.
fn verdicts(granting: Granting) -> Vec<(RepositoryId, Verdict)> {
    match granting {
        Granting::Leases { verdicts, .. } => verdicts,
        Granting::Withheld | Granting::Held | Granting::NotApproved => Vec::new(),
    }
}

/// A claim of the repository `music`, which holds another machine's
/// snapshots.
fn shared(request: Maintenance) -> RepositoryReports {
    RepositoryReports::new([RepositoryReport {
        repository: music(),
        request,
        holds_other_agents_snapshots: true,
        floor: None,
    }])
}

/// A claim another machine's lease holds is refused naming that machine by
/// its hostname; one the hub's own lease holds, naming the hub by its own;
/// a claim another machine uses is refused
/// naming none; a granted claim and a report that claims nothing have no
/// verdict (decision 210).
#[tokio::test]
async fn the_hubs_answer_says_who_holds_each_claim_it_refuses() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone())
        .named(the_hub(), Hostname::parse("the-hub").unwrap());
    hub.open().await.unwrap();
    // Approved since the start, so the start window waits for neither.
    let laptop = machine(&agents, 1, clock.now());
    let nas = machine(&agents, 2, clock.now());
    assert_eq!(
        verdicts(
            hub.grant(laptop, &reports(Maintenance::Local), &[])
                .await
                .unwrap()
        ),
        vec![]
    );
    assert_eq!(
        verdicts(
            hub.grant(nas, &reports(Maintenance::Local), &[])
                .await
                .unwrap()
        ),
        vec![(
            photos(),
            Verdict::Refused {
                held_by: Some(Hostname::parse("machine-1").unwrap())
            }
        )]
    );
    assert_eq!(
        verdicts(
            hub.grant(nas, &reports(Maintenance::None), &[])
                .await
                .unwrap()
        ),
        vec![]
    );
    assert_eq!(
        verdicts(
            hub.grant(nas, &shared(Maintenance::Local), &[])
                .await
                .unwrap()
        ),
        vec![(music(), Verdict::Refused { held_by: None })]
    );

    // The hub's own lease on another repository.
    let other = RepositoryId::parse(&"b".repeat(64)).unwrap();
    assert!(hub.claim_own(the_hub(), &other).await.unwrap().is_ok());
    let claim_other = RepositoryReports::new([RepositoryReport {
        repository: other.clone(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor: None,
    }]);
    assert_eq!(
        verdicts(hub.grant(nas, &claim_other, &[]).await.unwrap()),
        vec![(
            other,
            Verdict::Refused {
                held_by: Some(Hostname::parse("the-hub").unwrap())
            }
        )]
    );
}

/// A claim the hub can't decide yet, in its start window, is deferred
/// (decision 210).
#[tokio::test]
async fn a_claim_the_hub_cant_decide_yet_is_deferred() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let _laptop = machine(&agents, 1, clock.now());
    let nas = machine(&agents, 2, clock.now());
    // The laptop, approved before the hub started, hasn't reported since.
    let hub = hub_of(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
    );
    hub.open().await.unwrap();
    assert_eq!(
        verdicts(
            hub.grant(nas, &reports(Maintenance::Local), &[])
                .await
                .unwrap()
        ),
        vec![(photos(), Verdict::Deferred)]
    );
}

/// The hub's own maintenance while a machine that left its previous hub is
/// held after leaving (#2078).
mod held_after_leaving;

/// The hub's backups take its own `keep-delete` only under a lease the hub
/// holds: not while a machine holds it, nor while nobody does, as a machine
/// may be granted it at once; and only until the lease ends (I3, #2185).
#[tokio::test]
async fn i3_the_hubs_own_lease_end_is_known_only_while_it_holds_the_lease() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    assert_eq!(hub.own_lease_end(the_hub(), &photos()).await.unwrap(), None);
    hub.claim_own(the_hub(), &photos()).await.unwrap().unwrap();
    let ends = clock.now() + domain::maintenance::LEASE_LIFE;
    assert_eq!(
        hub.own_lease_end(the_hub(), &photos()).await.unwrap(),
        Some(ends)
    );
    // Past its expiry, in its grace, the lease still binds but no longer
    // lets a backup count on it.
    clock.advance(domain::maintenance::LEASE_LIFE);
    assert_eq!(hub.own_lease_end(the_hub(), &photos()).await.unwrap(), None);

    // A machine holds the lease.
    clock.advance(domain::maintenance::LEASE_GRACE);
    let laptop = machine(&agents, 1, clock.now());
    hub.grant(laptop, &reports(Maintenance::Local), &[])
        .await
        .unwrap();
    assert_eq!(hub.own_lease_end(the_hub(), &photos()).await.unwrap(), None);
}

#[tokio::test]
async fn i3_a_recovering_hub_counts_on_no_lease_of_its_own() {
    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    hub.claim_own(the_hub(), &photos()).await.unwrap().unwrap();
    let recovering = hub_of(agents, registry, clock).on_another_machine(true);
    recovering.open().await.unwrap();
    assert!(recovering.recovering().await.unwrap());
    assert_eq!(
        recovering
            .own_lease_end(the_hub(), &photos())
            .await
            .unwrap(),
        None
    );
}

/// Under the recovery hold the hub maintains nothing, so its backups count
/// on no lease of its own, even one it holds (I1, I3; decision 185).
#[tokio::test]
async fn i3_a_held_hub_counts_on_no_lease_of_its_own() {
    use crate::fakes::InMemoryIdentity;
    use crate::ports::Identity as _;

    let clock = clock();
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let hub = hub_of(agents.clone(), registry.clone(), clock.clone());
    hub.open().await.unwrap();
    hub.claim_own(the_hub(), &photos()).await.unwrap().unwrap();
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(clock.now()))
        .await
        .unwrap();
    let hold = Arc::new(CountedHold::read(identity, clock.clone()).await);
    let held = hub_of(agents, registry, clock).with_hold(hold);
    held.open().await.unwrap();
    assert_eq!(
        held.own_lease(the_hub(), &photos()).await.unwrap(),
        Ok(Some(LeaseEpoch::FIRST)),
        "the hub holds its lease"
    );
    assert_eq!(
        held.own_lease_end(the_hub(), &photos()).await.unwrap(),
        None
    );
}

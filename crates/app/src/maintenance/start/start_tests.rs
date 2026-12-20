use std::collections::BTreeMap;
use std::sync::Arc;

use domain::planning::{
    AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{AgentId, OperationId, Timestamp, Uuid};

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::HistoryQuery;

fn alias() -> RepositoryAlias {
    RepositoryAlias::parse("demo").expect("an alias")
}

fn config(maintenance: Maintenance) -> AgentConfig {
    let repository = RepositoryConfig {
        locations: Default::default(),
        id: None,
        settings: RepositorySettings {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias(), repository)]),
        Vec::new(),
    )
    .expect("a valid configuration")
}

/// A check assessed while this agent maintained the repository.
fn assessed() -> MaintenanceAssessment {
    MaintenanceAssessment {
        trigger: Trigger::Manual,
        operation: OperationId::from_uuid(Uuid::from_u128(1)),
        alias: alias(),
        job: Job::Check(CheckJob {
            repository: RepositoryAccess {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: SecretValue::new("demo-password"),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
                secrets: Vec::new(),
                id: Some(RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")),
                entry: None,
            },
            read: domain::planning::DataRead::Structure,
        }),
        partition: None,
        other_hosts: OtherHosts::default(),
        warnings: Vec::new(),
    }
}

#[tokio::test]
async fn a_start_waits_for_a_change_of_the_configuration_and_is_refused_once_it_gave_maintenance_up()
 {
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let writes: Arc<ConfigWrites> = Arc::default();
    let store = Arc::new(InMemoryOperationStore::new());
    let clock = Arc::new(FakeClock::auto_advancing(Timestamp::UNIX_EPOCH));
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock,
        store.clone(),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs.clone(),
        Arc::clone(&writes),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    );
    // A change of who maintains the repository, under the lock as every
    // write of the configuration is.
    let writing = writes.lock().await;
    let mut start = Box::pin(use_case.start(assessed()));
    assert!(
        (&mut start).now_or_never().is_none(),
        "the start waits for the change of the configuration to end"
    );
    configs
        .save(&config(Maintenance::None))
        .await
        .expect("the configuration saves");
    drop(writing);
    assert_eq!(start.await.err(), Some(MaintenanceError::NotOwner));
    let logged = store
        .list(&HistoryQuery::default())
        .await
        .expect("the log answers");
    assert!(
        logged.operations.is_empty(),
        "nothing was stored: {:?}",
        logged.operations
    );
}

/// The hub's own maintenance claims no lease, so the hub's recovery hold
/// refuses it at the start, with its own code, storing nothing (I1;
/// decision 185).
#[tokio::test]
async fn i1_the_hubs_recovery_hold_refuses_its_own_maintenance_at_the_start() {
    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let store = Arc::new(InMemoryOperationStore::new());
    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(start))
        .await
        .expect("the hold is kept");
    let hold =
        Arc::new(crate::recovery_hold::CountedHold::read(identity.clone(), clock.clone()).await);
    let leases = Arc::new(
        crate::leases::MaintenanceLeases::new(
            identity,
            Arc::new(InMemoryLeaseCache::default()),
            clock.clone(),
        )
        .with_hold(hold),
    );
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock,
        store.clone(),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(leases);
    crate::test_log::capture_the_log();
    assert_eq!(
        use_case.start(assessed()).await.err(),
        Some(MaintenanceError::NoLease(NoLease::RecoveryHold))
    );
    let logged = store
        .list(&HistoryQuery::default())
        .await
        .expect("the log answers");
    assert!(logged.operations.is_empty(), "nothing was stored");
    let warned: Vec<String> = crate::test_log::logged_by("app::maintenance")
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert!(
        warned.iter().any(|line| line
            == "maintenance of demo refused (maintenance-recovery-hold): this machine runs \
                a hub recovered onto an empty data folder, whose recovery hold still runs"),
        "{warned:?}"
    );
    // A run that waited for its turn ends as a start would have been
    // refused, a hold file the hub can't read told as that.
    let demo = domain::RepositoryAlias::parse("demo").expect("an alias");
    for (why, refusal) in [
        (
            NoLease::RecoveryHold,
            TurnRefusal::RecoveryHold {
                alias: demo.clone(),
            },
        ),
        (
            NoLease::HoldUnreadable,
            TurnRefusal::RecoveryHoldUnreadable {
                alias: demo.clone(),
            },
        ),
        (
            NoLease::HeldBy {
                machine: "laptop".to_owned(),
            },
            TurnRefusal::HeldByMachine {
                alias: demo.clone(),
                machine: "laptop".to_owned(),
            },
        ),
        (
            NoLease::HubStarting {
                machines: vec!["laptop".to_owned()],
            },
            TurnRefusal::HubStarting {
                alias: demo.clone(),
                count: 1,
                machines: "laptop".to_owned(),
            },
        ),
        (
            NoLease::HubRecovering,
            TurnRefusal::HubRecovering {
                alias: demo.clone(),
            },
        ),
        (
            NoLease::HeldAfterLeaving {
                until: Timestamp::from_second(1_800_000_000).unwrap(),
            },
            TurnRefusal::HeldAfterLeaving {
                alias: demo.clone(),
                until: Timestamp::from_second(1_800_000_000).unwrap(),
            },
        ),
        (
            NoLease::HoldAfterLeavingUnreadable,
            TurnRefusal::HoldAfterLeavingUnreadable {
                alias: demo.clone(),
            },
        ),
        (
            NoLease::HubForked,
            TurnRefusal::HubForked {
                alias: demo.clone(),
            },
        ),
    ] {
        assert_eq!(
            crate::maintenance::types::SlotRefused::NoLease(why)
                .failure(&demo)
                .ok(),
            Some(domain::execution::FailureReason::TurnRefused(refusal))
        );
    }
}

/// The hub's own maintenance refused while a machine that left its
/// previous hub is held after leaving is logged under the code its
/// refusal answers, and a run that waited for its turn ends with that
/// refusal, naming the machine or none (#2078).
#[test]
fn a_refusal_for_a_machine_held_after_leaving_is_logged_and_ends_a_waiting_run_under_its_code() {
    let until = Timestamp::from_second(1_800_000_000).expect("a time");
    let demo = alias();
    for machine in [Some("laptop".to_owned()), None] {
        let why = NoLease::HeldForMachineThatLeft {
            machine: machine.clone(),
            until,
        };
        let refusal = TurnRefusal::HeldForMachineThatLeft {
            alias: demo.clone(),
            machine,
            until,
        };
        assert_eq!(no_lease_because(&why).0, refusal.code());
        assert_eq!(
            crate::maintenance::types::SlotRefused::NoLease(why)
                .failure(&demo)
                .ok(),
            Some(domain::execution::FailureReason::TurnRefused(refusal))
        );
    }
}

/// A start on a machine paired with a hub is refused, nothing stored,
/// until the machine holds a live lease on the repository the job
/// opens, and the refusal is logged with why (I1, §7.3).
#[tokio::test]
async fn i1_a_paired_machine_starts_a_run_only_while_it_holds_a_lease() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};
    use domain::maintenance::{Grant, LeaseEpoch, RepoGrants};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let store = Arc::new(InMemoryOperationStore::new());
    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock,
        store.clone(),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(leases.clone());
    crate::test_log::capture_the_log();
    assert_eq!(
        use_case.start(assessed()).await.err(),
        Some(MaintenanceError::NoLease(NoLease::NoneHeld))
    );
    let logged = store
        .list(&HistoryQuery::default())
        .await
        .expect("the log answers");
    assert!(logged.operations.is_empty(), "nothing was stored");
    let warned: Vec<String> = crate::test_log::logged_by("app::maintenance")
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert!(
        warned.iter().any(|line| line
            == "maintenance of demo refused (maintenance-no-lease): this machine is \
                paired with a hub and it holds no lease on the repository from its hub"),
        "{warned:?}"
    );
    let grants = RepoGrants {
        generation: 1,
        signed_at: start,
        grants: vec![Grant {
            repository: RepositoryId::parse(&"07".repeat(32)).expect("a repository ID"),
            epoch: LeaseEpoch::new(1).expect("an epoch"),
            expires_at: start
                .checked_add(SignedDuration::from_hours(7 * 24))
                .expect("a time"),
            signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
        }],
        refused: Vec::new(),
        deferred: Vec::new(),
    };
    leases
        .take(&grants, 0, start)
        .await
        .expect("the grants are kept");
    assert!(use_case.start(assessed()).await.is_ok(), "the run starts");
}

/// A machine that saw two hubs recovered from one Recovery Kit assesses
/// and starts a check under its live lease, and nothing else: a run that
/// writes is refused as `maintenance-hub-forked` (I1; decision 212).
#[tokio::test]
async fn i1_a_machine_that_saw_a_forked_recovery_starts_only_checks() {
    use domain::fleet::{EpochSeconds, HubAddress, HubPin, PublicKey, Recovery, TokenTls};
    use domain::maintenance::{Grant, LeaseEpoch, RepoGrants};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::Identity as _;

    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    let mut pin = HubPin::new(
        key(7),
        TokenTls::Ca,
        key(9),
        HubAddress::parse("https://hub.example:9898").expect("an address"),
    );
    let signature = domain::fleet::Signature::from_bytes([0; 64]).expect("a signature");
    let other = Recovery {
        number: 1,
        made_at: EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(9),
        new_recovery_key: key(10),
        new_hub_key: key(11),
        handover_signature: signature,
        rotation_signature: signature,
    };
    assert_eq!(pin.keep_fork(other, start), Ok(true));
    identity.write_pin(&pin).await.expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    leases
        .take(
            &RepoGrants {
                generation: 1,
                signed_at: start,
                grants: vec![Grant {
                    repository: demo_id(),
                    epoch: LeaseEpoch::new(1).expect("an epoch"),
                    expires_at: start
                        .checked_add(SignedDuration::from_hours(7 * 24))
                        .expect("a time"),
                    signature,
                }],
                refused: Vec::new(),
                deferred: Vec::new(),
            },
            0,
            start,
        )
        .await
        .expect("the grants are kept");
    let use_case = RunMaintenance::new(
        Arc::new(IdentifiesDemo),
        clock,
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(leases);
    assert!(matches!(
        use_case
            .leased(&alias(), Some(&demo_id()), Claim::Take, false)
            .await,
        Err(SlotRefused::NoLease(NoLease::HubForked))
    ));
    let op = OperationId::from_uuid(Uuid::from_u128(2));
    let checked = use_case.assess(op, &alias(), MaintenanceKind::Check).await;
    let pruned = use_case.assess(op, &alias(), MaintenanceKind::Prune).await;
    assert_eq!(checked.err(), None);
    assert_eq!(
        pruned.err(),
        Some(MaintenanceError::NoLease(NoLease::HubForked))
    );
    assert!(use_case.start(assessed()).await.is_ok(), "the check starts");
}

/// An engine that identifies every repository as [`demo_id`] and lists
/// no snapshots in it, so an assessment reaches the lease.
struct IdentifiesDemo;

struct NoControl;

#[async_trait::async_trait]
impl crate::ports::JobControl for NoControl {
    async fn stop(&mut self) {}
}

#[async_trait::async_trait]
impl crate::ports::Engine for IdentifiesDemo {
    async fn run(
        &self,
        _op: OperationId,
        job: Job,
    ) -> Result<crate::ports::RunningJob, crate::ports::EngineError> {
        use futures::StreamExt as _;

        let result = match job {
            Job::Identify(_) => crate::ports::EngineResult::Repository { id: demo_id() },
            Job::Ls(_) => crate::ports::EngineResult::Snapshots(Vec::new()),
            other => {
                return Err(crate::ports::EngineError::Unavailable {
                    detail: format!("an assessment runs no {other:?}"),
                });
            }
        };
        Ok(crate::ports::RunningJob {
            events: futures::stream::iter([crate::ports::EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(NoControl),
        })
    }
}

/// A prune assessed while its hub held nothing is refused at its
/// start, nothing stored, once the hub's answer holds it: the start
/// checks the guard again under the lock, as it checks the lease. A
/// check is never held (§7.3, layer 2; §16, decision 166).
#[tokio::test]
async fn a_prune_held_after_it_was_assessed_doesnt_start() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};
    use domain::maintenance::{Grant, LeaseEpoch, RepoGrants};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::{Identity as _, PruneJob};

    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let store = Arc::new(InMemoryOperationStore::new());
    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let grants = RepoGrants {
        generation: 1,
        signed_at: start,
        grants: vec![Grant {
            repository: repository.clone(),
            epoch: LeaseEpoch::new(1).expect("an epoch"),
            expires_at: start
                .checked_add(SignedDuration::from_hours(7 * 24))
                .expect("a time"),
            signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
        }],
        refused: Vec::new(),
        deferred: Vec::new(),
    };
    leases
        .take(&grants, 0, start)
        .await
        .expect("the grants are kept");
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock,
        store.clone(),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(leases.clone());
    let check = assessed();
    let prune = MaintenanceAssessment {
        job: Job::Prune(PruneJob {
            repository: check.job.access().expect("a check opens it").clone(),
            keep_delete: default_keep_delete(),
        }),
        ..assessed()
    };

    leases.heard_holds(Some(vec![repository]));
    assert_eq!(
        use_case.start(prune).await.err(),
        Some(MaintenanceError::PruneHeld)
    );
    let logged = store
        .list(&HistoryQuery::default())
        .await
        .expect("the log answers");
    assert!(logged.operations.is_empty(), "nothing was stored");
    assert!(
        use_case.start(assessed()).await.is_ok(),
        "a check isn't held"
    );
}

/// On the hub, a prune's first delete is judged against the hub's own
/// lease in its registry, renewing nothing: it deletes while the hub holds
/// the lease it started under, and nothing once that lease has lapsed or a
/// machine was granted the repository since (I1, decision 161; #2027).
#[tokio::test]
async fn i1_the_hubs_own_prune_deletes_only_under_the_lease_it_started_with() {
    use domain::fleet::{AgentRecord, AgentStatus, Hostname, PublicKey};
    use domain::maintenance::{LEASE_GRACE, LEASE_LIFE, RepositoryReport, RepositoryReports};

    use crate::fakes::{
        InMemoryAgentRegistry, InMemoryDriveFlush, InMemoryIdentity, InMemoryLeaseCache,
        InMemoryOwnershipRegistry,
    };
    use crate::ownership::RepositoryOwners;
    use crate::ports::Deletion;

    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&config(Maintenance::Local))
        .await
        .expect("the configuration saves");
    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let agents = Arc::new(InMemoryAgentRegistry::new());
    let owners = Arc::new(RepositoryOwners::new(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    ));
    owners.open().await.expect("the window opens");
    let hub = AgentId::from_uuid(Uuid::from_u128(1));
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock.clone(),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        hub,
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_leases(Arc::new(crate::leases::MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    )))
    .with_owners(owners.clone());
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let operation = use_case.queued(&assessed());
    let started = owners
        .claim_own(hub, &repository)
        .await
        .expect("the registry answers")
        .ok();
    assert!(started.is_some(), "the hub holds the repository");

    assert_eq!(
        use_case
            .deletion(&operation, Some(&repository), started)
            .await,
        Deletion::Permitted
    );
    assert_eq!(
        use_case.deletion(&operation, Some(&repository), None).await,
        Deletion::Refused,
        "a run that started under no lease deletes nothing"
    );

    clock.advance(LEASE_LIFE + LEASE_GRACE);
    assert_eq!(
        use_case
            .deletion(&operation, Some(&repository), started)
            .await,
        Deletion::Refused,
        "the hub's lease has lapsed"
    );
    let laptop = AgentId::from_uuid(Uuid::from_u128(2));
    agents.hold(AgentRecord {
        agent_id: laptop,
        key: PublicKey::from_bytes([2; 32]).expect("a key"),
        hostname: Hostname::parse("laptop").expect("a hostname"),
        status: AgentStatus::Approved { at: clock.now() },
        counter: 1,
        last_seen: clock.now(),
        zone: None,
        version: None,
    });
    owners
        .report(
            laptop,
            &RepositoryReports::new([RepositoryReport {
                repository: repository.clone(),
                request: Maintenance::Local,
                holds_other_agents_snapshots: false,
                floor: None,
            }]),
            &[],
        )
        .await
        .expect("the report is decided");
    assert_eq!(
        use_case
            .deletion(&operation, Some(&repository), started)
            .await,
        Deletion::Refused,
        "the laptop holds the repository"
    );
}

use crate::ports::OwnershipRegistry as _;

/// The hub's registry of owners in memory, whose ownerships, reporters and
/// the hub's own claims can't be read.
struct Unreadable(crate::fakes::InMemoryOwnershipRegistry);

fn locked() -> crate::ports::StoreError {
    crate::ports::StoreError::Unavailable {
        detail: "the database is locked".to_owned(),
    }
}

#[async_trait::async_trait]
impl crate::ports::OwnershipRegistry for Unreadable {
    async fn report(
        &self,
        agent: AgentId,
        reports: &domain::maintenance::RepositoryReports,
        proven: &[domain::maintenance::ProvenFloor],
        now: Timestamp,
        window: &domain::maintenance::StartWindow,
        elsewhere: bool,
    ) -> Result<crate::ports::ReportKept, crate::ports::StoreError> {
        self.0
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        _hub: AgentId,
        _repository: &RepositoryId,
        _now: Timestamp,
        _window: &domain::maintenance::StartWindow,
        _elsewhere: bool,
    ) -> Result<
        Result<domain::maintenance::Lease, domain::maintenance::ClaimRefused>,
        crate::ports::StoreError,
    > {
        Err(locked())
    }

    async fn hear_hold_after_leaving(
        &self,
        _agent: AgentId,
        _until: Timestamp,
        _now: Timestamp,
    ) -> Result<domain::maintenance::Heard, crate::ports::StoreError> {
        Err(locked())
    }

    async fn end_hold_after_leaving(
        &self,
        _agent: AgentId,
    ) -> Result<bool, crate::ports::StoreError> {
        Err(locked())
    }

    async fn holds_after_leaving(
        &self,
        _now: Timestamp,
    ) -> Result<Vec<domain::maintenance::HeardHoldAfterLeaving>, crate::ports::StoreError> {
        Err(locked())
    }

    async fn hold_after_leaving_over(
        &self,
        _hub: AgentId,
        _repository: &RepositoryId,
        _now: Timestamp,
    ) -> Result<Option<domain::maintenance::HeardHoldAfterLeaving>, crate::ports::StoreError> {
        Err(locked())
    }

    async fn recovery(&self) -> Result<domain::maintenance::HubRecovery, crate::ports::StoreError> {
        self.0.recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, crate::ports::StoreError> {
        self.0.end_recovery().await
    }

    async fn reported_uses(
        &self,
    ) -> Result<Vec<(AgentId, RepositoryId)>, crate::ports::StoreError> {
        self.0.reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: domain::maintenance::LeaseEpoch,
    ) -> Result<Result<(), domain::maintenance::ReleaseRefused>, crate::ports::StoreError> {
        self.0.release(agent, repository, epoch).await
    }

    async fn ownership(
        &self,
        _repository: &RepositoryId,
    ) -> Result<domain::maintenance::RepositoryOwnership, crate::ports::StoreError> {
        Err(locked())
    }

    async fn refusals(&self) -> Result<Vec<crate::ports::KeptRefusal>, crate::ports::StoreError> {
        self.0.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), crate::ports::StoreError> {
        self.0.refusals_told(told).await
    }

    async fn reporters(
        &self,
        _repository: &RepositoryId,
    ) -> Result<std::collections::BTreeSet<AgentId>, crate::ports::StoreError> {
        Err(locked())
    }
}

/// The hub's own maintenance of "demo" at `clock`, judged by `owners`, and
/// paired once, its lease cache `leases` left from the pairing.
fn the_hubs(
    clock: Arc<FakeClock>,
    owners: Arc<crate::ownership::RepositoryOwners>,
    leases: Option<Arc<crate::leases::MaintenanceLeases>>,
) -> RunMaintenance {
    let configs = Arc::new(InMemoryConfigStore::new());
    let use_case = RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
        clock,
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        configs,
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_owners(owners);
    match leases {
        Some(leases) => use_case.with_leases(leases),
        None => use_case,
    }
}

fn the_hubs_owners(
    clock: Arc<FakeClock>,
    agents: Arc<crate::fakes::InMemoryAgentRegistry>,
    registry: Arc<dyn crate::ports::OwnershipRegistry>,
) -> Arc<crate::ownership::RepositoryOwners> {
    Arc::new(crate::ownership::RepositoryOwners::new(
        agents,
        registry,
        clock,
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    ))
}

fn demo_id() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

/// An assessment of the hub's own maintenance judges its claim and stores
/// nothing, so one refused afterward or dropped leaves no lease; the start
/// claims it (I1; decision 207).
#[tokio::test]
async fn i1_the_hubs_assessment_claims_nothing_and_its_start_claims_the_lease() {
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).expect("a time"),
    ));
    let registry = Arc::new(crate::fakes::InMemoryOwnershipRegistry::new());
    let owners = the_hubs_owners(
        clock.clone(),
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        registry.clone(),
    );
    owners.open().await.expect("the window opens");
    let use_case = the_hubs(clock, owners, None);
    assert!(matches!(
        use_case
            .leased(&alias(), Some(&demo_id()), Claim::Judge, false)
            .await,
        Ok(None)
    ));
    assert_eq!(
        registry
            .ownership(&demo_id())
            .await
            .expect("the registry answers")
            .last_epoch,
        None,
        "the assessment stored no lease"
    );
    assert!(matches!(
        use_case
            .leased(&alias(), Some(&demo_id()), Claim::Take, false)
            .await,
        Ok(Some(epoch)) if epoch == LeaseEpoch::FIRST
    ));
    assert_eq!(
        registry
            .ownership(&demo_id())
            .await
            .expect("the registry answers")
            .last_epoch,
        Some(LeaseEpoch::FIRST),
        "the start claimed it"
    );
}

/// On the hub, a repository whose ID isn't known is refused, judged or
/// claimed, as the hub claims only what it can name (I1, #2027).
#[tokio::test]
async fn i1_the_hub_refuses_its_own_maintenance_of_a_repository_whose_id_isnt_known() {
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).expect("a time"),
    ));
    let owners = the_hubs_owners(
        clock.clone(),
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        Arc::new(crate::fakes::InMemoryOwnershipRegistry::new()),
    );
    let use_case = the_hubs(clock, owners, None);
    for claim in [Claim::Judge, Claim::Take] {
        assert!(
            matches!(
                use_case.leased(&alias(), None, claim, false).await,
                Err(SlotRefused::NoLease(NoLease::NoneHeld))
            ),
            "{claim:?}"
        );
    }
}

/// On the hub, a lease cache left from a pairing never stands in for the
/// hub's own registry: while a machine holds the repository there, the
/// hub's own maintenance is refused at its start and its prune deletes
/// nothing, whatever epoch the cache holds (I1, #2027).
#[tokio::test]
async fn i1_on_the_hub_a_lease_cache_left_from_a_pairing_doesnt_permit_its_own_maintenance() {
    use domain::fleet::{
        AgentRecord, AgentStatus, Hostname, HubAddress, HubPin, PublicKey, TokenTls,
    };
    use domain::maintenance::{Grant, RepoGrants, RepositoryReport, RepositoryReports};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::{Deletion, Identity as _};

    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let identity = Arc::new(InMemoryIdentity::default());
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(9),
            HubAddress::parse("https://hub.example:9898").expect("an address"),
        ))
        .await
        .expect("the pin is kept");
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let cached = LeaseEpoch::FIRST;
    leases
        .take(
            &RepoGrants {
                generation: 1,
                signed_at: start,
                grants: vec![Grant {
                    repository: demo_id(),
                    epoch: cached,
                    expires_at: start
                        .checked_add(SignedDuration::from_hours(7 * 24))
                        .expect("a time"),
                    signature: domain::fleet::Signature::from_bytes([0; 64]).expect("a signature"),
                }],
                refused: Vec::new(),
                deferred: Vec::new(),
            },
            0,
            start,
        )
        .await
        .expect("the grants are kept");
    let agents = Arc::new(crate::fakes::InMemoryAgentRegistry::new());
    let owners = the_hubs_owners(
        clock.clone(),
        agents.clone(),
        Arc::new(crate::fakes::InMemoryOwnershipRegistry::new()),
    );
    owners.open().await.expect("the window opens");
    let laptop = AgentId::from_uuid(Uuid::from_u128(2));
    agents.hold(AgentRecord {
        agent_id: laptop,
        key: key(2),
        hostname: Hostname::parse("laptop").expect("a hostname"),
        status: AgentStatus::Approved { at: start },
        counter: 1,
        last_seen: start,
        zone: None,
        version: None,
    });
    owners
        .report(
            laptop,
            &RepositoryReports::new([RepositoryReport {
                repository: demo_id(),
                request: Maintenance::Local,
                holds_other_agents_snapshots: false,
                floor: None,
            }]),
            &[],
        )
        .await
        .expect("the report is decided");
    let use_case = the_hubs(clock, owners, Some(leases));
    let held = NoLease::HeldBy {
        machine: "laptop".to_owned(),
    };
    for claim in [Claim::Judge, Claim::Take] {
        assert!(
            matches!(
                &use_case.leased(&alias(), Some(&demo_id()), claim, false).await,
                Err(SlotRefused::NoLease(why)) if *why == held
            ),
            "{claim:?}"
        );
    }
    let operation = use_case.queued(&assessed());
    assert_eq!(
        use_case
            .deletion(&operation, Some(&demo_id()), Some(cached))
            .await,
        Deletion::Refused
    );
}

/// On the hub, a lease cache from a pairing it still keeps refuses its
/// own maintenance as it refuses a machine's: that cache is the other
/// hub's answer, and a machine of that hub may hold the repository. Its
/// start claims nothing, and its prune deletes nothing, even under the
/// lease the hub's own registry gives it. The hub's recovery hold refuses
/// it too (I1, I10, decisions 185 and 207, #2027).
#[tokio::test]
async fn i1_on_the_hub_a_lease_cache_from_a_pairing_refuses_its_own_maintenance() {
    use domain::fleet::{HubAddress, HubPin, PublicKey, TokenTls};

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::{Deletion, Identity as _};

    let start = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(start));
    let key = |byte| PublicKey::from_bytes([byte; 32]).expect("a key");
    let pinned = || async {
        let identity = Arc::new(InMemoryIdentity::default());
        identity
            .write_pin(&HubPin::new(
                key(7),
                TokenTls::Ca,
                key(9),
                HubAddress::parse("https://hub.example:9898").expect("an address"),
            ))
            .await
            .expect("the pin is kept");
        identity
    };
    let registry = Arc::new(crate::fakes::InMemoryOwnershipRegistry::new());
    let hub = the_hubs_owners(
        clock.clone(),
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        registry.clone(),
    );
    hub.open().await.expect("the window opens");

    let identity = pinned().await;
    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        identity,
        Arc::new(InMemoryLeaseCache::default()),
        clock.clone(),
    ));
    let use_case = the_hubs(clock.clone(), hub.clone(), Some(leases));
    for claim in [Claim::Judge, Claim::Take] {
        assert!(
            matches!(
                use_case
                    .leased(&alias(), Some(&demo_id()), claim, false)
                    .await,
                Err(SlotRefused::NoLease(NoLease::NoneHeld))
            ),
            "{claim:?}"
        );
    }
    assert_eq!(
        registry
            .ownership(&demo_id())
            .await
            .expect("the registry answers")
            .last_epoch,
        None,
        "the hub claimed nothing"
    );
    // The hub's own lease, claimed before the pairing.
    assert!(matches!(
        registry
            .claim_own(
                AgentId::from_uuid(Uuid::from_u128(1)),
                &demo_id(),
                start,
                &domain::maintenance::StartWindow::default(),
                false,
            )
            .await,
        Ok(Ok(lease)) if lease.epoch == LeaseEpoch::FIRST
    ));
    let operation = use_case.queued(&assessed());
    assert_eq!(
        use_case
            .deletion(&operation, Some(&demo_id()), Some(LeaseEpoch::FIRST))
            .await,
        Deletion::Refused
    );

    let identity = pinned().await;
    identity
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(start))
        .await
        .expect("the hold is kept");
    let hold =
        Arc::new(crate::recovery_hold::CountedHold::read(identity.clone(), clock.clone()).await);
    let leases = Arc::new(
        crate::leases::MaintenanceLeases::new(
            identity,
            Arc::new(InMemoryLeaseCache::default()),
            clock.clone(),
        )
        .with_hold(hold),
    );
    let use_case = the_hubs(clock, hub, Some(leases));
    assert!(matches!(
        use_case
            .leased(&alias(), Some(&demo_id()), Claim::Take, false)
            .await,
        Err(SlotRefused::NoLease(NoLease::RecoveryHold))
    ));
    let operation = use_case.queued(&assessed());
    assert_eq!(
        use_case
            .deletion(&operation, Some(&demo_id()), Some(LeaseEpoch::FIRST))
            .await,
        Deletion::Refused
    );
}

/// On the hub, a recovery hold file that can't be read refuses its own
/// maintenance, judged or claimed, as unreadable, not as a hold still
/// running, so the person is told to mend the file; its prune deletes
/// nothing, even under the lease the hub holds (I1, decision 185, #2027).
#[tokio::test]
async fn i1_on_the_hub_a_hold_file_that_cant_be_read_refuses_its_own_maintenance_as_unreadable() {
    use domain::fleet::KeyFile;

    use crate::fakes::{InMemoryIdentity, InMemoryLeaseCache};
    use crate::ports::{Deletion, IdentityError};

    let now = Timestamp::from_second(1_800_000_000).expect("a time");
    let clock = Arc::new(FakeClock::new(now));
    let identity = Arc::new(InMemoryIdentity::default());
    identity.refuse_hold(Some(IdentityError::Damaged {
        file: KeyFile::HubRecoveryHold,
    }));
    let hold =
        Arc::new(crate::recovery_hold::CountedHold::read(identity.clone(), clock.clone()).await);
    let leases = Arc::new(
        crate::leases::MaintenanceLeases::new(
            identity,
            Arc::new(InMemoryLeaseCache::default()),
            clock.clone(),
        )
        .with_hold(hold),
    );
    let registry = Arc::new(crate::fakes::InMemoryOwnershipRegistry::new());
    // The hub's own lease, claimed before the file was damaged.
    assert!(matches!(
        registry
            .claim_own(
                AgentId::from_uuid(Uuid::from_u128(1)),
                &demo_id(),
                now,
                &domain::maintenance::StartWindow::default(),
                false,
            )
            .await,
        Ok(Ok(lease)) if lease.epoch == LeaseEpoch::FIRST
    ));
    let owners = the_hubs_owners(
        clock.clone(),
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        registry,
    );
    owners.open().await.expect("the window opens");
    let use_case = the_hubs(clock, owners, Some(leases));
    crate::test_log::capture_the_log();
    for claim in [Claim::Judge, Claim::Take] {
        assert!(
            matches!(
                use_case
                    .leased(&alias(), Some(&demo_id()), claim, false)
                    .await,
                Err(SlotRefused::NoLease(NoLease::HoldUnreadable))
            ),
            "{claim:?}"
        );
    }
    let warned: Vec<String> = crate::test_log::logged_by("app::maintenance")
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert!(
        warned.iter().any(|line| line
            == "maintenance of demo refused (maintenance-recovery-hold-unreadable): this \
                machine runs a hub that can't read its recovery hold file, so it maintains \
                nothing of its own until a person mends the file and restarts the hub"),
        "{warned:?}"
    );
    let operation = use_case.queued(&assessed());
    assert_eq!(
        use_case
            .deletion(&operation, Some(&demo_id()), Some(LeaseEpoch::FIRST))
            .await,
        Deletion::Refused
    );
    // The prune is refused for the unreadable file too, not for a hold
    // still running.
    let warned: Vec<String> = crate::test_log::logged_by("app::maintenance")
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert!(
        warned.iter().any(|line| line
            == "prune of demo deletes nothing (maintenance-hub-lease-lapsed): this machine \
                runs a hub that can't read its recovery hold file, so it maintains nothing \
                of its own until a person mends the file and restarts the hub"),
        "{warned:?}"
    );
}

/// On the hub, a registry of owners that can't be read refuses its own
/// maintenance, judged or claimed, and its prune deletes nothing; nothing
/// is stored (I1, #2027).
#[tokio::test]
async fn i1_on_the_hub_a_registry_that_cant_be_read_refuses_its_own_maintenance() {
    use crate::ports::Deletion;

    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).expect("a time"),
    ));
    let registry = Arc::new(Unreadable(crate::fakes::InMemoryOwnershipRegistry::new()));
    let owners = the_hubs_owners(
        clock.clone(),
        Arc::new(crate::fakes::InMemoryAgentRegistry::new()),
        registry.clone(),
    );
    let use_case = the_hubs(clock, owners, None);
    for claim in [Claim::Judge, Claim::Take] {
        assert!(
            matches!(
                use_case
                    .leased(&alias(), Some(&demo_id()), claim, false)
                    .await,
                Err(SlotRefused::Store(_))
            ),
            "{claim:?}"
        );
    }
    let operation = use_case.queued(&assessed());
    assert_eq!(
        use_case
            .deletion(&operation, Some(&demo_id()), Some(LeaseEpoch::FIRST))
            .await,
        Deletion::Refused
    );
    assert_eq!(
        registry
            .0
            .ownership(&demo_id())
            .await
            .expect("the registry answers")
            .last_epoch,
        None,
        "nothing was stored"
    );
}

/// A prune at its first delete marks that it deletes before anything else
/// is judged, on a standalone machine too, so no pairing starts until its
/// run ends; one that can't be marked deletes nothing (I1, #2214).
mod marked_deleting {
    use async_trait::async_trait;
    use domain::fleet::{
        DeletionMarker, PairBlocked, PairingAttempt, PairingAttemptId, PairingUnderway,
    };

    use super::*;
    use crate::fakes::InMemoryDeletionGuard;
    use crate::ports::{DeletionGuard, StoreError};

    /// A guard whose database can't be written.
    struct Unwritable;

    fn unwritable() -> StoreError {
        StoreError::Unavailable {
            detail: "the database is closed".to_owned(),
        }
    }

    #[async_trait]
    impl DeletionGuard for Unwritable {
        async fn begin_deletion(
            &self,
            _: &DeletionMarker,
        ) -> Result<Result<(), PairingUnderway>, StoreError> {
            Err(unwritable())
        }

        async fn end_deletion(&self, _: OperationId) -> Result<(), StoreError> {
            Err(unwritable())
        }

        async fn deleting(&self) -> Result<Vec<DeletionMarker>, StoreError> {
            Err(unwritable())
        }

        async fn drop_markers(&self) -> Result<u64, StoreError> {
            Err(unwritable())
        }

        async fn begin_pairing(
            &self,
            _: &PairingAttempt,
        ) -> Result<Result<(), PairBlocked>, StoreError> {
            Err(unwritable())
        }

        async fn end_pairing(&self, _: PairingAttemptId) -> Result<(), StoreError> {
            Err(unwritable())
        }

        async fn hold_for_pin(
            &self,
            _: &PairingAttempt,
        ) -> Result<Result<Box<dyn crate::ports::PinHold>, PairBlocked>, StoreError> {
            Err(unwritable())
        }
    }

    fn standalone(guard: Arc<dyn DeletionGuard>, clock: Arc<FakeClock>) -> RunMaintenance {
        RunMaintenance::new(
            Arc::new(crate::fakes::SimulatedEngine::new(clock.clone())),
            clock,
            Arc::new(InMemoryOperationStore::new()),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::new(FakeRetention),
            Arc::new(InMemoryConfigStore::new()),
            Arc::default(),
            AgentId::from_uuid(Uuid::from_u128(1)),
            "demo-host".to_owned(),
            Arc::new(FakeSources),
        )
        .with_deletion_guard(guard)
    }

    fn now() -> Timestamp {
        Timestamp::from_second(1_800_000_000).expect("a time")
    }

    /// A prune at its first delete while a pairing is under way isn't
    /// marked, and fails saying so: nothing is deleted (I1, #2215).
    #[tokio::test]
    async fn a_prune_meeting_a_pairing_under_way_isnt_marked_and_fails_saying_so() {
        let guard = Arc::new(InMemoryDeletionGuard::default());
        let pairing = PairingAttempt {
            holder: PairingAttemptId::from_uuid(Uuid::from_u128(7)),
            renewed: now(),
        };
        assert_eq!(guard.begin_pairing(&pairing).await, Ok(Ok(())));
        let use_case = standalone(guard.clone(), Arc::new(FakeClock::new(now())));
        let operation = use_case.queued(&assessed());
        assert_eq!(
            use_case.marked_deleting(&operation).await,
            Err(FailureReason::PairingUnderway)
        );
        assert_eq!(guard.kept(), Vec::new());
    }

    #[tokio::test]
    async fn a_standalone_prune_marks_that_it_deletes_then_deletes() {
        let guard = Arc::new(InMemoryDeletionGuard::default());
        let use_case = standalone(guard.clone(), Arc::new(FakeClock::new(now())));
        let operation = use_case.queued(&assessed());
        assert_eq!(use_case.marked_deleting(&operation).await, Ok(()));
        assert_eq!(
            guard.kept(),
            vec![DeletionMarker {
                operation: operation.id(),
                repository: alias(),
                since: now(),
            }]
        );
    }

    #[tokio::test]
    async fn a_prune_that_cant_be_marked_deletes_nothing() {
        let use_case = standalone(Arc::new(Unwritable), Arc::new(FakeClock::new(now())));
        let operation = use_case.queued(&assessed());
        assert_eq!(
            use_case.marked_deleting(&operation).await,
            Err(FailureReason::DeletionUnmarked)
        );
    }

    #[tokio::test]
    async fn a_prune_that_names_no_repository_deletes_nothing() {
        let guard = Arc::new(InMemoryDeletionGuard::default());
        let use_case = standalone(guard.clone(), Arc::new(FakeClock::new(now())));
        let assessed = assessed();
        let operation = Operation::queue(
            assessed.operation,
            assessed.job.kind(),
            assessed.trigger.clone(),
            assessed.job.target(),
            now(),
        );
        assert_eq!(
            use_case.marked_deleting(&operation).await,
            Err(FailureReason::DeletionUnmarked)
        );
        assert_eq!(
            guard.deleting().await.expect("the markers read"),
            Vec::new()
        );
    }
}

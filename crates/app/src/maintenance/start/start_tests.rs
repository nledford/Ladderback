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
        secret_warnings: Vec::new(),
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
    ] {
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
    };
    leases
        .take(&grants, 0, start)
        .await
        .expect("the grants are kept");
    assert!(use_case.start(assessed()).await.is_ok(), "the run starts");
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

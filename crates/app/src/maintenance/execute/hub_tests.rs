use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::{OperationKind, OperationStatus, Target};
use domain::maintenance::{LEASE_GRACE, LEASE_LIFE};
use domain::secrets::SecretValue;
use domain::{AgentId, OperationId, RepositoryId, Timestamp, Uuid};
use futures::StreamExt;
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryAgentRegistry, InMemoryConfigStore,
    InMemoryDriveFlush, InMemoryOperationStore, InMemoryOwnershipRegistry,
};
use crate::ownership::RepositoryOwners;
use crate::ports::{DeletionAsk, JobControl, PruneJob};

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

/// A worker's prune: it asks at its first delete, and fails as a worker
/// does when told no.
struct AskingPrune;

#[async_trait]
impl Engine for AskingPrune {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        let (ask, answer) = DeletionAsk::new();
        let ended = stream::once(async move {
            match answer.await {
                Deletion::Permitted => EngineEvent::Failed(FailureReason::DeletionUnanswered),
                Deletion::Refused => EngineEvent::Failed(FailureReason::LeaseLapsed),
            }
        });
        Ok(RunningJob {
            events: stream::iter([EngineEvent::DeletionAsked(ask)])
                .chain(ended)
                .boxed(),
            control: Box::new(Nothing),
        })
    }
}

fn repository() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

fn prepared(lease: Option<domain::maintenance::LeaseEpoch>) -> PreparedMaintenance {
    let mut operation = Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(1)),
        OperationKind::Prune,
        Trigger::Manual,
        Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    );
    operation
        .start(Timestamp::UNIX_EPOCH)
        .expect("a queued operation starts");
    PreparedMaintenance {
        operation,
        job: Job::Prune(PruneJob {
            repository: RepositoryAccess {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: SecretValue::new("demo-password"),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
                secrets: Vec::new(),
                id: Some(repository()),
                entry: None,
            },
            keep_delete: default_keep_delete(),
        }),
        partition: None,
        lease,
        place: None,
    }
}

/// A prune the hub runs for itself, refused at its first delete because
/// its own lease lapsed while it ran, fails as the hub's own lease, not as
/// a paired machine's (decision 207).
#[tokio::test]
async fn the_hubs_own_prune_refused_at_its_first_delete_says_its_own_lease_lapsed() {
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).expect("a time"),
    ));
    let owners = Arc::new(RepositoryOwners::new(
        Arc::new(InMemoryAgentRegistry::new()),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    ));
    owners.open().await.expect("the window opens");
    let hub = AgentId::from_uuid(Uuid::from_u128(1));
    let started = owners
        .claim_own(hub, &repository())
        .await
        .expect("the registry answers")
        .ok();
    assert!(started.is_some(), "the hub holds the repository");
    clock.advance(LEASE_LIFE + LEASE_GRACE);
    let finished = RunMaintenance::new(
        Arc::new(AskingPrune),
        clock.clone(),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(InMemoryConfigStore::new()),
        Arc::default(),
        hub,
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_owners(owners)
    .execute(prepared(started), futures::future::pending())
    .await;
    assert_eq!(
        finished.operation.status(),
        &OperationStatus::Failed {
            reason: FailureReason::HubLeaseLapsed
        }
    );
}

/// A prune the hub runs for itself deletes nothing once a machine whose
/// report named the repository is held after leaving its previous hub:
/// its first delete is refused, though the hub's own lease still runs
/// (I1, #2078).
#[tokio::test]
async fn i1_the_hubs_own_prune_deletes_nothing_while_a_machine_that_reported_it_is_held() {
    use domain::fleet::{AgentRecord, AgentStatus, Hostname, PublicKey};
    use domain::maintenance::{ReportedHold, RepositoryReport, RepositoryReports};
    use domain::planning::Maintenance;

    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).expect("a time"),
    ));
    let agents = Arc::new(InMemoryAgentRegistry::new());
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
    let owners = Arc::new(RepositoryOwners::new(
        agents.clone(),
        Arc::new(InMemoryOwnershipRegistry::new().with_agents(agents)),
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    ));
    owners.open().await.expect("the window opens");
    let hub = AgentId::from_uuid(Uuid::from_u128(1));
    let started = owners
        .claim_own(hub, &repository())
        .await
        .expect("the registry answers")
        .ok();
    assert!(started.is_some(), "the hub holds the repository");
    owners
        .report(
            laptop,
            &RepositoryReports::new([RepositoryReport {
                repository: repository(),
                request: Maintenance::None,
                holds_other_agents_snapshots: false,
                floor: None,
            }]),
            &[],
        )
        .await
        .expect("the report is stored");
    owners
        .hear_hold(
            laptop,
            ReportedHold {
                held_for_secs: 3 * 24 * 3600,
                hub: None,
            },
        )
        .await
        .expect("the hold is kept");
    let finished = RunMaintenance::new(
        Arc::new(AskingPrune),
        clock.clone(),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(InMemoryConfigStore::new()),
        Arc::default(),
        hub,
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
    .with_owners(owners)
    .execute(prepared(started), futures::future::pending())
    .await;
    assert_eq!(
        finished.operation.status(),
        &OperationStatus::Failed {
            reason: FailureReason::HubLeaseLapsed
        }
    );
}

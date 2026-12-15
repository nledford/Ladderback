//! What the hub tells its browsers when it decides a machine's claims
//! (decision 210): every answered report replaces the claims it refused
//! the machine, so a page that shows them reads them again.

use domain::fleet::{AgentRecord, AgentStatus, PublicKey, RecoveryHold};
use domain::maintenance::{RepositoryReport, RepositoryReports};
use domain::planning::Maintenance;

use super::*;
use crate::fakes::{InMemoryDriveFlush, InMemoryOwnershipRegistry};
use crate::ownership::RepositoryOwners;
use crate::pairing::HubKeys;
use crate::pairing::hub::{HubPairingError, MessageRefused};
use crate::ports::{Identity as _, StoreError};
use crate::recovery_hold::CountedHold;
use domain::fleet::WireName;

/// The hub over `owners`, flushing the drive through `drive`, its keys,
/// made while no machine was registered, with "laptop-1" approved since,
/// and what it told.
async fn told_hub(
    owners: impl FnOnce(RepositoryOwners) -> RepositoryOwners,
    drive: Arc<InMemoryDriveFlush>,
) -> (HubPairing, HubKeys, Arc<Told>) {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let now = Timestamp::from_second(NOW).unwrap();
    let clock = Arc::new(FakeClock::new(now));
    let told = Arc::new(Told::default());
    let decides = owners(RepositoryOwners::new(
        registry.clone(),
        Arc::new(InMemoryOwnershipRegistry::new()),
        clock.clone(),
        drive,
    ));
    let pairing = HubPairing::new(
        registry.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        clock,
        "0.5.0-hub".to_owned(),
    )
    .with_owners(Arc::new(decides))
    .with_events(told.clone());
    let keys = pairing.keys().await.unwrap();
    registry.hold(AgentRecord {
        agent_id: agent_id(1),
        key: PublicKey::from_bytes([1; 32]).unwrap(),
        hostname: hostname(1),
        status: AgentStatus::Approved { at: now },
        counter: 1,
        last_seen: now,
        zone: None,
        version: None,
    });
    (pairing, keys, told)
}

// A report claiming one repository.
fn claiming() -> RepositoryReports {
    RepositoryReports::new([RepositoryReport {
        repository: repository(0xaa),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor: None,
    }])
}

/// What the hub answers machine `n`'s report claiming one repository.
async fn granted(
    pairing: &HubPairing,
    keys: &HubKeys,
    n: u128,
) -> Result<Result<Vec<(WireName, Vec<u8>)>, MessageRefused>, HubPairingError> {
    let owners = pairing.owners.as_ref().expect("a hub that keeps owners");
    pairing
        .grant(owners, keys, agent_id(n), &claiming(), false)
        .await
}

/// What the browsers hear when the hub decided machine `n`'s claims.
fn claims_of(n: u128) -> UiEvent {
    UiEvent::MachineClaims {
        machine: agent_id(n).as_uuid().to_string(),
    }
}

/// What the hub over `owners` told of machine `n`'s report claiming one
/// repository.
async fn told_of(
    owners: impl FnOnce(RepositoryOwners) -> RepositoryOwners,
    n: u128,
) -> Vec<UiEvent> {
    let (pairing, keys, told) = told_hub(owners, Arc::default()).await;
    let _answered = granted(&pairing, &keys, n).await.unwrap();
    told.taken()
}

/// A report answered with grants tells the browsers its machine's claims
/// were decided; one of a machine the hub doesn't hold approved has
/// nothing decided, so the browsers hear nothing.
#[tokio::test]
async fn a_report_answered_with_grants_tells_the_browsers_of_its_machines_claims() {
    assert_eq!(told_of(|owners| owners, 2).await, []);
    assert_eq!(told_of(|owners| owners, 1).await, [claims_of(1)]);
}

/// A report answered in recovery mode is still stored, and may end a
/// refusal: it tells the browsers too.
#[tokio::test]
async fn a_report_answered_in_recovery_mode_tells_the_browsers_of_its_machines_claims() {
    assert_eq!(
        told_of(|owners| owners.on_another_machine(true), 1).await,
        [claims_of(1)]
    );
}

/// A report answered while the recovery hold runs is still stored: it
/// tells the browsers too.
#[tokio::test]
async fn a_report_answered_under_the_recovery_hold_tells_the_browsers_of_its_machines_claims() {
    let identity = Arc::new(InMemoryIdentity::default());
    let now = Timestamp::from_second(NOW).unwrap();
    identity
        .write_recovery_hold(&RecoveryHold::new(now))
        .await
        .unwrap();
    let hold = Arc::new(CountedHold::read(identity, Arc::new(FakeClock::new(now))).await);
    assert!(hold.holds());
    assert_eq!(
        told_of(|owners| owners.with_hold(hold), 1).await,
        [claims_of(1)]
    );
}

/// A report whose transaction ran but whose answer then fails, here as
/// the drive can't be flushed for its new grant, still tells the browsers:
/// the claims it refused may have changed all the same.
#[tokio::test]
async fn a_report_whose_answer_fails_after_its_transaction_still_tells_the_browsers() {
    let drive = Arc::new(InMemoryDriveFlush::default());
    drive.fail(StoreError::Unavailable {
        detail: "the drive is gone".to_owned(),
    });
    let (pairing, keys, told) = told_hub(|owners| owners, drive).await;
    assert!(granted(&pairing, &keys, 1).await.is_err());
    assert_eq!(told.taken(), [claims_of(1)]);
}

//! Tests of the hub's grants, the snapshots a session reports, floors and recovery mode (I1).

use super::*;

/// A snapshot the agent `agent` tagged, made at `time`.
fn tagged_by(agent: AgentId, time: Timestamp) -> crate::ports::SnapshotSummary {
    use domain::execution::plan_tags::{MACHINE_TAG_PREFIX, PLAN_TAG_PREFIX};

    crate::ports::SnapshotSummary {
        id: domain::SnapshotId::parse(&"5".repeat(64)).unwrap(),
        time,
        offset: domain::Offset::UTC,
        hostname: "demo-host".to_owned(),
        label: String::new(),
        tags: vec![
            format!("{PLAN_TAG_PREFIX}home"),
            format!("{MACHINE_TAG_PREFIX}{}", agent.as_uuid().hyphenated()),
        ],
        paths: vec!["/home/demo".to_owned()],
        paths_truncated: false,
        tags_truncated: false,
    }
}

/// A machine whose listing of a repository it asks to maintain showed
/// another agent's snapshot of 3 days ago tells its hub so, and the hub
/// grants it no lease, though no other paired machine reports the
/// repository (§7.3, I1).
#[tokio::test]
async fn i1_a_session_reports_another_agents_recent_snapshots_and_is_granted_no_lease() {
    use domain::maintenance::NoLease;

    use crate::ports::OwnershipRegistry as _;

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing(start).await;
    leasing.others.listed(
        photos(),
        agent_id(1),
        start,
        &[tagged_by(
            agent_id(9),
            start - SignedDuration::from_hours(3 * 24),
        )],
    );
    leasing.sync.sync_once().await.unwrap();
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(held.binding(leasing.hub.clock.now()), None);
    assert_eq!(
        leasing.leases.permits(Some(&photos())).await,
        Err(NoLease::NoneHeld)
    );
}

/// A repository no listing has shown since the daemon started may hold
/// another agent's snapshots, so the session reports that it does, and
/// the hub grants no lease on it (§7.3, I1).
#[tokio::test]
async fn i1_a_session_reports_a_repository_never_listed_as_holding_another_agents_snapshots() {
    use domain::fleet::OutboxEpoch;

    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let never_listed = crate::sync::SyncWithHub::new(
        connecting(
            leasing.identity.clone(),
            Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
        ),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe3),
        ))),
        leasing.machine_clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_leases(
        leasing.configs.clone(),
        leasing.leases.clone(),
        leasing.operations.clone(),
        Arc::default(),
        leasing.drive.clone(),
    );
    never_listed.sync_once().await.unwrap();
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(held.binding(leasing.hub.clock.now()), None);
}

/// A machine that hasn't listed a repository it asks to maintain since it
/// started lists it before its first session, so that session reports
/// what the repository holds and the hub grants the lease, with no person
/// opening anything (§7.3; §16, decision 156; I1).
#[tokio::test]
async fn i1_a_session_lists_an_unlisted_repository_first_and_is_granted_its_lease() {
    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let engine = Arc::new(crate::fakes::ListingEngine::default());
    let sync = listing_first(
        &leasing,
        engine.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    );
    sync.sync_once().await.unwrap();
    assert_eq!(engine.listings(&photos()), 1);
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    let lease = held
        .binding(leasing.hub.clock.now())
        .expect("the hub granted a lease");
    assert_eq!(lease.holder, agent_id(1));
    assert_eq!(
        leasing
            .leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
}

/// A listing before a session that fails leaves the repository reported as
/// holding another agent's snapshots, so the hub grants nothing; the next
/// session lists it again, and is granted the lease once a listing succeeds
/// (decision 156, I1).
#[tokio::test]
async fn i1_a_failed_listing_before_a_session_is_refused_and_tried_again_at_the_next() {
    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let engine = Arc::new(crate::fakes::ListingEngine::default());
    engine.fails(photos(), true);
    let sync = listing_first(
        &leasing,
        engine.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    );
    sync.sync_once().await.unwrap();
    assert_eq!(engine.listings(&photos()), 1);
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(held.binding(leasing.hub.clock.now()), None);
    engine.fails(photos(), false);
    sync.sync_once().await.unwrap();
    assert_eq!(engine.listings(&photos()), 2);
    assert_eq!(
        leasing
            .leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
}

/// The machine's report of `photos`, as its sync sends it, with the floor
/// it holds and that floor's proof.
async fn reported_photos(leasing: &Leasing) -> domain::maintenance::RepositoryReports {
    use domain::maintenance::{RepositoryReport, RepositoryReports};
    use domain::planning::Maintenance;

    let report = RepositoryReport {
        repository: photos(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor: None,
    };
    RepositoryReports::new(leasing.leases.with_floors(vec![report]).await.unwrap())
}

/// Has the machine take a grant of `photos` at epoch `number`, signed by
/// `keys` at the hub's time for 7 days, as a hub granted it before the copy
/// it was restored from lost the grant; under the recovery number of the
/// floor the machine holds.
async fn take_grant_at(leasing: &Leasing, keys: &crate::pairing::HubKeys, number: u64) {
    use domain::fleet::GENERATION;
    use domain::maintenance::{Lease, LeaseEpoch};

    use crate::ports::LeaseCache as _;

    let held = leasing.cache.load().await.unwrap();
    let recovery_number = held
        .floors()
        .find(|(repository, _)| **repository == photos())
        .map(|(_, floor)| floor.recovery_number)
        .expect("the machine was granted photos before");
    let signed_at = leasing.hub.clock.now();
    let lease = Lease {
        holder: agent_id(1),
        epoch: LeaseEpoch::new(number).unwrap(),
        expires_at: signed_at
            .checked_add(SignedDuration::from_hours(7 * 24))
            .unwrap(),
    };
    let grants = crate::pairing::signed_grants(
        &FakeSigning,
        keys,
        agent_id(1),
        GENERATION,
        signed_at,
        vec![(photos(), lease)],
    )
    .unwrap();
    let refused = leasing
        .leases
        .take(&grants, recovery_number, leasing.machine_clock.now())
        .await
        .unwrap();
    assert_eq!(refused, vec![]);
}

/// A machine keeps each grant with the hub's signature over its entry
/// alone, and shows it back with its floor: the hub that signed it takes it
/// as proof of the epoch (decision 137).
#[tokio::test]
async fn i1_a_grant_is_kept_with_a_proof_its_hub_takes_back() {
    use domain::maintenance::LeaseEpoch;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let reports = reported_photos(&leasing).await;
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let proven = crate::pairing::proven_floors(&FakeSigning, &keys, agent_id(1), &reports);
    assert_eq!(
        proven
            .iter()
            .map(|floor| (floor.repository.clone(), floor.epoch, floor.held))
            .collect::<Vec<_>>(),
        vec![(photos(), LeaseEpoch::new(1).unwrap(), true)]
    );
}

/// A hub restored from an older copy hears a floor it signed above the
/// epoch it counts: it enters recovery mode and withholds its grants
/// (`GrantsWithheld`), and the machine keeps the lease it holds, which
/// runs out on its own (decision 137, I1).
#[tokio::test]
async fn i1_a_hub_that_hears_a_proven_floor_above_its_counter_withholds_its_grants() {
    use crate::ports::OwnershipRegistry as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let keys = leasing.hub.pairing.keys().await.unwrap();
    take_grant_at(&leasing, &keys, 5).await;
    let end = kept_end(&leasing.cache).await;
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    leasing.machine_clock.advance(SignedDuration::from_secs(60));
    leasing.hub.clock.advance(SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(kept_end(&leasing.cache).await, end, "nothing renewed");
    assert_eq!(
        leasing
            .leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(
        held.binding(leasing.hub.clock.now())
            .map(|lease| lease.epoch.get()),
        Some(1),
        "the hub granted nothing above its counter"
    );
}

/// A hub in recovery mode warns once that a machine's report found it
/// there, however many reports do; a person's confirmation ends it once
/// and says so, and a second confirmation finds nothing to end (decision
/// 137).
#[tokio::test]
async fn i1_recovery_mode_is_warned_of_once_and_a_confirmation_ends_it_once() {
    use std::net::{IpAddr, Ipv4Addr};

    use domain::access::step_up::StepUpConfirmation;

    use crate::pairing::RecoveryAsk;

    crate::test_log::capture_the_log();
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let keys = leasing.hub.pairing.keys().await.unwrap();
    take_grant_at(&leasing, &keys, 5).await;
    for _ in 0..3 {
        leasing.machine_clock.advance(SignedDuration::from_secs(60));
        leasing.hub.clock.advance(SignedDuration::from_secs(60));
        leasing.sync.sync_once().await.unwrap();
    }
    assert!(leasing.hub.pairing.recovering().await.unwrap());
    let warned = |text: &str| {
        crate::test_log::logged_by("app::pairing")
            .into_iter()
            .filter(|(level, line)| *level == log::Level::Warn && line.contains(text))
            .count()
    };
    assert_eq!(warned("proved a lease above what this hub counts"), 1);
    let ask = || RecoveryAsk {
        peer: IpAddr::V4(Ipv4Addr::LOCALHOST),
        beyond_loopback: false,
        confirmation: Some(
            StepUpConfirmation::parse(Fingerprint::of_key(keys.key()).to_string()).unwrap(),
        ),
    };
    assert_eq!(
        leasing.hub.pairing.end_recovery_asked(ask()).await,
        Ok(true)
    );
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(
        leasing.hub.pairing.end_recovery_asked(ask()).await,
        Ok(false)
    );
    assert_eq!(warned("recovery mode ended"), 1);
}

/// A floor whose proof another hub's key signed doesn't count: the hub
/// logs it, stays out of recovery mode and grants as before (decision 137,
/// "A report counts only with its proof").
#[tokio::test]
async fn i1_a_floor_another_hubs_key_signed_is_logged_and_doesnt_count() {
    crate::test_log::capture_the_log();
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let other = hub(2).pairing.keys().await.unwrap();
    take_grant_at(&leasing, &other, 5).await;
    let reports = reported_photos(&leasing).await;
    let keys = leasing.hub.pairing.keys().await.unwrap();
    assert_eq!(
        crate::pairing::proven_floors(&FakeSigning, &keys, agent_id(1), &reports),
        vec![]
    );
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    let unproven = format!(
        "agent {} reported an epoch floor of 5 on repository {}",
        agent_id(1).as_uuid(),
        photos().as_str()
    );
    assert!(
        warned.iter().any(|line| line.starts_with(&unproven)),
        "{warned:?}"
    );
}

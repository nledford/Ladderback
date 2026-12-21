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
        program_version: String::new(),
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
/// holding another agent's snapshots, so the hub grants nothing. A session
/// within 5 minutes of the failure, as after a reconnect, doesn't list it
/// again and is still refused, as no listing stands; the first session
/// after the 5 minutes lists it, and is granted the lease once the listing
/// succeeds (decision 156, #2217, I1).
#[tokio::test]
async fn i1_a_failed_listing_before_a_session_is_refused_until_one_after_5_minutes_succeeds() {
    use domain::maintenance::LISTING_RETRY_FIRST;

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
    // The repository could be listed now, but the machine waits.
    engine.fails(photos(), false);
    let minute = SignedDuration::from_mins(1);
    leasing.machine_clock.advance(LISTING_RETRY_FIRST - minute);
    leasing.hub.clock.advance(LISTING_RETRY_FIRST - minute);
    sync.sync_once().await.unwrap();
    assert_eq!(engine.listings(&photos()), 1);
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(held.binding(leasing.hub.clock.now()), None);
    assert_eq!(
        leasing.leases.permits(Some(&photos())).await,
        Err(domain::maintenance::NoLease::NoneHeld)
    );
    leasing.machine_clock.advance(minute);
    leasing.hub.clock.advance(minute);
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
pub(super) async fn take_grant_at(leasing: &Leasing, keys: &crate::pairing::HubKeys, number: u64) {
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
    let proven = crate::pairing::proven_floors(
        &FakeSigning,
        &keys,
        agent_id(1),
        &reports,
        leasing.hub.clock.now(),
    );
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
        Ok(crate::ownership::RecoveryEnd::Ended)
    );
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(warned("recovery mode ended"), 1, "the end is said");
    assert_eq!(
        leasing.hub.pairing.end_recovery_asked(ask()).await,
        Ok(crate::ownership::RecoveryEnd::NotRecovering)
    );
    assert_eq!(
        warned("recovery mode ended"),
        0,
        "a second confirmation says nothing"
    );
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
        crate::pairing::proven_floors(
            &FakeSigning,
            &keys,
            agent_id(1),
            &reports,
            leasing.hub.clock.now()
        ),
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

/// The hub's binding lease on `photos`, as its epoch and end.
async fn binding_of(leasing: &Leasing) -> Option<(u64, Timestamp)> {
    use crate::ports::OwnershipRegistry as _;

    let held = leasing.owners.ownership(&photos()).await.unwrap();
    held.binding(leasing.hub.clock.now())
        .map(|lease| (lease.epoch.get(), lease.expires_at))
}

/// Moves the machine's clock and the hub's on by `by`.
fn advance(leasing: &Leasing, by: SignedDuration) {
    leasing.machine_clock.advance(by);
    leasing.hub.clock.advance(by);
}

/// A holder's floor, which the hub's key signed before it was recovered,
/// proves its lease to the recovered hub: the lease renews at its epoch,
/// and the floor, which the recovery outranks, puts the hub in no recovery
/// mode (decision 194, I1).
#[tokio::test]
async fn i1_a_holders_lease_renews_after_the_hub_is_recovered() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let end = kept_end(&leasing.cache).await.unwrap();
    let (_, granted_until) = binding_of(&leasing).await.unwrap();
    super::recovery::recover(&leasing.hub).await;
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let reports = reported_photos(&leasing).await;
    let proven = crate::pairing::proven_floors(
        &FakeSigning,
        &keys,
        agent_id(1),
        &reports,
        leasing.hub.clock.now(),
    );
    assert_eq!(
        proven
            .iter()
            .map(|floor| (floor.epoch.get(), floor.held, floor.outranked))
            .collect::<Vec<_>>(),
        [(1, true, true)]
    );
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    let (epoch, until) = binding_of(&leasing).await.unwrap();
    assert_eq!(epoch, 1);
    assert!(until > granted_until, "the hub renewed it");
    assert!(
        kept_end(&leasing.cache).await.unwrap() > end,
        "the holder renewed it"
    );
}

/// A floor a leaked key set above the hub's counter, shown to the hub
/// once it is recovered, is outranked by the recovery: the hub stays out
/// of recovery mode and counts nothing above its own epochs (decision
/// 137, I1).
#[tokio::test]
async fn i1_a_recovery_outranks_a_floor_a_leaked_key_set() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let leaked = leasing.hub.pairing.keys().await.unwrap();
    super::recovery::recover(&leasing.hub).await;
    take_grant_at(&leasing, &leaked, 1000).await;
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let reports = reported_photos(&leasing).await;
    let proven = crate::pairing::proven_floors(
        &FakeSigning,
        &keys,
        agent_id(1),
        &reports,
        leasing.hub.clock.now(),
    );
    assert_eq!(
        proven
            .iter()
            .map(|floor| (floor.epoch.get(), floor.outranked))
            .collect::<Vec<_>>(),
        [(1000, true)]
    );
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(binding_of(&leasing).await.map(|(epoch, _)| epoch), Some(1));
}

/// After a recovery, a floor signed by a key outside the hub's chain
/// proves nothing, as before, where the key the recovery replaced proves
/// one: the hub stays out of recovery mode though the floor is above its
/// counter, and renews nothing (decision 194, I1).
#[tokio::test]
async fn i1_a_floor_a_key_outside_the_recovered_hubs_chain_signed_proves_nothing() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let (_, granted_until) = binding_of(&leasing).await.unwrap();
    super::recovery::recover(&leasing.hub).await;
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let proven = |reports| {
        crate::pairing::proven_floors(
            &FakeSigning,
            &keys,
            agent_id(1),
            reports,
            leasing.hub.clock.now(),
        )
    };
    let chained = reported_photos(&leasing).await;
    assert_eq!(proven(&chained).len(), 1);
    let other = hub(2).pairing.keys().await.unwrap();
    take_grant_at(&leasing, &other, 2).await;
    let outside = reported_photos(&leasing).await;
    assert_eq!(proven(&outside), vec![]);
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(binding_of(&leasing).await, Some((1, granted_until)));
}

/// A floor the key a recovery replaced signed proves a lease until a
/// lease's life and its grace past the recovery, on the hub's clock, and
/// nothing from then on: by then each honest lease that key signed was
/// renewed under the new key or ran out, so a leaked key can't hold one
/// longer (decision 194, I1).
#[tokio::test]
async fn i1_a_replaced_keys_floor_proves_nothing_once_its_recovery_is_a_lease_and_grace_old() {
    use domain::maintenance::{LEASE_GRACE, LEASE_LIFE};

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    super::recovery::recover(&leasing.hub).await;
    let end = leasing
        .hub
        .clock
        .now()
        .checked_add(LEASE_LIFE)
        .and_then(|at| at.checked_add(LEASE_GRACE))
        .unwrap();
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let reports = reported_photos(&leasing).await;
    let proven = |now| {
        crate::pairing::proven_floors(&FakeSigning, &keys, agent_id(1), &reports, now)
            .iter()
            .map(|floor| (floor.epoch.get(), floor.outranked))
            .collect::<Vec<_>>()
    };
    assert_eq!(proven(end - SignedDuration::from_secs(1)), [(1, true)]);
    assert_eq!(proven(end), []);
}

/// A recovery whose `hub-key` was lost keeps no replaced key, so the
/// holder's floor proves nothing: its claim is refused, it lets go of its
/// lease, and once the hub's lease runs out its next claim is granted at
/// the next epoch. No second owner meanwhile (decision 194, I1).
#[tokio::test]
async fn i1_after_a_recovery_of_a_lost_key_the_holder_waits_out_its_lease() {
    use domain::maintenance::NoLease;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let (_, granted_until) = binding_of(&leasing).await.unwrap();
    leasing.hub.identity.lose_seed(SeedFile::HubKey);
    super::recovery::recover(&leasing.hub).await;
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    assert_eq!(binding_of(&leasing).await, Some((1, granted_until)));
    assert_eq!(
        leasing.leases.permits(Some(&photos())).await,
        Err(NoLease::NoneHeld)
    );
    advance(&leasing, SignedDuration::from_hours(7 * 24 + 2));
    // The machine listed `photos` again meanwhile, and found no other
    // agent's snapshots.
    leasing
        .others
        .listed(photos(), agent_id(1), leasing.machine_clock.now(), &[]);
    leasing.sync.sync_once().await.unwrap();
    assert_eq!(binding_of(&leasing).await.map(|(epoch, _)| epoch), Some(2));
    assert!(leasing.leases.permits(Some(&photos())).await.is_ok());
}

/// A recovered hub still hears a floor its current key signed above its
/// counter, as a hub rewound again after its recovery would: the recovery
/// outranks only the keys it replaced, so the floor puts the hub in
/// recovery mode (decision 194, I1).
#[tokio::test]
async fn i1_a_recovered_hub_rewound_again_enters_recovery_mode() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    super::recovery::recover(&leasing.hub).await;
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    let keys = leasing.hub.pairing.keys().await.unwrap();
    take_grant_at(&leasing, &keys, 5).await;
    let reports = reported_photos(&leasing).await;
    let proven = crate::pairing::proven_floors(
        &FakeSigning,
        &keys,
        agent_id(1),
        &reports,
        leasing.hub.clock.now(),
    );
    assert_eq!(
        proven
            .iter()
            .map(|floor| (floor.epoch.get(), floor.outranked))
            .collect::<Vec<_>>(),
        [(5, false)]
    );
    advance(&leasing, SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(leasing.hub.pairing.recovering().await.unwrap());
}

/// While the hub's recovery hold runs, its machine is granted nothing, and
/// the hub says so once, however many reports ask; a lease the machine
/// holds from the old hub is kept to its end (decision 185).
#[tokio::test]
async fn i1_a_held_hub_grants_nothing_and_says_so_once() {
    use domain::fleet::GENERATION;
    use domain::maintenance::{Lease, LeaseEpoch};

    use crate::ports::Identity as _;

    crate::test_log::capture_the_log();
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing_held(start, Some(domain::fleet::RecoveryHold::new(start))).await;
    for _ in 0..3 {
        leasing.sync.sync_once().await.unwrap();
        advance(&leasing, SignedDuration::from_secs(60));
    }
    assert_eq!(kept_end(&leasing.cache).await, None, "nothing granted");
    // A lease the old hub granted, under the same keys, before it died.
    let keys = leasing.hub.pairing.keys().await.unwrap();
    let pin = leasing.identity.pin().await.unwrap().expect("paired");
    let signed_at = leasing.hub.clock.now();
    let grants = crate::pairing::signed_grants(
        &FakeSigning,
        &keys,
        agent_id(1),
        GENERATION,
        signed_at,
        vec![(
            photos(),
            Lease {
                holder: agent_id(1),
                epoch: LeaseEpoch::new(1).unwrap(),
                expires_at: signed_at
                    .checked_add(SignedDuration::from_hours(7 * 24))
                    .unwrap(),
            },
        )],
    )
    .unwrap();
    let refused = leasing
        .leases
        .take(&grants, pin.recovery_number, leasing.machine_clock.now())
        .await
        .unwrap();
    assert_eq!(refused, [], "the machine takes the old hub's grant");
    let end = kept_end(&leasing.cache).await;
    assert!(end.is_some(), "a live lease");
    for _ in 0..3 {
        advance(&leasing, SignedDuration::from_secs(60));
        leasing.sync.sync_once().await.unwrap();
    }
    assert_eq!(
        kept_end(&leasing.cache).await,
        end,
        "the held hub's answer keeps the live lease to its end"
    );
    assert_eq!(
        leasing
            .leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing")
        .into_iter()
        .filter(|(level, line)| *level == log::Level::Warn && line.contains("recovery hold"))
        .map(|(_, line)| line)
        .collect();
    assert_eq!(
        warned,
        [format!(
            "agent {} asked for its leases while this hub's recovery hold runs: the hub grants \
             and renews no lease, moves no owner and runs no maintenance of its own until the \
             hold has run 7 days and an hour on its monotonic clock, and the machine keeps the \
             leases it holds until they run out",
            agent_id(1).as_uuid()
        )]
    );
}

//! Tests of the leases a session takes and releases (I1).

use super::*;

/// A sync of the machine `leasing` sets up, on a connection that loses the
/// hub's answer to each release.
fn losing_released(leasing: &Leasing) -> crate::sync::SyncWithHub {
    use domain::fleet::OutboxEpoch;

    let connector = Arc::new(Watching {
        hub: Some(leasing.hub.pairing.clone()),
        drop_released: true,
        ..Watching::default()
    });
    crate::sync::SyncWithHub::new(
        connecting(leasing.identity.clone(), connector),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe2),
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
        leasing.others.clone(),
        leasing.drive.clone(),
    )
}

/// A sync says in its `Hello` what pairing changes on the machine, from
/// its configuration (#2218).
#[tokio::test]
async fn a_sync_says_what_pairing_changes_in_its_hello() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let hellos = sent_of(&leasing.connector, &domain::fleet::hello_kind());
    let hello = api::sync::HelloPayload::from_bytes(hellos.last().unwrap()).unwrap();
    assert_eq!(
        hello.summary,
        Some(api::sync::PairingSummaryPayload {
            pausing: vec!["photos".to_owned()],
            pausing_more: 0,
            hub_commands: true,
            left_out: vec![],
            left_out_more: 0,
        })
    );
}

/// What a sync's `Hello` says the report leaves out is what the report
/// then does: a repository given to the hub that the machine keeps a floor
/// on, as after its hub's recovery, weighs with its floor, so fewer fit the
/// pages than without (#2218).
#[tokio::test]
async fn a_syncs_hello_leaves_out_what_its_report_does() {
    use crate::ports::{ConfigStore as _, LeaseCache as _};
    use domain::fleet::{SIGNATURE_BYTES, Signature};
    use domain::maintenance::{EpochFloor, FloorProof, HeldLeases, LeaseEpoch};

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let photos_only = leasing.configs.load().await.unwrap();
    let (_, photos) = photos_only.repositories().iter().next().unwrap();
    let ids: Vec<_> = (0..73_u8)
        .map(|n| domain::RepositoryId::parse(&format!("{:02x}", n + 1).repeat(32)).unwrap())
        .collect();
    let repositories = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let name = domain::RepositoryAlias::parse(&format!("repo-{n:02}")).unwrap();
            let entry = domain::planning::RepositoryConfig {
                id: Some(id.clone()),
                maintenance: domain::planning::Maintenance::Hub,
                ..photos.clone()
            };
            (name, entry)
        })
        .collect();
    let config = domain::planning::AgentConfig::new(
        photos_only.agent().clone(),
        domain::planning::Hooks::default(),
        repositories,
        vec![],
    )
    .unwrap();
    leasing.configs.save(&config).await.unwrap();
    let said = async || {
        leasing.sync.sync_once().await.unwrap();
        let hellos = sent_of(&leasing.connector, &domain::fleet::hello_kind());
        let hello = api::sync::HelloPayload::from_bytes(hellos.last().unwrap()).unwrap();
        hello.summary.map(|summary| summary.left_out)
    };
    assert_eq!(said().await, Some(vec![]), "all fit with no floor");
    let floor = EpochFloor {
        recovery_number: 0,
        generation: 1,
        epoch: LeaseEpoch::new(1).unwrap(),
    };
    let mut signature = [0; SIGNATURE_BYTES];
    signature[..KEY_BYTES].fill(7);
    let proof = FloorProof {
        expires_at: Timestamp::from_second(1_800_604_800).unwrap(),
        signature: Signature::from_bytes(signature).unwrap(),
    };
    let floors = HeldLeases::from_parts(
        [],
        ids.iter().map(|id| (id.clone(), floor)),
        ids.iter().map(|id| (id.clone(), proof)),
    );
    leasing.cache.save(&floors).await.unwrap();
    assert_eq!(said().await, Some(vec!["repo-72".to_owned()]));
}

/// A machine lets go of a lease before it sends its release, so a release
/// the hub took but whose answer was lost leaves the machine holding
/// nothing: were the entry to ask to maintain the repository again, it
/// runs nothing under a lease the hub may have granted elsewhere (§7.3,
/// I1).
#[tokio::test]
async fn i1_a_release_whose_answer_is_lost_leaves_the_machine_holding_nothing() {
    use domain::maintenance::NoLease;
    use domain::planning::Maintenance;

    use crate::ports::ConfigStore as _;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    assert_eq!(
        leasing
            .leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
    leasing
        .configs
        .save(&photos_config(Maintenance::Hub))
        .await
        .unwrap();
    assert!(losing_released(&leasing).sync_once().await.is_err());
    assert_eq!(leasing.leases.held().await.unwrap(), vec![]);
    leasing
        .configs
        .save(&photos_config(Maintenance::Local))
        .await
        .unwrap();
    assert_eq!(
        leasing.leases.permits(Some(&photos())).await,
        Err(NoLease::NoneHeld)
    );
}

/// The hub's start opens its start window, which waits for every machine
/// approved before the start and for none approved since: one approved
/// since holds no grant the hub may have lost (§16, decision 178).
#[tokio::test]
async fn i1_the_hubs_start_window_waits_for_no_machine_approved_since_its_start() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    paired(&leasing.hub, 2).await;
    let waiting = leasing
        .hub
        .registry
        .agent(agent_id(2))
        .await
        .unwrap()
        .unwrap();
    leasing
        .hub
        .pairing
        .approve(&waiting)
        .await
        .unwrap()
        .unwrap();

    leasing.sync.sync_once().await.unwrap();
    assert!(
        matches!(leasing.leases.permits(Some(&photos())).await, Ok(Some(_))),
        "the machine approved since the start isn't waited for"
    );
}

/// A machine sends its release only once its drive holds its letting go:
/// the hub may grant the repository to another machine as soon as it
/// takes the release, so a power cut must not bring the lease back here.
/// One whose flush fails sends nothing, and the hub counts the lease until
/// it runs out. The hub flushes its new grant before it signs it, and
/// neither side flushes a renewal (§7.3, I1; §16, decision 178).
#[tokio::test]
async fn i1_a_release_goes_out_only_once_the_machines_drive_holds_it() {
    use domain::planning::Maintenance;

    use crate::ports::{ConfigStore as _, OwnershipRegistry as _, StoreError};

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    for fails in [false, true] {
        let leasing = leasing(start).await;
        leasing.sync.sync_once().await.unwrap();
        assert_eq!(leasing.hub_drive.flushed(), 1, "the new grant");
        leasing.sync.sync_once().await.unwrap();
        assert_eq!(leasing.hub_drive.flushed(), 1, "a renewal isn't flushed");
        assert_eq!(leasing.drive.flushed(), 0, "taking a grant flushes nothing");

        leasing
            .configs
            .save(&photos_config(Maintenance::Hub))
            .await
            .unwrap();
        if fails {
            leasing.drive.fail(StoreError::Unavailable {
                detail: "the drive".to_owned(),
            });
        }
        assert_eq!(leasing.sync.sync_once().await.is_err(), fails);
        assert_eq!(leasing.drive.flushed(), usize::from(!fails));
        let held = leasing.owners.ownership(&photos()).await.unwrap();
        assert_eq!(
            held.binding(leasing.hub.clock.now()).is_some(),
            fails,
            "the hub took the release only once the drive held it"
        );
        assert_eq!(leasing.leases.held().await.unwrap(), vec![]);
    }
}

/// A machine releases nothing while a maintenance of the repository runs
/// here, though its entry no longer asks to maintain it: the hub would
/// otherwise grant the repository to another machine mid-run. It holds the
/// release back, maintains nothing more under the lease, and sends the
/// release at the first sync after the run ends (§7.3, I1; #2561).
#[tokio::test]
async fn i1_a_lease_is_not_released_while_maintenance_runs_on_its_repository() {
    use domain::execution::{Operation, OperationKind, Target, Trigger};
    use domain::planning::Maintenance;

    use crate::ports::{ConfigStore as _, OperationStore as _, OwnershipRegistry as _, Start};

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let at = leasing.machine_clock.now();
    let target = Target {
        plan: None,
        repository: Some(photos()),
    };
    let id = domain::OperationId::from_uuid(Uuid::from_u128(0x0619));
    let mut prune = Operation::queue(id, OperationKind::Prune, Trigger::Manual, target, at);
    prune.start(at).unwrap();
    assert_eq!(
        leasing.operations.try_start(&prune).await,
        Ok(Start::Started)
    );
    leasing
        .configs
        .save(&photos_config(Maintenance::Hub))
        .await
        .unwrap();
    leasing.sync.sync_once().await.unwrap();
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(
        held.binding(leasing.hub.clock.now())
            .map(|lease| lease.holder),
        Some(agent_id(1)),
        "the hub still counts the lease"
    );
    assert!(
        leasing.leases.permits(Some(&photos())).await.is_err(),
        "nothing more runs under a lease held back for its release"
    );

    prune.succeed(leasing.machine_clock.now()).unwrap();
    leasing.operations.save(&prune, None).await.unwrap();
    leasing.sync.sync_once().await.unwrap();
    let held = leasing.owners.ownership(&photos()).await.unwrap();
    assert_eq!(
        held.binding(leasing.hub.clock.now()),
        None,
        "the first sync after the run released the lease"
    );
}

/// A sync started anew on `leasing`'s machine, as its daemon is after a
/// restart: its leases read from the same cache, nothing it held in memory
/// kept.
fn restarted(
    leasing: &Leasing,
) -> (
    Arc<crate::leases::MaintenanceLeases>,
    crate::sync::SyncWithHub,
) {
    use domain::fleet::OutboxEpoch;

    let leases = Arc::new(crate::leases::MaintenanceLeases::new(
        leasing.identity.clone(),
        leasing.cache.clone(),
        leasing.machine_clock.clone(),
    ));
    let sync = crate::sync::SyncWithHub::new(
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
        leases.clone(),
        leasing.operations.clone(),
        leasing.others.clone(),
        leasing.drive.clone(),
    );
    (leases, sync)
}

/// Who the hub counts as holding `leasing`'s lease on `photos`, now.
async fn holder(leasing: &Leasing) -> Option<domain::AgentId> {
    use crate::ports::OwnershipRegistry as _;

    leasing
        .owners
        .ownership(&photos())
        .await
        .unwrap()
        .binding(leasing.hub.clock.now())
        .map(|lease| lease.holder)
}

/// A release a long backup's lean holds back, once its entry gives
/// maintenance to the hub, is sent at the first sync after the backup
/// ends, so the hub can grant the repository at once. Meanwhile the
/// machine maintains nothing under the lease, even once its entry asks to
/// maintain the repository again and the hub, which doesn't renew a lease
/// the machine no longer shows it holds, still counts it; the release stays
/// held back for when the entry gives the repository back. A daemon
/// started again in between forgets the held-back release, and the lease
/// runs out at the hub, as it did before (§7.3, I1, I3; decision 257;
/// #2561).
#[tokio::test]
async fn i1_a_release_a_backup_held_back_is_sent_at_the_first_sync_after_it_ends() {
    use domain::maintenance::NoLease;
    use domain::planning::Maintenance;

    use crate::ports::{ConfigStore as _, OwnershipRegistry as _};

    for restart in [false, true] {
        let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
        leasing.sync.sync_once().await.unwrap();
        let leaning = leasing.leases.lean(&photos()).expect("nothing releases it");
        leasing
            .configs
            .save(&photos_config(Maintenance::Hub))
            .await
            .unwrap();
        leasing.sync.sync_once().await.unwrap();
        assert_eq!(
            holder(&leasing).await,
            Some(agent_id(1)),
            "the backup leans on the lease"
        );
        assert_eq!(
            leasing.leases.permits(Some(&photos())).await,
            Err(NoLease::NoneHeld),
            "a lease held back for its release permits nothing"
        );
        leasing
            .configs
            .save(&photos_config(Maintenance::Local))
            .await
            .unwrap();
        leasing.sync.sync_once().await.unwrap();
        let ownership = leasing.owners.ownership(&photos()).await.unwrap();
        let granted = ownership
            .binding(leasing.hub.clock.now())
            .expect("the hub counts a lease");
        assert_eq!(granted.holder, agent_id(1));
        assert_eq!(
            leasing.leases.permits(Some(&photos())).await,
            Err(NoLease::NoneHeld),
            "asked for again, it maintains nothing: the hub doesn't renew a lease the machine \
             no longer shows it holds"
        );
        leasing
            .configs
            .save(&photos_config(Maintenance::Hub))
            .await
            .unwrap();
        leasing.sync.sync_once().await.unwrap();
        assert_eq!(
            holder(&leasing).await,
            Some(agent_id(1)),
            "the backup still leans on the lease"
        );
        assert_eq!(
            leasing.leases.permits(Some(&photos())).await,
            Err(NoLease::NoneHeld),
            "held back again, it permits nothing"
        );

        drop(leaning);
        let started_again = restart.then(|| restarted(&leasing));
        let (leases, sync) = match &started_again {
            Some((leases, sync)) => (leases, sync),
            None => (&leasing.leases, &leasing.sync),
        };
        sync.sync_once().await.unwrap();
        assert_eq!(
            holder(&leasing).await,
            restart.then_some(agent_id(1)),
            "released once the backup ended, unless the daemon started again"
        );
        assert_eq!(
            leases.permits(Some(&photos())).await,
            Err(NoLease::NoneHeld)
        );
        if !restart {
            sync.sync_once().await.unwrap();
            let releases = leasing
                .connector
                .sent()
                .iter()
                .filter(|text| {
                    matches!(
                        api::sync::AgentFrame::from_text(text),
                        Ok(api::sync::AgentFrame::Signed { kind, .. }) if kind == "ReleaseAck"
                    )
                })
                .count();
            assert_eq!(releases, 1, "a release sent isn't held back any more");
        }
    }
}

/// A held-back release whose sending fails, here as the machine's drive
/// can't flush, is still held back: the next sync sends it, rather than
/// leaving the lease to run out at the hub (I1; #2561).
#[tokio::test]
async fn i1_a_held_back_release_that_fails_is_sent_at_the_next_sync() {
    use domain::planning::Maintenance;

    use crate::ports::{ConfigStore as _, StoreError};

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.sync.sync_once().await.unwrap();
    let leaning = leasing.leases.lean(&photos()).expect("nothing releases it");
    leasing
        .configs
        .save(&photos_config(Maintenance::Hub))
        .await
        .unwrap();
    leasing.sync.sync_once().await.unwrap();
    drop(leaning);
    leasing.drive.fail(StoreError::Unavailable {
        detail: "the drive".to_owned(),
    });
    assert!(leasing.sync.sync_once().await.is_err());
    assert_eq!(
        holder(&leasing).await,
        Some(agent_id(1)),
        "nothing was sent"
    );
    leasing.drive.recover();
    leasing.sync.sync_once().await.unwrap();
    assert_eq!(holder(&leasing).await, None, "the next sync released it");
}

/// With no report to send, the agent's sync loop asks for its grants once
/// it starts and again every 15 minutes, so a lease its hub renews never
/// runs out while the hub can be reached (§7.3, I1).
#[tokio::test]
async fn i1_the_sync_loop_asks_for_grants_at_its_start_and_every_15_minutes() {
    use crate::sync::{GRANTS_EVERY, POLL};

    let Leasing {
        cache,
        machine_clock,
        sync,
        ..
    } = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let polls = usize::try_from(GRANTS_EVERY.as_secs() / POLL.as_secs()).unwrap();
    let cache_seen = cache.clone();
    let clock = machine_clock.clone();
    // The first session, at the loop's start, takes the hub's grant.
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let runner = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            tokio::select! {
                () = sync.run() => unreachable!("the sync loop runs until it is stopped"),
                _ = stopped => {}
            }
        });
    });
    let mut ends = Vec::new();
    for _ in 0..=polls {
        let next = next_wait(&clock).await;
        ends.push(kept_end(&cache_seen).await);
        clock.advance(next);
    }
    stop.send(()).unwrap();
    runner.join().unwrap();
    let first = ends
        .first()
        .copied()
        .flatten()
        .expect("granted at the start");
    // Until 15 minutes have passed the loop asks for nothing more; at 15
    // minutes it asks again, and its lease reaches 15 minutes further.
    assert!(
        ends.iter().take(polls).all(|end| *end == Some(first)),
        "{ends:?}"
    );
    assert_eq!(
        ends.last().copied().flatten(),
        first.checked_add(GRANTS_EVERY).ok(),
        "{ends:?}"
    );
}

/// A sync loop whose listing of a repository fails doesn't list it again
/// at each 15-minute exchange of leases: it waits 5 minutes after the
/// first failure, then twice as long each time, so after the failures at
/// its start, at 15 and at 30 minutes it skips the listing at 45, waiting
/// 20 minutes from the last (#2217).
#[tokio::test]
async fn a_sync_loop_waits_longer_after_each_failed_listing_than_its_exchanges_do() {
    use crate::sync::{GRANTS_EVERY, POLL};

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let engine = Arc::new(crate::fakes::ListingEngine::default());
    engine.fails(photos(), true);
    let sync = listing_first(
        &leasing,
        engine.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    );
    let polls = usize::try_from(GRANTS_EVERY.as_secs() / POLL.as_secs()).unwrap();
    let clock = leasing.machine_clock.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let runner = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            tokio::select! {
                () = sync.run() => unreachable!("the sync loop runs until it is stopped"),
                _ = stopped => {}
            }
        });
    });
    // The listings so far at the start of the loop, and once each exchange
    // at 15, 30 and 45 minutes has run.
    let mut listed = Vec::new();
    for poll in 0..=3 * polls {
        let next = next_wait(&clock).await;
        if poll % polls == 0 {
            listed.push(engine.listings(&photos()));
        }
        clock.advance(next);
    }
    stop.send(()).unwrap();
    runner.join().unwrap();
    assert_eq!(listed, [1, 2, 3, 3]);
}

/// A sync loop whose connections keep dropping lists a repository at each
/// new connection's first look while no listing stands, but after a
/// failed listing it waits 5 minutes, then 10, however often it connects
/// again meanwhile (#2217).
#[tokio::test]
async fn a_sync_loop_that_reconnects_doesnt_list_again_inside_the_wait() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let engine = Arc::new(crate::fakes::ListingEngine::default());
    engine.fails(photos(), true);
    // Each link drops once the machine has claimed on it.
    leasing.connector.lose_grant_pages_from(1);
    let sync = listing_first(&leasing, engine.clone(), leasing.connector.clone());
    let running = tokio::spawn(async move { sync.run().await });
    let start = leasing.machine_clock.now();
    let connects = || {
        leasing
            .connector
            .sent()
            .iter()
            .filter(|text| matches!(AgentFrame::from_text(text), Ok(AgentFrame::Connect { .. })))
            .count()
    };
    // The listings and connections so far once the clock has passed each
    // of these minutes.
    let mut seen = Vec::new();
    for minute in [4, 14, 29] {
        let until = start + SignedDuration::from_mins(minute);
        while leasing.machine_clock.now() < until {
            let next = next_wait(&leasing.machine_clock).await;
            leasing.machine_clock.advance(next);
        }
        next_wait(&leasing.machine_clock).await;
        seen.push((engine.listings(&photos()), connects()));
    }
    running.abort();
    let listed: Vec<usize> = seen.iter().map(|(listed, _)| *listed).collect();
    assert_eq!(listed, [1, 2, 3], "{seen:?}");
    assert!(
        seen.windows(2).all(|pair| pair[1].1 > pair[0].1 + 1),
        "the loop connected again and again: {seen:?}"
    );
}

/// A configuration the agent can't read is its own trouble, not its
/// hub's: the sync loop asks for no leases but keeps its one connection,
/// with its heartbeats, so the machine stays online (§7.2; §16, decision
/// 159).
#[tokio::test]
async fn an_unreadable_configuration_keeps_the_connection_to_the_hub() {
    use domain::fleet::OutboxEpoch;

    use crate::sync::{POLL, SyncWithHub};

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let Leasing {
        hub,
        leases,
        operations,
        others,
        identity,
        machine_clock,
        ..
    } = leasing(start).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        machine_clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_leases(
        Arc::new(UnreadableConfig),
        leases,
        operations,
        others,
        Arc::new(crate::fakes::InMemoryDriveFlush::default()),
    );
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let runner = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            tokio::select! {
                () = sync.run() => unreachable!("the sync loop runs until it is stopped"),
                _ = stopped => {}
            }
        });
    });
    // A minute of polls, two heartbeats among them.
    let polls = 60 / POLL.as_secs();
    for _ in 0..polls {
        let next = next_wait(&machine_clock).await;
        machine_clock.advance(next);
    }
    // Online while the loop runs: stopping it lets go of the connection.
    assert!(hub.pairing.is_online(agent_id(1)));
    stop.send(()).unwrap();
    runner.join().unwrap();
    assert_eq!(connector.routes().len(), 1, "one connection held");
}

/// An approved agent's session asks for its leases: the hub grants the
/// lease on the repository it maintains, signed at the hub's time, and the
/// agent holds it for the lease's life on that time though its own clock
/// runs 3 days behind; once its entry no longer asks to maintain the
/// repository, the next session releases the lease and the hub ends it
/// (§7.2, §7.3, I1).
#[tokio::test]
async fn i1_a_session_takes_the_hubs_grants_on_its_time_and_releases_what_isnt_asked_for() {
    use domain::maintenance::NoLease;
    use domain::planning::Maintenance;

    use crate::ports::{ConfigStore as _, OwnershipRegistry as _};
    use crate::sync::Synced;

    // The machine's clock runs 3 days behind the hub's.
    let behind = Timestamp::from_second(1_800_000_000 - 3 * 24 * 3600).unwrap();
    let Leasing {
        hub,
        owners,
        configs,
        leases,
        machine_clock,
        sync,
        ..
    } = leasing(behind).await;
    assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: 0 }));
    let held = owners.ownership(&photos()).await.unwrap();
    let lease = held
        .binding(hub.clock.now())
        .expect("the hub granted a lease");
    assert_eq!(lease.holder, agent_id(1));
    assert_eq!(
        leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
    // 7 days less a minute later on both clocks, the lease still holds; at
    // 7 days it ran out, whatever the machine's own clock says.
    machine_clock.advance(SignedDuration::from_secs(7 * 24 * 3600 - 60));
    assert_eq!(
        leases
            .permits(Some(&photos()))
            .await
            .map(|epoch| epoch.is_some()),
        Ok(true)
    );
    machine_clock.advance(SignedDuration::from_secs(60));
    assert_eq!(leases.permits(Some(&photos())).await, Err(NoLease::RanOut));
    // Back within the lease, the entry gives maintenance to the hub: the
    // next session releases the lease, and the hub ends it.
    machine_clock.set_back(SignedDuration::from_secs(3600));
    configs
        .save(&photos_config(Maintenance::Hub))
        .await
        .unwrap();
    assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: 0 }));
    assert_eq!(leases.held().await.unwrap(), vec![]);
    let ended = owners.ownership(&photos()).await.unwrap();
    assert_eq!(ended.binding(hub.clock.now()), None);
}

/// The repository numbered `n`, whose IDs sort as their numbers do.
pub(super) fn numbered(n: u8) -> domain::RepositoryId {
    domain::RepositoryId::parse(&format!("{n:064x}")).unwrap()
}

/// `leasing`'s machine keeps `hub-0` to `hub-2`, the repositories with the
/// 3 lowest IDs, for the hub to maintain, and asks to maintain `local-3`
/// to `local-12` itself, each listed and holding no other machine's
/// snapshots; its configuration.
async fn ten_of_its_own(leasing: &Leasing) -> domain::planning::AgentConfig {
    use std::collections::BTreeMap;

    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig,
        RepositorySettings,
    };
    use domain::secrets::{SecretRef, SecretValue};

    use crate::ports::ConfigStore as _;

    let entry = |n: u8, maintenance| RepositoryConfig {
        locations: Default::default(),
        id: Some(numbered(n)),
        settings: RepositorySettings {
            repository: format!("/srv/{n}"),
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
    let repositories = (0..3)
        .map(|n| (format!("hub-{n}"), entry(n, Maintenance::Hub)))
        .chain((3..13).map(|n| (format!("local-{n}"), entry(n, Maintenance::Local))))
        .map(|(name, entry)| (domain::RepositoryAlias::parse(&name).unwrap(), entry))
        .collect();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        Vec::new(),
    )
    .unwrap();
    leasing.configs.save(&config).await.unwrap();
    for n in 0..13 {
        leasing
            .others
            .listed(numbered(n), agent_id(1), leasing.machine_clock.now(), &[]);
    }
    config
}

/// A machine that gives the 3 repositories with the lowest IDs to the hub
/// and maintains 10 others itself reports to a hub before pages the first
/// 9 of its own by ID, which the hub grants, and the 10th's standing says
/// it was left out of the report: the report and the pause agree (#2046,
/// #2213).
#[tokio::test]
async fn a_session_reports_the_repositories_the_machine_maintains_ahead_of_the_hubs() {
    use domain::maintenance::{MaintenanceStanding, PauseReason};

    use crate::sync::Synced;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.connector.before_pages();
    let config = ten_of_its_own(&leasing).await;
    assert_eq!(
        leasing.sync.sync_once().await,
        Ok(Synced::Replayed { sent: 0 })
    );
    let held: Vec<domain::RepositoryId> = leasing
        .leases
        .held()
        .await
        .unwrap()
        .into_iter()
        .map(|(repository, _)| repository)
        .collect();
    assert_eq!(held, (3..12).map(numbered).collect::<Vec<_>>());
    let standings = leasing
        .leases
        .standings(&config, Some(true), &Default::default())
        .await;
    let alias = |name: &str| domain::RepositoryAlias::parse(name).unwrap();
    assert!(matches!(
        standings.get(&alias("local-11")),
        Some(MaintenanceStanding::Maintaining { .. })
    ));
    assert_eq!(
        standings.get(&alias("local-12")),
        Some(&MaintenanceStanding::Paused {
            reason: PauseReason::LeftOutOfReport,
            since: None
        })
    );
}

/// Each repository the machine gives to the hub that its report to a hub
/// before pages leaves out is warned of once a daemon run, by its alias,
/// as nothing on its page says the hub doesn't know the machine uses it; a
/// claim left out isn't, as its standing says so (#2046, #2213).
#[tokio::test]
async fn a_repository_given_to_the_hub_and_left_out_of_the_report_is_warned_of_once() {
    use crate::sync::Synced;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    leasing.connector.before_pages();
    ten_of_its_own(&leasing).await;
    crate::test_log::capture_the_log();
    for _ in 0..2 {
        assert_eq!(
            leasing.sync.sync_once().await,
            Ok(Synced::Replayed { sent: 0 })
        );
    }
    let logged = crate::test_log::logged_by("app::sync");
    let left_out: Vec<_> = logged
        .iter()
        .filter(|(_, line)| line.starts_with("the report to the hub leaves out"))
        .collect();
    assert_eq!(left_out.len(), 3, "{logged:?}");
    for (n, (level, line)) in left_out.iter().enumerate() {
        assert_eq!(*level, log::Level::Warn);
        assert!(line.contains(&format!("\"hub-{n}\"")), "{line}");
    }
}

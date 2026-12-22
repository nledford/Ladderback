//! Tests of the agent's sync loop: what it logs, and the progress and plans it tells the hub.

use super::*;

/// Runs the agent's sync loop through `waits` of its waits on `clock`, and
/// returns the warnings it logged.
async fn warned_by_the_sync_loop(
    sync: crate::sync::SyncWithHub,
    clock: &FakeClock,
    waits: usize,
) -> Vec<String> {
    logged_by_the_sync_loop(sync, clock, waits)
        .await
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect()
}

/// Runs the agent's sync loop through `waits` of its waits on `clock`, and
/// returns what it logged, with the levels. The loop runs on a thread of
/// its own, so a loop that never waits fails the test within 2 s rather
/// than holding it up forever.
async fn logged_by_the_sync_loop(
    sync: crate::sync::SyncWithHub,
    clock: &FakeClock,
    waits: usize,
) -> Vec<(log::Level, String)> {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (logged, logs) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let lines = runtime.block_on(async {
            crate::test_log::capture_the_log();
            tokio::select! {
                () = sync.run() => unreachable!("the sync loop runs until it is stopped"),
                _ = stopped => {}
            }
            crate::test_log::logged_by("app::sync")
        });
        let _ = logged.send(lines);
    });
    for _ in 0..waits {
        let next = next_wait(clock).await;
        clock.advance(next);
    }
    stop.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), logs)
        .await
        .expect("the sync loop stops when told")
        .unwrap()
}

/// A machine whose scheduler stopped passing lets go of its connection and
/// says so once, as a warning: not again as a connection that ended and is
/// connected again (decision 196).
#[tokio::test]
async fn a_stall_is_logged_once_and_not_as_a_connection_that_ended() {
    use domain::fleet::OutboxEpoch;

    let hub = keeping_reports(2);
    hub.pairing.start().await.unwrap();
    let identity = approved(&hub).await;
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    // The scheduler last passed 5 minutes ago: its pulse goes stale within
    // the connection's first minute.
    let pulse = Arc::new(crate::pulse::Pulse::new(clock.clone()));
    pulse.passed();
    clock.advance(SignedDuration::from_mins(5));
    let sync = crate::sync::SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe5),
        ))),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_pulse(pulse);
    let logged = logged_by_the_sync_loop(sync, &clock, 60).await;
    assert!(!hub.pairing.is_online(agent_id(1)), "{logged:?}");
    let stalls: Vec<_> = logged
        .iter()
        .filter(|(_, line)| line.starts_with("the scheduler hasn't passed"))
        .collect();
    assert_eq!(stalls.len(), 1, "{logged:?}");
    assert!(
        stalls.iter().all(|(level, _)| *level == log::Level::Warn),
        "{logged:?}"
    );
    assert!(
        !logged.iter().any(
            |(_, line)| line.starts_with("the connection to the hub ended")
                || line.starts_with("the agent's reports didn't reach its hub")
        ),
        "{logged:?}"
    );
}

/// A machine whose pin holds no consent to its hub's commands says so once
/// as it starts, and once more when it follows a recovery, which drops the
/// consent; one that consents says nothing (decision 259). The words fit a
/// person who refused them on purpose too.
#[tokio::test]
async fn a_machine_that_refuses_its_hubs_commands_says_so_once_for_each_hub_key() {
    use domain::fleet::OutboxEpoch;

    for (consents, recovered, times) in [
        (false, false, 1),
        (true, false, 0),
        (true, true, 1),
        (false, true, 2),
    ] {
        let hub = hub(1);
        let identity = approved(&hub).await;
        let mut pin = identity.pin().await.unwrap().unwrap();
        pin.set_commands_consent(consents).unwrap();
        identity.write_pin(&pin).await.unwrap();
        if recovered {
            super::recovery::recover(&hub).await;
        }
        let clock = Arc::new(FakeClock::new(hub.clock.now()));
        let sync = crate::sync::SyncWithHub::new(
            connecting(
                identity.clone(),
                Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
            ),
            Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
                Uuid::from_u128(0xe6),
            ))),
            clock.clone(),
            agent_id(1),
            hostname(1),
            None,
        )
        .with_commands(Arc::new(crate::hub_commands::AnswerHubCommands::new(
            identity.clone(),
            Arc::new(crate::fakes::InMemoryCommandLedger::default()),
            Arc::new(StartsOne),
            clock.clone(),
        )));
        let logged = logged_by_the_sync_loop(sync, &clock, 3).await;
        let said: Vec<_> = logged
            .iter()
            .filter(|(_, line)| line.starts_with("this machine refuses the commands of its hub"))
            .collect();
        assert_eq!(said.len(), times, "{consents} {recovered}: {logged:?}");
        let now = identity.pin().await.unwrap().unwrap();
        if let Some((level, line)) = said.last() {
            assert_eq!(*level, log::Level::Info);
            let hub_key = domain::fleet::Fingerprint::of_key(&now.hub_key).to_string();
            let allow = format!("`ladderback pair {} --hub-commands`", now.address.as_str());
            for expected in [
                hub_key.as_str(),
                "upgraded or the hub was recovered",
                &allow,
            ] {
                assert!(line.contains(expected), "{expected}: {line}");
            }
        }
    }
}

/// The agent's sync loop logs a streak of failures once, at its first: a hub
/// it can't reach, an outbox it can't read, before a session or during one,
/// and a configuration it can't read its leases from, aren't logged at every
/// retry.
#[tokio::test]
async fn the_sync_loop_logs_a_streak_of_failures_once() {
    use crate::ports::Outbox as _;
    use crate::sync::SyncWithHub;
    use domain::fleet::{AgentReport, Happening, OutboxEpoch};

    let hub = hub_with(1, |pairing| pairing);
    let identity = paired(&hub, 1).await;
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(0xe1),
    )));
    outbox
        .append(&AgentReport {
            op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0c)),
            happening: Happening::Started,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        })
        .await
        .unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connector.set_down(true);
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let sync = SyncWithHub::new(
        connecting(identity.clone(), connector.clone()),
        outbox,
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    );
    let warned = warned_by_the_sync_loop(sync, &clock, 3).await;
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].starts_with("the agent's reports didn't reach its hub"));

    // An outbox it can't read ends each session before it connects, as its
    // position can't be stated (decision 177): one streak, one warning.
    let hub = keeping_reports(2);
    let identity = approved(&hub).await;
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(UnreadableOutbox),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    );
    let warned = warned_by_the_sync_loop(sync, &clock, 3).await;
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].starts_with("the agent's reports didn't reach its hub: Store"));

    // An outbox whose reports it can't read once the session is open leaves
    // the connection held, and each look at the reports fails: one streak,
    // one warning.
    let hub = keeping_reports(3);
    let identity = approved(&hub).await;
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(UnreadableReportsOutbox(crate::fakes::InMemoryOutbox::new(
            OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        ))),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    );
    let warned = warned_by_the_sync_loop(sync, &clock, 3).await;
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].starts_with("the outbox couldn't be read"));

    // A configuration it can't read leaves the leases unasked at every look
    // of the one connection it holds to a hub that approved it.
    let Leasing {
        hub,
        leases,
        operations,
        others,
        identity,
        machine_clock,
        ..
    } = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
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
    let warned = warned_by_the_sync_loop(sync, &machine_clock, 3).await;
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].starts_with("the leases weren't asked for"));
}

/// The agent's sync loop opens a session for a progress alone: with no
/// report waiting in its outbox and no lease to ask for, the progress of
/// the operation it runs still reaches the hub (§7.2, #1440).
#[tokio::test]
async fn the_sync_loop_tells_the_hub_a_progress_with_no_report_waiting() {
    use crate::ports::ReportInbox as _;
    use crate::sync::{LiveProgress, SyncWithHub};
    use api::{OperationStep, ProgressUnit, UiEvent};
    use domain::fleet::OutboxEpoch;

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = approved(&hub).await;
    let progress = Arc::new(LiveProgress::new());
    progress.hear(&UiEvent::OperationProgress {
        operation: Uuid::from_u128(0x0d).to_string(),
        step: Some(OperationStep::BackingUp),
        unit: ProgressUnit::Bytes,
        current: 40,
        total: Some(100),
        at: Some("2027-01-15T08:00:05Z".to_owned()),
    });
    let told = progress.latest().expect("the progress is kept");
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_progress(progress);

    let warned = warned_by_the_sync_loop(sync, &clock, 2).await;
    assert!(warned.is_empty(), "{warned:?}");
    assert_eq!(inbox.progress(agent_id(1)).await.unwrap(), Some(told));
}

/// The agent's sync loop tells the hub a report waiting in its outbox once
/// its connection holds, with nothing else due: no progress, no plans and
/// no lease to ask for.
#[tokio::test]
async fn the_sync_loop_tells_the_hub_a_report_waiting_in_its_outbox() {
    use crate::ports::{Outbox as _, ReportInbox as _};
    use crate::sync::SyncWithHub;
    use domain::fleet::OutboxEpoch;

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = approved(&hub).await;
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(0xe1),
    )));
    let entry = one_report();
    outbox.append(&entry.report).await.unwrap();
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        outbox,
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    );

    let warned = warned_by_the_sync_loop(sync, &clock, 2).await;
    assert!(warned.is_empty(), "{warned:?}");
    let told: Vec<_> = inbox
        .reports(agent_id(1))
        .await
        .unwrap()
        .into_iter()
        .map(|told| told.report)
        .collect();
    assert_eq!(told, vec![entry.report]);
}

/// Each session tells the hub the agent's plans, unchanged as they are,
/// so a hub that lost a snapshot holds it again once the agent reconnects
/// (§7.2, #1699).
#[tokio::test]
async fn each_session_tells_the_hub_the_plans_again_unchanged() {
    use crate::sync::Synced;

    let hub = keeping_reports(1);
    let (sync, connector, _) = syncing_plans(&hub).await;
    for session in 1..=2 {
        assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: 0 }));
        assert_eq!(plans_snapshots(&connector), session, "session {session}");
    }
}

/// The sync loop tells the hub the agent's plans at each connection's
/// first look, without waiting out [`crate::sync::PLANS_CHECK`] since the
/// connection before read them, and never again within a connection while
/// they don't change (§7.2, #1699).
#[tokio::test]
async fn the_sync_loop_tells_unchanged_plans_once_a_connection() {
    let hub = keeping_reports(1);
    let (sync, connector, clock) = syncing_plans(&hub).await;
    told_once_a_connection(
        sync,
        &connector,
        &clock,
        crate::sync::PLANS_CHECK,
        plans_snapshots,
    )
    .await;
}

/// The sync loop tells the hub the progress of the operation the agent
/// runs at each connection's first look, unchanged as it is, and never
/// again within a connection while it doesn't move, so a hub that missed
/// it, as with the connection that dropped, shows it again once the agent
/// reconnects (§7.2, #1703).
#[tokio::test]
async fn the_sync_loop_tells_unchanged_progress_once_a_connection() {
    use domain::fleet::progress_kind;

    let hub = keeping_reports(1);
    let (sync, connector, clock) = syncing_progress(&hub).await;
    told_once_a_connection(
        sync,
        &connector,
        &clock,
        crate::sync::PROGRESS_EVERY,
        |connector| sent_of(connector, &progress_kind()).len(),
    )
    .await;
}

/// Runs `sync`'s loop on `clock` and checks that the hub was told what
/// `told` counts in `connector`'s frames once at the first look, not again
/// on that connection once `unchanged_for` passed, and once more at the
/// next connection's first look, after the hub dropped the first.
async fn told_once_a_connection(
    sync: crate::sync::SyncWithHub,
    connector: &LoopbackHubConnector,
    clock: &FakeClock,
    unchanged_for: SignedDuration,
    told: impl Fn(&LoopbackHubConnector) -> usize,
) {
    use crate::ports::Clock as _;

    /// The loop's next wait passed, once it waits again.
    async fn step(clock: &FakeClock) {
        let wait = next_wait(clock).await;
        clock.advance(wait);
        next_wait(clock).await;
    }

    /// Steps through the loop's waits until `done`, for at most 200 of them:
    /// passing [`crate::sync::PLANS_CHECK`] takes about 30, one every
    /// [`crate::sync::POLL`], and a reconnection about 16, as a dropped link
    /// is found at the next heartbeat, at most
    /// [`domain::fleet::HEARTBEAT_EVERY`] / [`crate::sync::POLL`] waits away,
    /// then one backoff. A clock or a connection that never gets there fails
    /// the test rather than holding it up.
    async fn step_until(clock: &FakeClock, done: impl Fn() -> bool, what: &str) {
        for _ in 0..200 {
            if done() {
                return;
            }
            step(clock).await;
        }
        panic!("{what} within 200 of the sync loop's waits");
    }

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = std::thread::spawn(move || {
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
    next_wait(clock).await;
    assert_eq!(told(connector), 1, "the first look");
    let held = clock.monotonic();
    step_until(
        clock,
        || clock.monotonic() - held > unchanged_for,
        "the wait never passed",
    )
    .await;
    assert_eq!(told(connector), 1, "unchanged on one connection");
    connector.drop_links().await;
    // Each step ends once the loop waits again, so the next connection's
    // first look is done once it holds.
    step_until(
        clock,
        || connector.open_links() > 0,
        "the agent never connected again",
    )
    .await;
    assert_eq!(told(connector), 2, "the next connection's first look");
    stop.send(()).unwrap();
    running.join().unwrap();
}

/// Agent 1, approved on `hub`, syncing with it, the operation it runs at
/// 40 of 100 bytes, on the loopback connector returned and the agent's
/// clock.
async fn syncing_progress(
    hub: &Hub,
) -> (
    crate::sync::SyncWithHub,
    Arc<LoopbackHubConnector>,
    Arc<FakeClock>,
) {
    use crate::sync::{LiveProgress, SyncWithHub};
    use api::{OperationStep, ProgressUnit, UiEvent};
    use domain::fleet::OutboxEpoch;

    let identity = approved(hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let progress = Arc::new(LiveProgress::new());
    progress.hear(&UiEvent::OperationProgress {
        operation: Uuid::from_u128(0x0d).to_string(),
        step: Some(OperationStep::BackingUp),
        unit: ProgressUnit::Bytes,
        current: 40,
        total: Some(100),
        at: Some("2027-01-15T08:00:05Z".to_owned()),
    });
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let sync = SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_progress(progress);
    (sync, connector, clock)
}

/// Agent 1, approved on `hub`, syncing with it, its plans read from fakes,
/// on the loopback connector returned and the agent's clock.
async fn syncing_plans(
    hub: &Hub,
) -> (
    crate::sync::SyncWithHub,
    Arc<LoopbackHubConnector>,
    Arc<FakeClock>,
) {
    use crate::sync::{ReadPlans, SyncWithHub};
    use domain::fleet::OutboxEpoch;

    let identity = approved(hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let status = crate::status::ReadStatus::new(
        Arc::new(crate::fakes::InMemoryConfigStore::new()),
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        Arc::new(crate::fakes::InMemoryScheduleStore::new()),
        clock.clone(),
        domain::TimeZone::UTC,
        Arc::new(crate::fakes::FakeKeyringPlatform::new(
            domain::secrets::KeyringReach::WhileLoggedIn,
        )),
    );
    let sync = SyncWithHub::new(
        connecting(identity, connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xe1),
        ))),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_plans(ReadPlans::new(status));
    (sync, connector, clock)
}

/// How many snapshots of its plans the agent sent through `connector`.
fn plans_snapshots(connector: &LoopbackHubConnector) -> usize {
    connector
        .sent()
        .iter()
        .filter(|text| {
            matches!(
                AgentFrame::from_text(text),
                Ok(AgentFrame::Signed { kind, .. }) if kind == "PlansSnapshot"
            )
        })
        .count()
}

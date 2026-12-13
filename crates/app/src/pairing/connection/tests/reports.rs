//! Tests of the reports a connection carries: the inbox's cap, the outbox's gaps and what can't be read.

use super::*;

/// Past the cap of reports the hub keeps of one agent, it lets go of the
/// oldest and warns once for that agent while it runs, with the count let
/// go of so far and nothing a report says (I4); the ones after are counted
/// and not logged (§7.2).
#[tokio::test]
async fn reports_past_the_cap_are_let_go_of_counted_and_warned_of_once() {
    use crate::ports::{Outbox as _, OutboxEntry, ReportInbox as _};
    use crate::sync::{SyncWithHub, Synced};
    use domain::fleet::{AgentReport, Happening, MAX_REPORTS_HELD, OutboxEpoch, ReportSeq};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    // Each report its own operation's, as the hub holds an operation's
    // happening once (#1513).
    let report = |n: u64| AgentReport {
        op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0b_0000_0000 + u128::from(n))),
        happening: Happening::Started,
        at: EpochSeconds::from_seconds(1_800_000_000),
        warnings: domain::fleet::WarningCounts::none(),
    };
    let earlier = OutboxEpoch::from_uuid(Uuid::from_u128(0xe0));
    for place in 1..=MAX_REPORTS_HELD {
        let entry = OutboxEntry {
            epoch: earlier,
            seq: ReportSeq::new(place).unwrap(),
            report: report(place),
        };
        inbox
            .ingest(agent_id(1), &entry, hub.clock.now())
            .await
            .unwrap();
    }
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(0xe1),
    )));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity, connector),
        outbox.clone(),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    );
    crate::test_log::capture_the_log();
    let mut fresh = MAX_REPORTS_HELD;
    for round in [2, 1] {
        for _ in 0..round {
            fresh += 1;
            outbox.append(&report(fresh)).await.unwrap();
        }
        assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: round }));
    }
    let next = OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        seq: ReportSeq::new(4).unwrap(),
        report: report(fresh + 1),
    };
    assert_eq!(
        inbox
            .ingest(agent_id(1), &next, hub.clock.now())
            .await
            .unwrap()
            .dropped,
        Some(4),
        "the count goes on from the 3 let go of"
    );
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing::hub")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(
        warned,
        [format!(
            "agent {} has more reports than the 10000 the hub keeps of one machine: its \
             oldest 1 were let go of; the hub counts the next ones without logging each",
            agent_id(1).as_uuid()
        )]
    );
    for n in MAX_REPORTS_HELD + 1..=fresh {
        let operation = Uuid::from_u128(0x0b_0000_0000 + u128::from(n));
        assert!(!warned.concat().contains(&operation.to_string()));
    }
}

/// The hub warns that it let go of an agent's reports in the step that let
/// go of them, with no wait between taking the report and the warning: a
/// step cut short after the report was taken, as the transport's idle
/// bound cuts one, can't leave the agent marked as warned with no warning
/// logged (§7.2).
#[tokio::test]
async fn a_step_cut_short_after_letting_go_of_a_report_loses_no_warning() {
    use crate::ports::OutboxEntry;
    use domain::fleet::{AgentReport, Happening, OutboxEpoch, ReportSeq};

    let inbox = Arc::new(FullInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let connecting = connecting(
        identity,
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    );
    let entry = |place| OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        seq: ReportSeq::new(place).unwrap(),
        report: AgentReport {
            op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0b)),
            happening: Happening::Started,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        },
    };
    crate::test_log::capture_the_log();
    let (_, mut cut) = connecting
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    // Cut short at the step's first wait after the ingest, if it has one.
    let _ = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        cut.send_report(&entry(1)),
    )
    .await;
    let (_, mut next) = connecting
        .connect_channel(agent_id(1), hostname(1), None, None)
        .await
        .unwrap();
    next.send_report(&entry(2)).await.unwrap();
    next.receive_ack().await.unwrap();
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing::hub")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(
        warned,
        [format!(
            "agent {} has more reports than the 10000 the hub keeps of one machine: its \
             oldest 1 were let go of; the hub counts the next ones without logging each",
            agent_id(1).as_uuid()
        )]
    );
}

/// A 0.6.0 agent restored from an older database, whose `Hello` says
/// nothing of its outbox, numbers its new reports again from places of its
/// epoch the hub took before, further behind than a resend: the hub
/// acknowledges them as taken, keeps none, and warns once for that agent
/// while it runs, naming nothing a report says (I4; #1387, decision 177).
#[tokio::test]
async fn reports_far_behind_the_last_taken_are_warned_of_once() {
    use crate::ports::{Outbox as _, OutboxEntry, ReportInbox as _};
    use crate::sync::{SyncWithHub, Synced};
    use domain::fleet::{AgentReport, Happening, OutboxEpoch, ReportSeq, SEND_WINDOW};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    // Each report its own operation's, as the hub holds an operation's
    // happening once (#1513).
    let report = |n: u64| AgentReport {
        op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x0c_0000_0000 + u128::from(n))),
        happening: Happening::Succeeded,
        at: EpochSeconds::from_seconds(1_800_000_000),
        warnings: domain::fleet::WarningCounts::none(),
    };
    let epoch = OutboxEpoch::from_uuid(Uuid::from_u128(0xe1));
    let taken_before = u64::try_from(SEND_WINDOW).unwrap() + 8;
    for place in 1..=taken_before {
        let entry = OutboxEntry {
            epoch,
            seq: ReportSeq::new(place).unwrap(),
            report: report(place),
        };
        inbox
            .ingest(agent_id(1), &entry, hub.clock.now())
            .await
            .unwrap();
    }
    // The restored outbox: the same epoch, numbering from its first place,
    // stating no position, as 0.6.0's `Hello`.
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(epoch));
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(identity, connector),
        Arc::new(UnstatedOutbox(outbox.clone())),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    );
    crate::test_log::capture_the_log();
    let mut resent = taken_before;
    for round in [1, 2] {
        for _ in 0..round {
            resent += 1;
            outbox.append(&report(resent)).await.unwrap();
        }
        assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: round }));
    }
    let held = inbox.reports(agent_id(1)).await.unwrap();
    assert_eq!(u64::try_from(held.len()).unwrap(), taken_before);
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing::hub")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(
        warned,
        [format!(
            "agent {} sent a report at place 1 of its outbox, far behind the last the hub \
             took of it: its database may have been restored from an older copy; the hub \
             takes such reports as held already, keeps none of them, and doesn't log the \
             next ones",
            agent_id(1).as_uuid()
        )]
    );
    for n in taken_before + 1..=resent {
        let operation = Uuid::from_u128(0x0c_0000_0000 + u128::from(n));
        assert!(!warned.concat().contains(&operation.to_string()));
    }
}

/// An outbox that states no position, as a 0.6.0 agent's `Hello` doesn't,
/// and otherwise is the in-memory outbox it wraps.
struct UnstatedOutbox(Arc<crate::fakes::InMemoryOutbox>);

#[async_trait]
impl crate::ports::Outbox for UnstatedOutbox {
    async fn append(
        &self,
        report: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        self.0.append(report).await
    }

    async fn unacknowledged(
        &self,
        after: Option<domain::fleet::ReportSeq>,
        limit: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        self.0.unacknowledged(after, limit).await
    }

    async fn acknowledge(
        &self,
        epoch: domain::fleet::OutboxEpoch,
        through: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.acknowledge(epoch, through).await
    }

    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        Ok(None)
    }

    async fn start_epoch(
        &self,
        from: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        self.0.start_epoch(from).await
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        self.0.clear().await
    }
}

/// An outbox of one epoch whose reports lie at the places given, as a full
/// one's lie once it gave up its starts, and which can't record the first
/// `Ack` it is given.
struct GappedOutbox {
    epoch: domain::fleet::OutboxEpoch,
    held: std::sync::Mutex<Vec<crate::ports::OutboxEntry>>,
    recorded_an_ack: std::sync::atomic::AtomicBool,
}

impl GappedOutbox {
    fn at(places: impl IntoIterator<Item = u64>) -> Self {
        let epoch = domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1));
        let held = places
            .into_iter()
            .map(|place| crate::ports::OutboxEntry {
                epoch,
                seq: domain::fleet::ReportSeq::new(place).unwrap(),
                report: domain::fleet::AgentReport {
                    op_id: domain::OperationId::from_uuid(Uuid::from_u128(u128::from(place))),
                    happening: domain::fleet::Happening::Succeeded,
                    at: EpochSeconds::from_seconds(1_800_000_000),
                    warnings: domain::fleet::WarningCounts::none(),
                },
            })
            .collect();
        Self {
            epoch,
            held: std::sync::Mutex::new(held),
            recorded_an_ack: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl crate::ports::Outbox for GappedOutbox {
    async fn append(
        &self,
        _: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn unacknowledged(
        &self,
        after: Option<domain::fleet::ReportSeq>,
        limit: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        let held = self.held.lock().unwrap();
        Ok(held
            .iter()
            .filter(|entry| after.is_none_or(|after| entry.seq > after))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn acknowledge(
        &self,
        epoch: domain::fleet::OutboxEpoch,
        through: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        use std::sync::atomic::Ordering;
        if !self.recorded_an_ack.swap(true, Ordering::SeqCst) {
            return Err(unreadable());
        }
        if epoch == self.epoch {
            self.held
                .lock()
                .unwrap()
                .retain(|entry| entry.seq > through);
        }
        Ok(())
    }

    /// It says nothing of where it stands, so the hub never tells it to
    /// start a new epoch.
    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        Ok(None)
    }

    async fn start_epoch(
        &self,
        _: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        Ok(None)
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        Ok(())
    }
}

/// A send window spans at most [`SEND_WINDOW`] places, however far apart
/// the outbox's reports lie: the hub tells a report sent again from an
/// older database's by how far behind its last it lies. So a window sent
/// again, its acknowledgements not recorded, is taken as resent, and the
/// hub warns of no older database (§7.2).
///
/// [`SEND_WINDOW`]: domain::fleet::SEND_WINDOW
#[tokio::test]
async fn a_window_sent_again_across_the_outboxs_gaps_is_taken_as_resent() {
    use crate::ports::ReportInbox as _;
    use crate::sync::{SyncWithHub, Synced};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let places: Vec<u64> = (1..=32).map(|n| 2 * n).collect();
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(GappedOutbox::at(places.clone())),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_030).unwrap(),
        )),
        agent_id(1),
        hostname(1),
        None,
    );
    crate::test_log::capture_the_log();
    assert!(
        sync.sync_once().await.is_err(),
        "the first acknowledgement is recorded"
    );
    assert_eq!(sync.sync_once().await, Ok(Synced::Replayed { sent: 32 }));
    let taken: Vec<u64> = inbox
        .reports(agent_id(1))
        .await
        .unwrap()
        .iter()
        .map(|entry| entry.seq.get())
        .collect();
    assert_eq!(taken, places);
    let warned: Vec<String> = crate::test_log::logged_by("app::pairing::hub")
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(warned, Vec::<String>::new());
}

/// An outbox that gives its position and reports as `InMemoryOutbox` does
/// but can't start a new epoch, as on a full or read-only disk.
struct StuckEpochOutbox(crate::fakes::InMemoryOutbox);

#[async_trait]
impl crate::ports::Outbox for StuckEpochOutbox {
    async fn append(
        &self,
        report: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        self.0.append(report).await
    }

    async fn unacknowledged(
        &self,
        after: Option<domain::fleet::ReportSeq>,
        limit: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        self.0.unacknowledged(after, limit).await
    }

    async fn acknowledge(
        &self,
        epoch: domain::fleet::OutboxEpoch,
        through: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.acknowledge(epoch, through).await
    }

    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        self.0.position().await
    }

    async fn start_epoch(
        &self,
        _: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        Err(unreadable())
    }
}

/// An outbox whose reports can be read but whose position can't, as after
/// one busy moment of the store.
struct UnreadablePositionOutbox(crate::fakes::InMemoryOutbox);

#[async_trait]
impl crate::ports::Outbox for UnreadablePositionOutbox {
    async fn append(
        &self,
        report: &domain::fleet::AgentReport,
    ) -> Result<crate::ports::Appended, crate::ports::StoreError> {
        self.0.append(report).await
    }

    async fn unacknowledged(
        &self,
        after: Option<domain::fleet::ReportSeq>,
        limit: usize,
    ) -> Result<Vec<crate::ports::OutboxEntry>, crate::ports::StoreError> {
        self.0.unacknowledged(after, limit).await
    }

    async fn acknowledge(
        &self,
        epoch: domain::fleet::OutboxEpoch,
        through: domain::fleet::ReportSeq,
    ) -> Result<(), crate::ports::StoreError> {
        self.0.acknowledge(epoch, through).await
    }

    async fn position(
        &self,
    ) -> Result<Option<domain::fleet::OutboxPosition>, crate::ports::StoreError> {
        Err(unreadable())
    }

    async fn start_epoch(
        &self,
        from: domain::fleet::OutboxEpoch,
    ) -> Result<Option<domain::fleet::OutboxEpoch>, crate::ports::StoreError> {
        self.0.start_epoch(from).await
    }

    async fn clear(&self) -> Result<(), crate::ports::StoreError> {
        self.0.clear().await
    }
}

/// A handshake that passed ends a told streak of refusals of the machine's
/// build even when the session then fails to start the new epoch, so the
/// hub's next refusal is told again (#2031).
#[tokio::test]
async fn a_handshake_that_passed_ends_a_refusal_streak_though_the_new_epoch_cant_start() {
    use crate::ports::{Outbox as _, ReportInbox as _};
    use crate::sync::{SyncFailure, SyncWithHub};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = approved(&hub).await;
    let hub_key = identity.pin().await.unwrap().unwrap().hub_key;
    let epoch = domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1));
    let report = |n: u128| domain::fleet::AgentReport {
        op_id: domain::OperationId::from_uuid(Uuid::from_u128(n)),
        happening: domain::fleet::Happening::Succeeded,
        at: EpochSeconds::from_seconds(1_800_000_000),
        warnings: domain::fleet::WarningCounts::none(),
    };
    let now = Timestamp::from_second(1_800_000_030).unwrap();
    for n in 1..=3 {
        let entry = crate::ports::OutboxEntry {
            epoch,
            seq: domain::fleet::ReportSeq::new(n).unwrap(),
            report: report(u128::from(n)),
        };
        inbox.ingest(agent_id(1), &entry, now).await.unwrap();
    }
    let restored = crate::fakes::InMemoryOutbox::new(epoch);
    restored.append(&report(0x10)).await.unwrap();
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(StuckEpochOutbox(restored)),
        Arc::new(FakeClock::new(now)),
        agent_id(1),
        hostname(1),
        None,
    );
    let since = Timestamp::from_second(1_799_999_000).unwrap();
    let (opened, due) = sync.refusal_due_after_open(hub_key, since, now).await;
    assert!(matches!(opened, Err(SyncFailure::Store(_))), "{opened:?}");
    assert_eq!(
        due,
        Some(now),
        "the refusal after the passed handshake is told"
    );
}

/// A restored machine whose outbox position can't be read ends the session
/// as a store failure with nothing sent, rather than connecting as a 0.6.0
/// machine whose reports at places the hub took are acknowledged and let
/// go of (decision 177).
#[tokio::test]
async fn an_outbox_position_that_cant_be_read_sends_nothing() {
    use crate::ports::{Outbox as _, ReportInbox as _};
    use crate::sync::{SyncFailure, SyncWithHub};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = approved(&hub).await;
    let taken = one_report();
    let now = Timestamp::from_second(1_800_000_030).unwrap();
    inbox.ingest(agent_id(1), &taken, now).await.unwrap();
    let restored = Arc::new(UnreadablePositionOutbox(crate::fakes::InMemoryOutbox::new(
        taken.epoch,
    )));
    restored
        .append(&domain::fleet::AgentReport {
            op_id: domain::OperationId::from_uuid(Uuid::from_u128(0x10)),
            happening: domain::fleet::Happening::Succeeded,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        })
        .await
        .unwrap();
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        restored.clone(),
        Arc::new(FakeClock::new(now)),
        agent_id(1),
        hostname(1),
        None,
    );
    assert!(matches!(sync.sync_once().await, Err(SyncFailure::Store(_))));
    assert_eq!(
        restored.unacknowledged(None, 10).await.unwrap().len(),
        1,
        "the restored report is kept to send under a new epoch"
    );
}

/// A machine told to start a new epoch whose outbox can't start one ends
/// the session as a store failure and sends nothing under the old epoch,
/// so the hub drops none of its reports as taken (decision 177).
#[tokio::test]
async fn a_new_epoch_that_cant_be_started_sends_nothing() {
    use crate::ports::{Outbox as _, ReportInbox as _};
    use crate::sync::{SyncFailure, SyncWithHub};

    let inbox = Arc::new(crate::fakes::InMemoryReportInbox::default());
    let hub = hub_with(1, |pairing| pairing.with_inbox(inbox.clone()));
    let identity = paired(&hub, 1).await;
    let waiting = hub.registry.agent(agent_id(1)).await.unwrap().unwrap();
    hub.pairing.approve(&waiting).await.unwrap().unwrap();
    let epoch = domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1));
    let report = |n: u128| domain::fleet::AgentReport {
        op_id: domain::OperationId::from_uuid(Uuid::from_u128(n)),
        happening: domain::fleet::Happening::Succeeded,
        at: domain::fleet::EpochSeconds::from_seconds(1_800_000_000),
        warnings: domain::fleet::WarningCounts::none(),
    };
    let now = Timestamp::from_second(1_800_000_030).unwrap();
    for n in 1..=3 {
        let entry = crate::ports::OutboxEntry {
            epoch,
            seq: domain::fleet::ReportSeq::new(n).unwrap(),
            report: report(u128::from(n)),
        };
        inbox.ingest(agent_id(1), &entry, now).await.unwrap();
    }
    let restored = crate::fakes::InMemoryOutbox::new(epoch);
    restored.append(&report(0x10)).await.unwrap();
    let sync = SyncWithHub::new(
        connecting(
            identity,
            Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
        ),
        Arc::new(StuckEpochOutbox(restored)),
        Arc::new(FakeClock::new(now)),
        agent_id(1),
        hostname(1),
        None,
    );
    assert!(
        matches!(sync.sync_once().await, Err(SyncFailure::Store(_))),
        "the new epoch isn't started"
    );
    assert_eq!(inbox.reports(agent_id(1)).await.unwrap().len(), 3);
    assert_eq!(
        inbox.taken_through(agent_id(1), epoch).await.unwrap(),
        domain::fleet::ReportSeq::new(3),
        "nothing was sent under the old epoch"
    );
}

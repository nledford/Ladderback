//! Tests of what a held connection does after the hub answers the machine's claims: telling its rules of the claims refused, and an answer from an older hub (decision 210).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use domain::fleet::{AgentReport, Happening, OutboxEpoch};

use super::*;
use crate::ports::{Outbox as _, OutboxEntry};
use crate::sync::{SyncWithHub, Synced};

/// The repository `music`, which no listing has shown.
fn music() -> domain::RepositoryId {
    domain::RepositoryId::parse(&"0b".repeat(32)).unwrap()
}

/// `photos` and `music`, both asked to be maintained here, with a rule
/// that sends `repo.claim_rejected` to the webhook channel "ops".
fn two_repositories_with_a_rule() -> domain::planning::AgentConfig {
    use std::collections::{BTreeMap, BTreeSet};

    use domain::notifications::{
        Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
    };
    use domain::planning::{AgentConfig, AgentSettings, Hooks, Maintenance};
    use domain::secrets::SecretRef;

    let mut repositories = photos_config(Maintenance::Local).repositories().clone();
    let mut entry = repositories
        .values()
        .next()
        .expect("the entry of photos")
        .clone();
    entry.id = Some(music());
    entry.settings.repository = "/srv/music".to_owned();
    repositories.insert(domain::RepositoryAlias::parse("music").unwrap(), entry);
    let channel = ChannelName::parse("ops").unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_OPS_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse("refusals").unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::parse("repo.claim_rejected").unwrap()]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        Vec::new(),
    )
    .unwrap()
    .with_notifications(notifications)
    .unwrap()
}

/// Channels that take each notification only once the test lets them
/// go, counting those begun meanwhile.
struct HeldChannels {
    begun: AtomicUsize,
    go: tokio::sync::watch::Sender<bool>,
}

impl HeldChannels {
    fn new() -> Self {
        Self {
            begun: AtomicUsize::new(0),
            go: tokio::sync::watch::Sender::new(false),
        }
    }

    fn begun(&self) -> usize {
        self.begun.load(Ordering::SeqCst)
    }

    fn let_go(&self) {
        self.go.send_replace(true);
    }
}

#[async_trait]
impl crate::ports::Notifier for HeldChannels {
    async fn deliver(
        &self,
        _notification: &crate::ports::Notification,
    ) -> Result<(), crate::ports::NotifyError> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        let mut go = self.go.subscribe();
        let _ = go.wait_for(|go| *go).await;
        Ok(())
    }
}

/// An outbox holding one report.
async fn holding_a_report() -> Arc<crate::fakes::InMemoryOutbox> {
    let outbox = Arc::new(crate::fakes::InMemoryOutbox::new(OutboxEpoch::from_uuid(
        Uuid::from_u128(0xe6),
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
    outbox
}

/// The reports `outbox` holds that the hub hasn't acknowledged.
async fn waiting(outbox: &crate::fakes::InMemoryOutbox) -> Vec<OutboxEntry> {
    outbox.unacknowledged(None, 10).await.unwrap()
}

/// Telling the machine's rules of the claims the hub refused holds up
/// neither the heartbeats nor the reports after it: the refusals are told
/// at once, while the heartbeats go on every 30 seconds, however long a
/// channel takes to answer, and the reports go once it has (decision 210,
/// as decision 199 tells `hub.reachable`).
#[tokio::test]
async fn a_held_connection_beats_while_its_rules_are_told_of_refused_claims() {
    use crate::ports::ConfigStore as _;

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing(start).await;
    leasing
        .configs
        .save(&two_repositories_with_a_rule())
        .await
        .unwrap();
    let secrets = Arc::new(crate::fakes::FakeSecrets::new());
    secrets.set_env("DEMO_OPS_URL", "https://ops.example/hook");
    let channels = Arc::new(HeldChannels::new());
    let notify = Arc::new(crate::notifications::Notify::new(
        leasing.configs.clone(),
        leasing.operations.clone(),
        secrets,
        channels.clone(),
    ));
    let outbox = holding_a_report().await;
    let connector = Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone()));
    let clock = leasing.machine_clock.clone();
    // Neither repository has been listed, so the hub refuses both claims.
    let sync = SyncWithHub::new(
        connecting(leasing.identity.clone(), connector.clone()),
        outbox.clone(),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_leases(
        leasing.configs.clone(),
        leasing.leases.clone(),
        leasing.operations.clone(),
        Arc::new(crate::others_snapshots::OthersSnapshots::default()),
        leasing.drive.clone(),
    )
    .with_hub_alerts(notify, Arc::new(|_| {}));
    let heartbeat = domain::fleet::heartbeat_kind();
    let watched = async {
        for _ in 0..10_000 {
            if channels.begun() > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        let beats = sent_of(&connector, &heartbeat).len();
        // Two minutes of the machine's clock, a second at a time, while
        // the channels hold every notification.
        for _ in 0..120 {
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            clock.advance(SignedDuration::from_secs(1));
        }
        let held = (
            channels.begun(),
            sent_of(&connector, &heartbeat).len() - beats,
            waiting(&outbox).await.len(),
        );
        channels.let_go();
        for _ in 0..10_000 {
            if waiting(&outbox).await.is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        (held, waiting(&outbox).await.len())
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let Ok(futures::future::Either::Right((((begun, beats, held_back), left), _))) =
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            futures::future::select(running, watched),
        )
        .await
    else {
        panic!("the watch didn't end");
    };
    assert_eq!(begun, 2, "the two refusals weren't told at once");
    assert!(beats >= 3, "{beats} heartbeats in two minutes");
    assert_eq!(held_back, 1, "the report went before the rules answered");
    assert_eq!(left, 0, "the report never went once the rules answered");
}

/// Whether the hub's grants reach the machine as an older hub sends them;
/// only the test of that answer sets it.
static AN_OLDER_HUB: AtomicBool = AtomicBool::new(false);

/// The hub's grants, while [`AN_OLDER_HUB`] holds, as a hub older than
/// decision 210 sends them: without the `refused` and `deferred` lists,
/// signed in their place.
fn as_an_older_hub(forge: &Forge, frame: HubFrame) -> HubFrame {
    let Ok(HubMessage::Signed(mut envelope)) = hub_message(&frame) else {
        return frame;
    };
    if envelope.kind != domain::fleet::grants_kind() || !AN_OLDER_HUB.load(Ordering::SeqCst) {
        return frame;
    }
    let mut fields: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&envelope.payload).unwrap();
    fields.remove("refused");
    fields.remove("deferred");
    envelope.payload = serde_json::to_vec(&fields).unwrap();
    forge.sign(envelope)
}

/// A machine whose hub runs an older Ladderback refuses the hub's grants,
/// which name no verdicts, and takes no lease from them (decision 210,
/// I1), but warns why, once while that lasts, and its reports still reach
/// the hub on the same connection.
#[tokio::test]
async fn i1_a_machine_whose_hub_is_older_takes_no_lease_warns_once_and_still_reports() {
    use domain::maintenance::NoLease;

    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing(start).await;
    let outbox = holding_a_report().await;
    let sync = SyncWithHub::new(
        connecting(
            leasing.identity.clone(),
            Arc::new(Rewriting {
                hub: leasing.hub.pairing.clone(),
                hub_identity: leasing.hub.identity.clone(),
                rewrite: as_an_older_hub,
            }),
        ),
        outbox.clone(),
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
    );
    crate::test_log::capture_the_log();
    AN_OLDER_HUB.store(true, Ordering::SeqCst);
    let first = sync.sync_once().await;
    assert!(
        matches!(first, Ok(Synced::Replayed { sent: 1 })),
        "{first:?}"
    );
    assert!(waiting(&outbox).await.is_empty());
    assert_eq!(
        leasing.leases.permits(Some(&photos())).await,
        Err(NoLease::NoneHeld)
    );
    let again = sync.sync_once().await;
    assert!(
        matches!(again, Ok(Synced::Replayed { sent: 0 })),
        "{again:?}"
    );
    // The hub is upgraded, then answers as an older hub once more: a new
    // streak, warned of again.
    AN_OLDER_HUB.store(false, Ordering::SeqCst);
    sync.sync_once().await.unwrap();
    AN_OLDER_HUB.store(true, Ordering::SeqCst);
    sync.sync_once().await.unwrap();
    let logged = crate::test_log::logged_by("app::sync");
    let older: Vec<_> = logged
        .iter()
        .filter(|(_, line)| line.starts_with("the hub runs an older Ladderback"))
        .collect();
    assert_eq!(older.len(), 2, "{logged:?}");
    assert!(
        older.iter().all(|(level, _)| *level == log::Level::Warn),
        "{logged:?}"
    );
}

/// A held connection asks for the leases once a round: the reports it
/// sends after that exchange don't ask for them again.
#[tokio::test]
async fn a_held_connection_asks_for_the_leases_once_before_its_reports() {
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing(start).await;
    let outbox = holding_a_report().await;
    let connector = Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone()));
    let sync = SyncWithHub::new(
        connecting(leasing.identity.clone(), connector.clone()),
        outbox.clone(),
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
    );
    let watched = async {
        for _ in 0..10_000 {
            if waiting(&outbox).await.is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        waiting(&outbox).await.len()
    };
    let running = std::pin::pin!(sync.run());
    let watched = std::pin::pin!(watched);
    let Ok(futures::future::Either::Right((left, _))) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        futures::future::select(running, watched),
    )
    .await
    else {
        panic!("the watch didn't end");
    };
    assert_eq!(left, 0, "the report never went");
    assert_eq!(
        sent_of(&connector, &domain::fleet::repos_kind()).len(),
        1,
        "the leases were asked for again with the report"
    );
}

/// The hub's grants with a field this build can't read, the `refused` and
/// `deferred` lists in place: not an older hub's answer.
fn with_unreadable_grants(forge: &Forge, frame: HubFrame) -> HubFrame {
    let Ok(HubMessage::Signed(mut envelope)) = hub_message(&frame) else {
        return frame;
    };
    if envelope.kind != domain::fleet::grants_kind() {
        return frame;
    }
    let mut fields: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&envelope.payload).unwrap();
    fields.insert("refused".to_owned(), serde_json::Value::from(7));
    envelope.payload = serde_json::to_vec(&fields).unwrap();
    forge.sign(envelope)
}

/// Grants the machine can't read, though they carry the verdict lists,
/// end the session out of turn: they aren't taken for an older hub's
/// answer, so the reports wait for a hub that answers in turn.
#[tokio::test]
async fn unreadable_grants_end_the_session_rather_than_read_as_an_older_hub() {
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing(start).await;
    let outbox = holding_a_report().await;
    let sync = SyncWithHub::new(
        connecting(
            leasing.identity.clone(),
            Arc::new(Rewriting {
                hub: leasing.hub.pairing.clone(),
                hub_identity: leasing.hub.identity.clone(),
                rewrite: with_unreadable_grants,
            }),
        ),
        outbox.clone(),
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
    );
    let synced = sync.sync_once().await;
    assert!(
        matches!(
            synced,
            Err(crate::sync::SyncFailure::Channel(
                crate::pairing::ChannelError::OutOfTurn
            ))
        ),
        "{synced:?}"
    );
    assert_eq!(waiting(&outbox).await.len(), 1);
}

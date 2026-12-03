//! Which machines the hub's watch finds due an offline alert (decision 168).

use std::sync::Arc;

use domain::fleet::{AgentRecord, AgentStatus, Hostname, OFFLINE_ALERT_AFTER, PublicKey};
use domain::notifications::Event;
use domain::{AgentId, Timestamp, Uuid};

use crate::fakes::{FakeClock, FakeSigning, InMemoryAgentRegistry, InMemoryIdentity, SeededRandom};
use crate::pairing::HubPairing;

fn agent_id(n: u8) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(u128::from(n)))
}

fn hostname(n: u8) -> Hostname {
    Hostname::parse(&format!("laptop-{n}")).unwrap()
}

/// Machine `n`, registered with `status` and never connected.
fn machine(n: u8, status: AgentStatus) -> AgentRecord {
    let at = Timestamp::from_second(1_700_000_000).unwrap();
    AgentRecord {
        agent_id: agent_id(n),
        key: PublicKey::from_bytes([n; 32]).unwrap(),
        hostname: hostname(n),
        status,
        counter: 1,
        last_seen: at,
        zone: None,
        version: None,
    }
}

/// Only an approved machine is alerted: one that waits for a person to
/// approve it is never due, however long it is offline.
#[tokio::test]
async fn a_machine_waiting_for_approval_is_never_due() {
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let registry = Arc::new(InMemoryAgentRegistry::new());
    registry.hold(machine(1, AgentStatus::Pending { since: start }));
    registry.hold(machine(2, AgentStatus::Approved { at: start }));
    let clock = Arc::new(FakeClock::new(start));
    let pairing = HubPairing::new(
        registry,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        clock.clone(),
        "0.5.0-hub".to_owned(),
    );
    assert_eq!(pairing.alerts_due().await.unwrap(), vec![]);
    clock.advance(OFFLINE_ALERT_AFTER);
    assert_eq!(
        pairing.alerts_due().await.unwrap(),
        vec![(agent_id(2), Event::machine_offline(hostname(2), start))]
    );
}

/// A configuration that can't be read.
struct ConfigUnreadable;

#[async_trait::async_trait]
impl crate::ports::ConfigStore for ConfigUnreadable {
    async fn load(&self) -> Result<domain::planning::AgentConfig, crate::ports::ConfigError> {
        Err(unreadable())
    }

    async fn save(
        &self,
        _config: &domain::planning::AgentConfig,
    ) -> Result<(), crate::ports::ConfigError> {
        Err(unreadable())
    }

    async fn record_id(
        &self,
        _alias: &domain::RepositoryAlias,
        _read: &domain::planning::RepositoryConfig,
        _id: &domain::RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        Err(crate::ports::RecordError::Store(unreadable()))
    }
}

fn unreadable() -> crate::ports::ConfigError {
    crate::ports::ConfigError::Unavailable {
        file: "config.toml".to_owned(),
        detail: "demo-canary-detail".to_owned(),
    }
}

/// The view of the kit each watched hub had.
fn page_view() -> domain::fleet::KitView {
    domain::fleet::KitView {
        act: domain::fleet::KitAct::Viewed,
        way: domain::fleet::KitWay::Page,
        at: Timestamp::from_second(1_800_000_000).unwrap(),
        viewer: domain::fleet::KitViewer::Admin,
        peer: None,
    }
}

/// A hub whose kit was viewed once, on its page, watched over `config`.
async fn watched_kit(
    config: Arc<dyn crate::ports::ConfigStore>,
) -> (super::WatchMachines, Arc<crate::fakes::InMemoryKitViews>) {
    let (watch, views, _) = watched_kit_in(
        config,
        Arc::new(InMemoryAgentRegistry::new()),
        Arc::new(crate::fakes::FakeSecrets::default()),
    )
    .await;
    (watch, views)
}

/// [`watched_kit`] with the machines in `registry`, its channels' URLs in
/// `secrets`, and what was sent.
async fn watched_kit_in(
    config: Arc<dyn crate::ports::ConfigStore>,
    registry: Arc<InMemoryAgentRegistry>,
    secrets: Arc<crate::fakes::FakeSecrets>,
) -> (
    super::WatchMachines,
    Arc<crate::fakes::InMemoryKitViews>,
    Arc<crate::fakes::RecordingNotifier>,
) {
    use crate::ports::KitViews as _;
    let views = Arc::new(crate::fakes::InMemoryKitViews::default());
    views.record(page_view()).await.unwrap();
    let pairing = HubPairing::new(
        registry,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        "0.5.0-hub".to_owned(),
    )
    .with_kit_views(views.clone());
    let notifier = Arc::new(crate::fakes::RecordingNotifier::new());
    let notify = Arc::new(crate::notifications::Notify::new(
        config,
        Arc::new(crate::fakes::InMemoryOperationStore::new()),
        secrets,
        notifier.clone(),
    ));
    (
        super::WatchMachines::new(Arc::new(pairing), notify),
        views,
        notifier,
    )
}

/// A configuration whose one rule sends `hub.recovery_kit_viewed` to a
/// webhook, with its URL in `secrets`.
async fn kit_rule(secrets: &crate::fakes::FakeSecrets) -> Arc<crate::fakes::InMemoryConfigStore> {
    use std::collections::{BTreeMap, BTreeSet};

    use domain::notifications::{
        Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
    };
    use domain::planning::{AgentConfig, AgentSettings, Hooks};
    use domain::secrets::SecretRef;

    use crate::ports::ConfigStore as _;
    secrets.set_env("DEMO_KIT_URL", "https://hooks.example/kit");
    let channel = ChannelName::parse("desk").unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_KIT_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse("kit").unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::HubRecoveryKitViewed]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::new(),
        vec![],
    )
    .unwrap()
    .with_notifications(notifications)
    .unwrap();
    let store = Arc::new(crate::fakes::InMemoryConfigStore::new());
    store.save(&config).await.unwrap();
    store
}

/// Machines that can't be read leave the kit's views to tell.
#[tokio::test]
async fn a_view_of_the_kit_is_told_while_the_machines_cant_be_read() {
    use crate::ports::KitViews as _;
    let registry = Arc::new(InMemoryAgentRegistry::new());
    registry.fails_to_list(crate::ports::StoreError::Unavailable {
        detail: "demo".to_owned(),
    });
    let secrets = Arc::new(crate::fakes::FakeSecrets::default());
    let config = kit_rule(&secrets).await;
    let (watch, views, notifier) = watched_kit_in(config, registry, secrets).await;
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(notifier.delivered().len(), 1);
    assert_eq!(views.untold().await, Ok(vec![]));
}

/// A view sent whose marking failed is sent once while the daemon runs,
/// and marked told once the views can be written again.
#[tokio::test]
async fn a_view_sent_but_not_marked_told_is_not_sent_again() {
    use crate::ports::KitViews as _;
    let secrets = Arc::new(crate::fakes::FakeSecrets::default());
    let config = kit_rule(&secrets).await;
    let (watch, views, notifier) =
        watched_kit_in(config, Arc::new(InMemoryAgentRegistry::new()), secrets).await;
    views.refuse_writes(Some(crate::ports::KitViewsError::Damaged));
    watch.watch().await;
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 1, "sent once");
    assert_eq!(views.untold().await, Ok(vec![page_view()]));
    views.refuse_writes(None);
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 1, "and never again");
    assert_eq!(views.untold().await, Ok(vec![]));
    views.record(page_view()).await.unwrap();
    watch.watch().await;
    assert_eq!(
        notifier.delivered().len(),
        2,
        "a later view, though the same, is told"
    );
}

/// A view is told once: the watch marks it told even when no rule sends
/// `hub.recovery_kit_viewed`, so a rule added later isn't sent old views.
#[tokio::test]
async fn a_view_of_the_kit_is_told_once_whether_or_not_a_rule_sends_it() {
    use crate::ports::KitViews as _;
    let (watch, views) = watched_kit(Arc::new(crate::fakes::InMemoryConfigStore::new())).await;
    assert_eq!(watch.watch().await, vec![]);
    assert_eq!(views.untold().await, Ok(vec![]));
}

/// A configuration that can't be read sends nothing, and leaves the view
/// to tell at the next watch.
#[tokio::test]
async fn a_view_of_the_kit_waits_while_the_configuration_cant_be_read() {
    use crate::ports::KitViews as _;
    let (watch, views) = watched_kit(Arc::new(ConfigUnreadable)).await;
    assert_eq!(
        watch.watch().await,
        vec![crate::notifications::Report::ConfigUnavailable(unreadable())]
    );
    assert_eq!(views.untold().await.unwrap().len(), 1);
}

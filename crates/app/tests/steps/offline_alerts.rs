//! Steps for `features/fleet/offline_alerts.feature`: the hub watching its
//! machines every 30 seconds on its clock and telling its notification
//! rules when one has stayed offline 15 minutes, and when one it alerted
//! came back (technical design §7.2, §11; §16, decision 168). The machine
//! goes offline as `staying_connected.feature`'s does: it stops sending,
//! and the hub closes its connection 90 seconds later.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app::fakes::{FakeSecrets, InMemoryConfigStore, InMemoryOperationStore, RecordingNotifier};
use app::notifications::Notify;
use app::pairing::{MACHINES_WATCHED_EVERY, WatchMachines};
use app::ports::{Clock as _, ConfigError, ConfigStore, Notification, RecordError};
use async_trait::async_trait;
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::notifications::{
    Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
};
use domain::planning::{AgentConfig, AgentSettings, Hooks, RepositoryConfig};
use domain::secrets::SecretRef;
use domain::{RepositoryAlias, RepositoryId};

use super::Agent;
use super::staying_connected::is_connected;
use super::sync_replay::{first, keeps_syncing};

/// The webhook the hub's rule sends to.
const OPS_URL: &str = "https://ops.example/hook";

/// The rules' configuration, which a step makes unreadable and readable
/// again.
#[derive(Default)]
struct Switchable {
    inner: InMemoryConfigStore,
    unreadable: AtomicBool,
}

#[async_trait]
impl ConfigStore for Switchable {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Err(ConfigError::Unavailable {
                file: "/home/demo/.config/ladderback/config.toml".to_owned(),
                detail: "permission denied".to_owned(),
            });
        }
        self.inner.load().await
    }

    async fn save(&self, config: &AgentConfig) -> Result<(), ConfigError> {
        self.inner.save(config).await
    }

    async fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<(), RecordError> {
        self.inner.record_id(alias, read, id).await
    }
}

/// The hub's notification rules and what they were sent.
pub(super) struct Alerting {
    config: Arc<Switchable>,
    notify: Arc<Notify>,
    notifier: Arc<RecordingNotifier>,
}

fn alerting(agent: &Agent) -> &Alerting {
    agent
        .pairing
        .alerts
        .as_ref()
        .expect("the hub has a notification rule")
}

/// What the hub's rules were sent, in order.
pub(super) fn sent(agent: &Agent) -> Vec<Notification> {
    alerting(agent).notifier.delivered()
}

/// A configuration whose one rule, "machines", sends `events` to the
/// channel `channel`, of `kind`.
fn rule(events: &str, channel: &str, kind: ChannelKind) -> AgentConfig {
    let kinds: BTreeSet<EventKind> = events
        .split(", ")
        .map(|name| EventKind::parse(name).expect("an event"))
        .collect();
    let channel = ChannelName::parse(channel).unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(kind, SecretRef::Env("DEMO_OPS_URL".to_owned()), None).unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse("machines").unwrap(),
            Rule::new(kinds, channel, BTreeSet::new(), None).unwrap(),
        )]),
    )
    .unwrap();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::new(),
        vec![],
    )
    .unwrap()
    .with_notifications(notifications)
    .unwrap()
}

impl Alerting {
    /// Rules whose one rule sends `events` to the channel `channel`, of
    /// `kind`, recording what they send.
    pub(super) async fn new(events: &str, channel: &str, kind: ChannelKind) -> Self {
        let secrets = Arc::new(FakeSecrets::new());
        secrets.set_env("DEMO_OPS_URL", OPS_URL);
        let config = Arc::new(Switchable::default());
        config.save(&rule(events, channel, kind)).await.unwrap();
        let notifier = Arc::new(RecordingNotifier::new());
        let notify = Arc::new(Notify::new(
            config.clone(),
            Arc::new(InMemoryOperationStore::new()),
            secrets,
            notifier.clone(),
        ));
        Self {
            config,
            notify,
            notifier,
        }
    }

    /// What tells the rules.
    pub(super) fn notify(&self) -> Arc<Notify> {
        Arc::clone(&self.notify)
    }

    /// The lock each delivery waits for: holding it keeps the channel
    /// from answering, as a slow one.
    pub(super) fn gate(&self) -> Arc<futures::lock::Mutex<()>> {
        self.notifier.gate()
    }

    /// The rules' notifier, which says how many deliveries wait while
    /// the channel is slow.
    pub(super) fn notifier(&self) -> Arc<RecordingNotifier> {
        Arc::clone(&self.notifier)
    }

    /// What the rules were sent, in order.
    pub(super) fn sent(&self) -> Vec<Notification> {
        self.notifier.delivered()
    }

    /// Whether the rules' configuration can't be read.
    pub(super) fn set_unreadable(&self, unreadable: bool) {
        self.config.unreadable.store(unreadable, Ordering::SeqCst);
    }

    /// The one rule now sends `events` to the webhook channel `channel`.
    pub(super) async fn send_only(&self, events: &str, channel: &str) {
        self.config
            .save(&rule(events, channel, ChannelKind::Webhook))
            .await
            .unwrap();
    }
}

#[given(regex = r#"^the hub has a rule that sends "([^"]+)" to the webhook channel "([^"]+)"$"#)]
async fn hub_rule(agent: &mut Agent, events: String, channel: String) {
    agent.pairing.alerts = Some(Alerting::new(&events, &channel, ChannelKind::Webhook).await);
}

#[given(regex = r#"^the hub's rule for "([^"]+)" is changed to send only "([^"]+)"$"#)]
#[when(regex = r#"^the hub's rule for "([^"]+)" is changed to send only "([^"]+)"$"#)]
async fn rule_changed(agent: &mut Agent, channel: String, events: String) {
    alerting(agent)
        .config
        .save(&rule(&events, &channel, ChannelKind::Webhook))
        .await
        .unwrap();
}

/// The hub watches its machines once, as its daemon does every 30
/// seconds, and nothing was left to report.
async fn watch(agent: &Agent) {
    let watch = WatchMachines::new(
        agent.pairing.hub().pairing.clone(),
        alerting(agent).notify.clone(),
    );
    assert_eq!(watch.watch().await, vec![]);
}

#[when("the hub watches its machines")]
async fn watches(agent: &mut Agent) {
    watch(agent).await;
}

#[when(regex = r"^the hub watches its machines for (\d+) (?:more )?minutes?$")]
async fn watches_for(agent: &mut Agent, minutes: i64) {
    let watches = SignedDuration::from_mins(minutes).as_secs() / MACHINES_WATCHED_EVERY.as_secs();
    for _ in 0..watches {
        agent.pairing.hub().clock.advance(MACHINES_WATCHED_EVERY);
        first(agent).connector.close_silent().await;
        watch(agent).await;
    }
}

#[when(regex = r"^the hub's clock is set forward (\d+) hours?$")]
fn clock_set_forward(agent: &mut Agent, hours: i64) {
    // Only the wall clock steps: the hub's monotonic time doesn't move.
    agent
        .pairing
        .hub()
        .clock
        .suspend(SignedDuration::from_hours(hours));
}

#[when("the agent starts again and connects to its hub")]
async fn starts_again(agent: &mut Agent) {
    keeps_syncing(agent).await;
    is_connected(agent).await;
}

/// The hub's daemon starts again, and watches its machines at once, as its
/// first tick does.
#[when("the hub's daemon restarts")]
async fn hub_restarts(agent: &mut Agent) {
    let restarted = agent.pairing.hub().restarted().await;
    agent.pairing.hub = Some(restarted);
    watch(agent).await;
}

#[then(regex = r#"^"([^"]+)" was sent nothing$"#)]
fn sent_nothing(agent: &mut Agent, _channel: String) {
    let sent = sent(agent);
    assert!(sent.is_empty(), "{sent:?}");
}

/// Each notification was sent to the one webhook of the hub's rule.
fn to_ops(sent: &[Notification]) {
    for notification in sent {
        assert_eq!(notification.destination.url.expose(), OPS_URL);
    }
}

#[then(regex = r#"^"([^"]+)" was sent "([^"]+)" for "([^"]+)", offline since (\d+) minutes ago$"#)]
fn sent_offline(
    agent: &mut Agent,
    _channel: String,
    event: String,
    hostname: String,
    minutes: i64,
) {
    let sent = sent(agent);
    to_ops(&sent);
    let [notification] = sent.as_slice() else {
        panic!("one notification: {sent:?}");
    };
    let since = agent
        .pairing
        .hub()
        .clock
        .now()
        .checked_sub(SignedDuration::from_mins(minutes))
        .unwrap();
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification
            .event
            .machine
            .as_ref()
            .map(|machine| machine.as_str()),
        Some(hostname.as_str())
    );
    assert_eq!(notification.event.at, since);
}

#[then(regex = r#"^"([^"]+)" was sent only "([^"]+)"$"#)]
fn sent_only(agent: &mut Agent, _channel: String, event: String) {
    let sent = sent(agent);
    let kinds: Vec<&str> = sent.iter().map(|sent| sent.event.kind.name()).collect();
    assert_eq!(kinds, [event.as_str()]);
}

#[then(regex = r#"^"([^"]+)" was sent "([^"]+)", then "([^"]+)" for "([^"]+)", back online now$"#)]
fn sent_offline_then_online(
    agent: &mut Agent,
    _channel: String,
    offline: String,
    online: String,
    hostname: String,
) {
    let sent = sent(agent);
    to_ops(&sent);
    let kinds: Vec<&str> = sent.iter().map(|sent| sent.event.kind.name()).collect();
    assert_eq!(kinds, [offline.as_str(), online.as_str()]);
    let [_, back] = sent.as_slice() else {
        panic!("two notifications: {sent:?}");
    };
    let back = &back.event;
    assert_eq!(
        back.machine.as_ref().map(|machine| machine.as_str()),
        Some(hostname.as_str())
    );
    assert_eq!(back.at, agent.pairing.hub().clock.now());
}

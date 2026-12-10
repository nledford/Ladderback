//! The claims the hub refused, as its watch tells them (decision 210).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use domain::fleet::{AgentRecord, AgentStatus, Hostname, PublicKey};
use domain::maintenance::{
    ClaimRefused, HubRecovery, Lease, LeaseEpoch, ProvenFloor, ReleaseRefused, RepositoryOwnership,
    RepositoryReport, RepositoryReports, StartWindow,
};
use domain::notifications::{
    Channel, ChannelKind, ChannelName, Event, EventKind, Notifications, Rule, RuleName,
};
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Location, Locations, Maintenance, RepositoryConfig,
    RepositorySettings,
};
use domain::secrets::SecretRef;
use domain::{AgentId, RepositoryAlias, RepositoryId, Timestamp, Uuid};

use crate::fakes::{
    FakeClock, FakeSecrets, FakeSigning, InMemoryAgentRegistry, InMemoryConfigStore,
    InMemoryDriveFlush, InMemoryIdentity, InMemoryOperationStore, InMemoryOwnershipRegistry,
    RecordingNotifier, SeededRandom,
};
use crate::notifications::Notify;
use crate::ownership::RepositoryOwners;
use crate::pairing::{HubPairing, WatchMachines};
use crate::ports::{
    ClaimDecision, Clock as _, ConfigStore, KeptRefusal, OwnershipRegistry, StoreError,
};

mod shown;

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn agent_id(n: u8) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(u128::from(n)))
}

fn hostname(name: &str) -> Hostname {
    Hostname::parse(name).unwrap()
}

/// Repository `digit`'s ID.
fn repository(digit: char) -> RepositoryId {
    RepositoryId::parse(&digit.to_string().repeat(64)).unwrap()
}

fn alias(name: &str) -> RepositoryAlias {
    RepositoryAlias::parse(name).unwrap()
}

/// The machines "laptop" (1) and "nas" (2), approved.
fn machines() -> Arc<InMemoryAgentRegistry> {
    let registry = Arc::new(InMemoryAgentRegistry::new());
    for (n, name) in [(1, "laptop"), (2, "nas")] {
        registry.hold(AgentRecord {
            agent_id: agent_id(n),
            key: PublicKey::from_bytes([n; 32]).unwrap(),
            hostname: hostname(name),
            status: AgentStatus::Approved { at: now() },
            counter: 1,
            last_seen: now(),
            zone: None,
            version: None,
        });
    }
    registry
}

/// `agent`'s report claiming repository `digit`, which holds another
/// machine's snapshots when `shared`.
fn claim(digit: char, shared: bool) -> RepositoryReport {
    RepositoryReport {
        repository: repository(digit),
        request: Maintenance::Local,
        holds_other_agents_snapshots: shared,
        floor: None,
    }
}

/// A registry in which "nas" holds "a", and "laptop"'s claims of "a" and
/// of "b", which holds another machine's snapshots, are refused.
async fn refusals() -> Arc<InMemoryOwnershipRegistry> {
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    for (agent, claims) in [
        (agent_id(2), vec![claim('a', false)]),
        (agent_id(1), vec![claim('a', false), claim('b', true)]),
    ] {
        registry
            .report(
                agent,
                &RepositoryReports::new(claims),
                &[],
                now(),
                &StartWindow::default(),
                false,
            )
            .await
            .unwrap();
    }
    registry
}

/// The hub's own configuration: repository "a" under the alias "photos",
/// and a rule sending `repo.claim_rejected` to a webhook whose URL is in
/// `secrets`.
async fn hub_config(secrets: &FakeSecrets) -> Arc<InMemoryConfigStore> {
    secrets.set_env("DEMO_CLAIMS_URL", "https://hooks.example/claims");
    let channel = ChannelName::parse("desk").unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_CLAIMS_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse("claims").unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::RepoClaimRejected]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    let photos = RepositoryConfig {
        settings: RepositorySettings {
            repository: "/srv/demo/photos".to_owned(),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        locations: Locations {
            first_when: None,
            further: Vec::<Location>::new(),
        },
        id: Some(repository('a')),
        maintenance: Maintenance::None,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias("photos"), photos)]),
        vec![],
    )
    .unwrap()
    .with_notifications(notifications)
    .unwrap();
    let store = Arc::new(InMemoryConfigStore::new());
    store.save(&config).await.unwrap();
    store
}

/// The hub over `machines` and `registry`.
fn hub(machines: Arc<InMemoryAgentRegistry>, registry: Arc<dyn OwnershipRegistry>) -> HubPairing {
    let clock = Arc::new(FakeClock::new(now()));
    let owners = RepositoryOwners::new(
        machines.clone(),
        registry,
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    );
    HubPairing::new(
        machines,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        clock,
        "0.5.0-hub".to_owned(),
    )
    .with_owners(Arc::new(owners))
}

/// A watch of `pairing` telling through `config`, and what it sent.
fn watch(
    pairing: HubPairing,
    config: Arc<dyn ConfigStore>,
    secrets: Arc<FakeSecrets>,
) -> (WatchMachines, Arc<RecordingNotifier>) {
    let notifier = Arc::new(RecordingNotifier::new());
    let notify = Arc::new(Notify::new(
        config,
        Arc::new(InMemoryOperationStore::new()),
        secrets,
        notifier.clone(),
    ));
    (WatchMachines::new(Arc::new(pairing), notify), notifier)
}

/// Each refused claim is told once, naming the claimant, the repository
/// and the holder: the next watch tells nothing again.
#[tokio::test]
async fn a_refused_claim_is_told_once_naming_the_claimant() {
    let secrets = Arc::new(FakeSecrets::default());
    let config: Arc<dyn ConfigStore> = hub_config(&secrets).await;
    let registry = refusals().await;
    let pairing = hub(machines(), registry.clone());
    let (watch, notifier) = watch(pairing, config, secrets);
    watch.watch().await;
    watch.watch().await;
    let told: Vec<Event> = notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event)
        .collect();
    assert_eq!(told.len(), 2, "each refusal once: {told:?}");
    assert_eq!(
        told.first(),
        Some(&Event::machine_claim_rejected(
            hostname("laptop"),
            alias("photos"),
            Some(hostname("nas")),
            now(),
        ))
    );
    assert_eq!(
        told.get(1),
        Some(&Event::machine_claim_rejected(
            hostname("laptop"),
            alias("bbbbbbbb"),
            None,
            now(),
        ))
    );
    assert!(
        registry
            .refusals()
            .await
            .unwrap()
            .iter()
            .all(|kept| kept.told)
    );
}

/// A configuration that can't be read.
struct ConfigUnreadable;

#[async_trait::async_trait]
impl ConfigStore for ConfigUnreadable {
    async fn load(&self) -> Result<AgentConfig, crate::ports::ConfigError> {
        Err(unreadable())
    }

    async fn save(&self, _config: &AgentConfig) -> Result<(), crate::ports::ConfigError> {
        Err(unreadable())
    }

    async fn record_id(
        &self,
        _alias: &RepositoryAlias,
        _read: &RepositoryConfig,
        _id: &RepositoryId,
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

/// A configuration that can't be read tells nothing, and leaves each
/// refusal to tell at the next watch.
#[tokio::test]
async fn a_configuration_that_cant_be_read_leaves_the_refusals_to_tell() {
    let secrets = Arc::new(FakeSecrets::default());
    let registry = refusals().await;
    let unreadable: Arc<dyn ConfigStore> = Arc::new(ConfigUnreadable);
    let pairing = hub(machines(), registry.clone());
    let (watch, notifier) = watch(pairing, unreadable, secrets);
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 0);
    assert!(
        registry
            .refusals()
            .await
            .unwrap()
            .iter()
            .all(|kept| !kept.told)
    );
}

/// A configuration that can't be read the first time only.
struct ConfigUnreadableOnce {
    config: Arc<InMemoryConfigStore>,
    failed: AtomicBool,
}

#[async_trait::async_trait]
impl ConfigStore for ConfigUnreadableOnce {
    async fn load(&self) -> Result<AgentConfig, crate::ports::ConfigError> {
        if self.failed.swap(true, Ordering::SeqCst) {
            self.config.load().await
        } else {
            Err(unreadable())
        }
    }

    async fn save(&self, config: &AgentConfig) -> Result<(), crate::ports::ConfigError> {
        self.config.save(config).await
    }

    async fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        self.config.record_id(alias, read, id).await
    }
}

/// The configuration is read once a watch: a watch that couldn't read it
/// tells nothing, rather than name a repository by its short ID and tell
/// it by a configuration read after, and the next watch names it by its
/// alias.
#[tokio::test]
async fn a_watch_names_and_tells_a_refusal_by_one_reading_of_the_configuration() {
    let secrets = Arc::new(FakeSecrets::default());
    let config: Arc<dyn ConfigStore> = Arc::new(ConfigUnreadableOnce {
        config: hub_config(&secrets).await,
        failed: AtomicBool::new(false),
    });
    let registry = refusals().await;
    let pairing = hub(machines(), registry.clone());
    let (watch, notifier) = watch(pairing, config, secrets);
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 0);
    watch.watch().await;
    let repositories: Vec<Option<RepositoryAlias>> = notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event.repository)
        .collect();
    assert_eq!(
        repositories,
        [Some(alias("photos")), Some(alias("bbbbbbbb"))]
    );
}

/// A registry whose first marking of refusals told fails, and which keeps
/// the numbers each marking asked for.
struct MarkingFailsOnce {
    registry: Arc<InMemoryOwnershipRegistry>,
    failed: AtomicBool,
    asked: std::sync::Mutex<Vec<Vec<u64>>>,
}

#[async_trait::async_trait]
impl OwnershipRegistry for MarkingFailsOnce {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Vec<ClaimDecision>, StoreError> {
        self.registry
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        self.registry
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<domain::maintenance::Heard, StoreError> {
        self.registry
            .hear_hold_after_leaving(agent, until, now)
            .await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        self.registry.end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry.holds_after_leaving(now).await
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry
            .hold_after_leaving_over(hub, repository, now)
            .await
    }

    async fn recovery(&self) -> Result<HubRecovery, StoreError> {
        self.registry.recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        self.registry.end_recovery().await
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        self.registry.reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.registry.release(agent, repository, epoch).await
    }

    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        self.registry.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.asked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(told.to_vec());
        if self.failed.swap(true, Ordering::SeqCst) {
            self.registry.refusals_told(told).await
        } else {
            Err(StoreError::Unavailable {
                detail: "database is locked".to_owned(),
            })
        }
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        self.registry.ownership(repository).await
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        self.registry.reporters(repository).await
    }
}

/// Refusals told whose marking failed aren't told again: the next watch
/// marks them told alone.
#[tokio::test]
async fn refusals_told_whose_marking_failed_are_marked_at_the_next_watch_and_not_told_again() {
    let secrets = Arc::new(FakeSecrets::default());
    let config: Arc<dyn ConfigStore> = hub_config(&secrets).await;
    let registry = refusals().await;
    let marking = Arc::new(MarkingFailsOnce {
        registry: registry.clone(),
        failed: AtomicBool::new(false),
        asked: std::sync::Mutex::default(),
    });
    let pairing = hub(machines(), marking);
    let (watch, notifier) = watch(pairing, config, secrets);
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 2);
    assert!(
        registry
            .refusals()
            .await
            .unwrap()
            .iter()
            .all(|kept| !kept.told),
        "the first marking failed"
    );
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 2, "nothing told again");
    assert!(
        registry
            .refusals()
            .await
            .unwrap()
            .iter()
            .all(|kept| kept.told)
    );
}

/// A refusal sent whose marking failed, and which has ended since, is
/// dropped rather than kept for marking: what the watch keeps is bounded
/// by the refusals still untold.
#[tokio::test]
async fn a_refusal_sent_whose_marking_failed_and_that_ended_since_is_not_marked() {
    let secrets = Arc::new(FakeSecrets::default());
    let config: Arc<dyn ConfigStore> = hub_config(&secrets).await;
    let registry = refusals().await;
    let marking = Arc::new(MarkingFailsOnce {
        registry: registry.clone(),
        failed: AtomicBool::new(false),
        asked: std::sync::Mutex::default(),
    });
    let pairing = hub(machines(), marking.clone());
    let (watch, notifier) = watch(pairing, config, secrets);
    watch.watch().await;
    assert_eq!(notifier.delivered().len(), 2);
    let kept = registry.refusals().await.unwrap();
    let of_a = kept
        .iter()
        .find(|refusal| refusal.repository == repository('a'))
        .map(|refusal| refusal.number);
    // "laptop" stops claiming "b": that refusal ends.
    registry
        .report(
            agent_id(1),
            &RepositoryReports::new(vec![claim('a', false)]),
            &[],
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    watch.watch().await;
    let asked = marking
        .asked
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(asked.get(1), Some(&of_a.into_iter().collect::<Vec<_>>()));
}

/// A claimant removed since its refusal was read tells nothing, and the
/// refusals after it are still told.
#[tokio::test]
async fn a_refusal_of_a_machine_removed_since_tells_nothing_and_the_others_are_told() {
    let secrets = Arc::new(FakeSecrets::default());
    let config: Arc<dyn ConfigStore> = hub_config(&secrets).await;
    let registry = refusals().await;
    // "desktop" (3) is refused "a" too, after "laptop" (1), whom the hub
    // removed since.
    registry
        .report(
            agent_id(3),
            &RepositoryReports::new(vec![claim('a', false)]),
            &[],
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let machines = Arc::new(InMemoryAgentRegistry::new());
    for (n, name) in [(2, "nas"), (3, "desktop")] {
        machines.hold(AgentRecord {
            agent_id: agent_id(n),
            key: PublicKey::from_bytes([n; 32]).unwrap(),
            hostname: hostname(name),
            status: AgentStatus::Approved { at: now() },
            counter: 1,
            last_seen: now(),
            zone: None,
            version: None,
        });
    }
    let pairing = hub(machines, registry.clone());
    let (watch, notifier) = watch(pairing, config, secrets);
    watch.watch().await;
    let told: Vec<Event> = notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event)
        .collect();
    assert_eq!(
        told,
        [Event::machine_claim_rejected(
            hostname("desktop"),
            alias("photos"),
            Some(hostname("nas")),
            now(),
        )]
    );
}

/// A watch reads each machine's hostname once, however many of the
/// refusals it tells name it, as the claimant or as the holder: "laptop"'s
/// two refusals, one held by "nas", read two names.
#[tokio::test]
async fn a_watch_reads_each_machines_name_once() {
    let secrets = FakeSecrets::default();
    let config = hub_config(&secrets).await.load().await.unwrap();
    let registry = refusals().await;
    let machines = machines();
    let pairing = hub(machines.clone(), registry.clone());
    // Each reading of a machine moves this clock on by a second.
    let reads = Arc::new(FakeClock::auto_advancing(now()));
    machines.takes_to_read(reads.clone(), domain::SignedDuration::from_secs(1));
    let untold = registry.refusals().await.unwrap();
    let events = pairing.refusal_events(untold, &config).await.unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(
        reads.now(),
        now()
            .checked_add(domain::SignedDuration::from_secs(2))
            .unwrap()
    );
}

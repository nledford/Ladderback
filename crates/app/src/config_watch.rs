//! Status hints from the configuration store (decision 251): a plan added,
//! removed or edited, or another status fact changed by a save or by a hand
//! edit read back, is announced on the daemon's event bus once the store has
//! it. The daemon wraps its configuration store with [`WatchingConfig`],
//! whose `load` catches a `config.toml` edit as well as a write through the
//! agent, and whose `save` and `record_id` announce only when a fact the
//! status shows changed.

use std::sync::{Arc, Mutex, PoisonError};

use api::{Topic, UiEvent};
use async_trait::async_trait;
use domain::planning::{AgentConfig, ConfigRevision, ProposalId};
use domain::{RepositoryAlias, RepositoryId};

use crate::ports::{
    ConfigDraft, ConfigDrafts, ConfigError, ConfigStore, EventBus, RecordError, SavedOver,
};

/// Which status topics differ between `before` and `after` (decision 251).
/// A plan change names `plans`; a notification rule change names
/// `untold-failures`; a repository entry change can affect the unreadable,
/// maintained and attention lists, so it names all three. The hint carries no
/// state: a client that hears it reads the status again.
pub fn status_topics(before: &AgentConfig, after: &AgentConfig) -> Vec<Topic> {
    let mut topics = Vec::new();
    if before.plans() != after.plans() {
        // Which plans are scheduled decides which failures no rule tells.
        topics.extend([Topic::Plans, Topic::UntoldFailures]);
    }
    if before.repositories() != after.repositories() {
        topics.extend([
            Topic::UnreadableRepositories,
            Topic::MaintainedRepositories,
            Topic::RepositoryAttention,
        ]);
    }
    if before.notifications() != after.notifications() && !topics.contains(&Topic::UntoldFailures) {
        topics.push(Topic::UntoldFailures);
    }
    topics
}

/// The topics of a change from `before` to `after` in which `alias`'s entry
/// recorded `id`: what an ID changes, the attention list's and, for a
/// repository this machine maintains, the maintained list's, with every
/// other change found as [`status_topics`] finds it, as a hand edit read
/// back with the ID.
fn recorded_topics(
    before: &AgentConfig,
    after: &AgentConfig,
    alias: &RepositoryAlias,
    id: &RepositoryId,
) -> Vec<Topic> {
    let mut recorded = before.repositories().clone();
    let Some(entry) = recorded.get_mut(alias) else {
        return status_topics(before, after);
    };
    entry.id = Some(id.clone());
    let maintained = entry.maintenance != domain::planning::Maintenance::None;
    if recorded != *after.repositories() {
        return status_topics(before, after);
    }
    let mut topics: Vec<Topic> = status_topics(before, after)
        .into_iter()
        .filter(|topic| {
            !matches!(
                topic,
                Topic::UnreadableRepositories
                    | Topic::MaintainedRepositories
                    | Topic::RepositoryAttention
            )
        })
        .collect();
    if maintained {
        topics.push(Topic::MaintainedRepositories);
    }
    topics.push(Topic::RepositoryAttention);
    topics
}

/// A [`ConfigStore`] that announces the status topics each change of what it
/// stores touches. The first `load` remembers the configuration without
/// announcing anything, so starting the daemon is not a change; a later
/// `load` that reads a different configuration, as after a hand edit, and
/// every successful `save` that changes a status fact, tells `events` once.
/// A `record_id` names what an ID changes, and any hand edit it reads back.
/// A proposal's apply saves through it too ([`ConfigDrafts`]), so its change
/// is remembered and announced here alone.
pub struct WatchingConfig {
    inner: Arc<dyn ConfigStore>,
    drafts: Arc<dyn ConfigDrafts>,
    events: Arc<dyn EventBus>,
    last: Mutex<Option<AgentConfig>>,
}

impl WatchingConfig {
    pub fn new(
        inner: Arc<dyn ConfigStore>,
        drafts: Arc<dyn ConfigDrafts>,
        events: Arc<dyn EventBus>,
    ) -> Self {
        Self {
            inner,
            drafts,
            events,
            last: Mutex::new(None),
        }
    }

    /// Remembers `config`, returning the topics its change from the one
    /// remembered before touches, or none on the first read or if it didn't
    /// change.
    fn observe(&self, config: &AgentConfig) -> Vec<Topic> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let topics = match last.as_ref() {
            Some(previous) if previous != config => status_topics(previous, config),
            _ => Vec::new(),
        };
        *last = Some(config.clone());
        topics
    }

    /// The configuration a write replaces: the one remembered, or the
    /// stored one before the first load.
    async fn before(&self) -> Option<AgentConfig> {
        let remembered = {
            let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            last.clone()
        };
        match remembered {
            Some(before) => Some(before),
            None => self.inner.load().await.ok(),
        }
    }

    /// Remembers `config` without announcing a hint.
    fn remember(&self, config: &AgentConfig) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(config.clone());
    }

    /// Remembers `config` after a save whose previous configuration was
    /// `before`, returning the topics the change touched.
    fn replaced(&self, before: Option<&AgentConfig>, config: &AgentConfig) -> Vec<Topic> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let topics = before.map_or_else(Vec::new, |previous| {
            if previous == config {
                Vec::new()
            } else {
                status_topics(previous, config)
            }
        });
        *last = Some(config.clone());
        topics
    }

    async fn announce(&self, topics: Vec<Topic>) {
        if !topics.is_empty() {
            self.events.publish(UiEvent::Changed { topics }).await;
        }
    }
}

#[async_trait]
impl ConfigStore for WatchingConfig {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        let config = self.inner.load().await?;
        let topics = self.observe(&config);
        self.announce(topics).await;
        Ok(config)
    }

    async fn save(&self, config: &AgentConfig) -> Result<(), ConfigError> {
        let before = self.before().await;
        self.inner.save(config).await?;
        let topics = self.replaced(before.as_ref(), config);
        self.announce(topics).await;
        Ok(())
    }

    async fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &domain::planning::RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<(), RecordError> {
        let before = self.before().await;
        self.inner.record_id(alias, read, id).await?;
        if let Ok(config) = self.inner.load().await {
            let topics = before.map_or_else(Vec::new, |before| {
                recorded_topics(&before, &config, alias, id)
            });
            self.remember(&config);
            self.announce(topics).await;
        }
        Ok(())
    }
}

#[async_trait]
impl ConfigDrafts for WatchingConfig {
    async fn draft(&self, config: &AgentConfig) -> Result<ConfigDraft, ConfigError> {
        self.drafts.draft(config).await
    }

    async fn save_over(
        &self,
        base: &ConfigRevision,
        config: &AgentConfig,
        proposal: &ProposalId,
    ) -> Result<SavedOver, ConfigError> {
        let before = self.before().await;
        let saved = self.drafts.save_over(base, config, proposal).await?;
        if matches!(saved, SavedOver::Saved { .. }) {
            let topics = self.replaced(before.as_ref(), config);
            self.announce(topics).await;
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use domain::notifications::{
        Channel, ChannelKind, ChannelName, EventKind, Notifications, Rule, RuleName,
    };
    use domain::planning::{
        AgentSettings, Hooks, Maintenance, Plan, ProposalId, RepositoryConfig, RepositorySettings,
        Source,
    };
    use domain::secrets::SecretRef;
    use domain::{PlanId, RepositoryAlias, RepositoryId};
    use futures::{FutureExt, StreamExt};

    use super::*;
    use crate::fakes::{InMemoryConfigStore, InMemoryEventBus};
    use crate::ports::SavedOver;

    fn alias() -> RepositoryAlias {
        RepositoryAlias::parse("nas").unwrap()
    }

    fn repository() -> RepositoryConfig {
        RepositoryConfig {
            locations: Default::default(),
            id: None,
            settings: RepositorySettings {
                repository: "/srv/demo-repo".to_owned(),
                repo_hot: None,
                password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance: Default::default(),
            group_by: Default::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        }
    }

    fn notifications_for(plan: &str) -> Notifications {
        let ops = ChannelName::parse("ops").unwrap();
        let channel = Channel::new(
            ChannelKind::Ntfy,
            SecretRef::Env("DEMO_TOPIC_URL".into()),
            None,
        )
        .unwrap();
        let rule = Rule::new(
            [EventKind::BackupFailed].into_iter().collect(),
            ops.clone(),
            [PlanId::parse(plan).unwrap()].into_iter().collect(),
            None,
        )
        .unwrap();
        Notifications::new(
            BTreeMap::from([(ops, channel)]),
            BTreeMap::from([(RuleName::parse("failures").unwrap(), rule)]),
        )
        .unwrap()
    }

    fn config(plans: &[&str]) -> AgentConfig {
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(alias(), repository())]),
            plans
                .iter()
                .map(|name| {
                    Plan::new(
                        PlanId::parse(name).unwrap(),
                        alias(),
                        vec![Source::parse(&format!("/home/demo/{name}")).unwrap()],
                    )
                })
                .collect(),
        )
        .unwrap()
    }

    async fn hints(heard: &mut futures::stream::BoxStream<'static, UiEvent>) -> Vec<Vec<Topic>> {
        let mut found = Vec::new();
        while let Some(Some(event)) = heard.next().now_or_never() {
            if let UiEvent::Changed { topics } = event {
                found.push(topics);
            }
        }
        found
    }

    #[tokio::test]
    async fn a_hand_edit_read_back_names_the_plan_topic_once() {
        let inner = Arc::new(InMemoryConfigStore::new());
        let first = config(&["home"]);
        inner.save(&first).await.unwrap();
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let watched = WatchingConfig::new(inner.clone(), inner.clone(), events);

        assert_eq!(watched.load().await.unwrap(), first);
        assert_eq!(watched.load().await.unwrap(), first);
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());

        inner.save(&config(&["home", "docs"])).await.unwrap();
        watched.load().await.unwrap();
        assert_eq!(
            hints(&mut heard).await,
            vec![vec![Topic::Plans, Topic::UntoldFailures]]
        );
        watched.load().await.unwrap();
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());
    }

    #[test]
    fn status_topics_name_each_changed_group() {
        let base = config(&["home"]);
        assert_eq!(status_topics(&base, &base), Vec::<Topic>::new());
        assert_eq!(
            status_topics(&base, &config(&["home", "docs"])),
            vec![Topic::Plans, Topic::UntoldFailures],
            "which plans are scheduled decides which failures no rule tells"
        );
        let mut changed_repository = repository();
        changed_repository.settings.repository = "/srv/other-repo".to_owned();
        let repository_changed = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(alias(), changed_repository)]),
            base.plans().to_vec(),
        )
        .unwrap();
        assert_eq!(
            status_topics(&base, &repository_changed),
            vec![
                Topic::UnreadableRepositories,
                Topic::MaintainedRepositories,
                Topic::RepositoryAttention,
            ]
        );
        let notified = base
            .clone()
            .with_notifications(notifications_for("home"))
            .unwrap();
        assert_eq!(status_topics(&base, &notified), vec![Topic::UntoldFailures]);
    }

    #[tokio::test]
    async fn recording_a_repository_id_names_only_what_an_id_changes() {
        for (maintained, expected) in [
            (
                Maintenance::Local,
                vec![vec![
                    Topic::MaintainedRepositories,
                    Topic::RepositoryAttention,
                ]],
            ),
            (Maintenance::None, vec![vec![Topic::RepositoryAttention]]),
        ] {
            let inner = Arc::new(InMemoryConfigStore::new());
            let mut entry = repository();
            entry.maintenance = maintained;
            let initial = AgentConfig::new(
                AgentSettings::default(),
                Hooks::default(),
                BTreeMap::from([(alias(), entry)]),
                config(&["home"]).plans().to_vec(),
            )
            .unwrap();
            inner.save(&initial).await.unwrap();
            let events = Arc::new(InMemoryEventBus::new());
            let mut heard = events.subscribe().await;
            let watched = WatchingConfig::new(inner.clone(), inner, events);
            watched.load().await.unwrap();
            let read = initial.repositories()[&alias()].clone();
            let id = RepositoryId::parse(&"a".repeat(64)).unwrap();
            watched.record_id(&alias(), &read, &id).await.unwrap();
            assert_eq!(hints(&mut heard).await, expected, "{maintained:?}");
            assert_eq!(
                watched.load().await.unwrap().repositories()[&alias()].id,
                Some(id)
            );
            assert_eq!(
                hints(&mut heard).await,
                Vec::<Vec<Topic>>::new(),
                "the recorded ID is remembered: {maintained:?}"
            );
        }
    }

    #[tokio::test]
    async fn recording_an_id_after_a_hand_edit_still_announces_the_edit() {
        let inner = Arc::new(InMemoryConfigStore::new());
        let initial = config(&["home"]);
        inner.save(&initial).await.unwrap();
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let watched = WatchingConfig::new(inner.clone(), inner.clone(), events);
        watched.load().await.unwrap();
        // The person adds a plan by hand; the first backup records its
        // repository's ID before anything loads the file again.
        inner.save(&config(&["home", "docs"])).await.unwrap();
        let read = initial.repositories()[&alias()].clone();
        let id = RepositoryId::parse(&"a".repeat(64)).unwrap();
        watched.record_id(&alias(), &read, &id).await.unwrap();
        let told: Vec<Topic> = hints(&mut heard).await.concat();
        assert!(told.contains(&Topic::Plans), "{told:?}");
        watched.load().await.unwrap();
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());
    }

    #[tokio::test]
    async fn a_proposals_apply_announces_once_and_is_remembered() {
        let inner = Arc::new(InMemoryConfigStore::new());
        inner.save(&config(&["home"])).await.unwrap();
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let watched = WatchingConfig::new(inner.clone(), inner, events);
        watched.load().await.unwrap();
        let after = config(&["home", "docs"]);
        let draft = watched.draft(&after).await.unwrap();
        let proposal = ProposalId::from_bytes(&[3; domain::access::TOKEN_BYTES]);
        assert!(matches!(
            watched
                .save_over(&draft.revision, &after, &proposal)
                .await
                .unwrap(),
            SavedOver::Saved { .. }
        ));
        assert_eq!(
            hints(&mut heard).await,
            vec![vec![Topic::Plans, Topic::UntoldFailures]]
        );
        watched.load().await.unwrap();
        assert_eq!(
            hints(&mut heard).await,
            Vec::<Vec<Topic>>::new(),
            "the load after the apply finds nothing new"
        );
        let stale = watched
            .save_over(&draft.revision, &config(&["home"]), &proposal)
            .await
            .unwrap();
        assert_eq!(stale, SavedOver::ChangedMeanwhile);
        assert_eq!(
            hints(&mut heard).await,
            Vec::<Vec<Topic>>::new(),
            "a save over a file that changed writes nothing and says nothing"
        );
    }

    #[tokio::test]
    async fn a_save_before_a_load_compares_with_the_stored_configuration() {
        let inner = Arc::new(InMemoryConfigStore::new());
        inner.save(&config(&["home"])).await.unwrap();
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let watched = WatchingConfig::new(inner.clone(), inner, events);

        watched.save(&config(&["home"])).await.unwrap();
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());
        watched.save(&config(&["home", "docs"])).await.unwrap();
        assert_eq!(
            hints(&mut heard).await,
            vec![vec![Topic::Plans, Topic::UntoldFailures]]
        );
    }

    #[tokio::test]
    async fn a_save_names_the_topics_that_changed() {
        let inner = Arc::new(InMemoryConfigStore::new());
        inner.save(&config(&["home"])).await.unwrap();
        let events = Arc::new(InMemoryEventBus::new());
        let mut heard = events.subscribe().await;
        let watched = WatchingConfig::new(inner.clone(), inner, events);
        watched.load().await.unwrap();

        watched.save(&config(&["home"])).await.unwrap();
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());
        watched.save(&config(&["home", "docs"])).await.unwrap();
        assert_eq!(
            hints(&mut heard).await,
            vec![vec![Topic::Plans, Topic::UntoldFailures]]
        );
        watched.save(&config(&["home", "docs"])).await.unwrap();
        assert_eq!(hints(&mut heard).await, Vec::<Vec<Topic>>::new());
    }
}

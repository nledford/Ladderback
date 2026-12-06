//! The priority the agent's background work runs at (§16, decision 209),
//! read from its configuration whenever a worker or a hook starts.

use std::sync::Arc;

use domain::planning::Priority;

use crate::ports::{ConfigStore, CurrentPriority};

/// The agent's [`Priority`] as `config` holds it at each call. A
/// configuration that can't be read holds no `nice`, so its work runs in
/// the background, as the default says: the job itself reports the file.
pub fn configured(config: Arc<dyn ConfigStore>) -> CurrentPriority {
    Arc::new(move || {
        let config = Arc::clone(&config);
        Box::pin(async move {
            config
                .load()
                .await
                .map_or(Priority::Background, |config| config.agent().priority())
        })
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use async_trait::async_trait;
    use domain::planning::{AgentConfig, AgentSettings, Hooks, Nice, RepositoryConfig};
    use domain::{RepositoryAlias, RepositoryId};

    use super::*;
    use crate::fakes::InMemoryConfigStore;
    use crate::ports::{ConfigError, RecordError};

    fn with_nice(nice: Option<Nice>) -> AgentConfig {
        let agent = AgentSettings {
            nice,
            ..AgentSettings::default()
        };
        AgentConfig::new(agent, Hooks::default(), BTreeMap::new(), Vec::new()).unwrap()
    }

    #[tokio::test]
    async fn the_priority_is_the_configurations_as_it_is_at_each_start() {
        let store = Arc::new(InMemoryConfigStore::new());
        let current = configured(store.clone());
        assert_eq!(current().await, Priority::Background);
        let seven = Nice::new(7).unwrap();
        store.save(&with_nice(Some(seven))).await.unwrap();
        assert_eq!(current().await, Priority::Nice(seven));
        store.save(&with_nice(None)).await.unwrap();
        assert_eq!(current().await, Priority::Background);
    }

    /// A store whose file can't be read, nor written.
    struct Unreadable;

    fn unavailable() -> ConfigError {
        ConfigError::Unavailable {
            file: "config.toml".to_owned(),
            detail: "permission denied".to_owned(),
        }
    }

    #[async_trait]
    impl ConfigStore for Unreadable {
        async fn load(&self) -> Result<AgentConfig, ConfigError> {
            Err(unavailable())
        }

        async fn save(&self, _: &AgentConfig) -> Result<(), ConfigError> {
            Err(unavailable())
        }

        async fn record_id(
            &self,
            _: &RepositoryAlias,
            _: &RepositoryConfig,
            _: &RepositoryId,
        ) -> Result<(), RecordError> {
            Err(RecordError::Store(unavailable()))
        }
    }

    #[tokio::test]
    async fn work_runs_in_the_background_when_the_configuration_cant_be_read() {
        let current = configured(Arc::new(Unreadable));
        assert_eq!(current().await, Priority::Background);
    }
}

use std::sync::Arc;

use async_trait::async_trait;
use domain::planning::RepositoryConfig;
use domain::{AgentId, OperationId, RepositoryId, Timestamp, Uuid};

use super::*;
use crate::fakes::{FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryOperationStore};
use crate::ports::RecordError;

/// A configuration file with a mistake in it, as the store reports it.
fn mistake() -> ConfigError {
    ConfigError::SchemaMissing {
        file: "/c/config.toml".to_owned(),
    }
}

/// A configuration store whose file has a mistake in it.
struct Mistaken;

#[async_trait]
impl ConfigStore for Mistaken {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        Err(mistake())
    }

    async fn save(&self, _config: &AgentConfig) -> Result<(), ConfigError> {
        Err(mistake())
    }

    async fn record_id(
        &self,
        _alias: &RepositoryAlias,
        _read: &RepositoryConfig,
        _id: &RepositoryId,
    ) -> Result<(), RecordError> {
        Err(RecordError::Store(mistake()))
    }
}

fn use_case() -> RunMaintenance {
    RunMaintenance::new(
        Arc::new(crate::fakes::SimulatedEngine::new(Arc::new(
            FakeClock::auto_advancing(Timestamp::UNIX_EPOCH),
        ))),
        Arc::new(FakeClock::auto_advancing(Timestamp::UNIX_EPOCH)),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(FakeSecrets::default())),
        Arc::new(FakeRetention),
        Arc::new(Mistaken),
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    )
}

/// A read, a preview and a run all refuse a configuration they can't
/// use with the store's own report of it, so the route can say where
/// the mistake is (#347).
#[tokio::test]
async fn a_configuration_that_cannot_be_used_is_refused_with_the_stores_report() {
    let (use_case, op) = (use_case(), OperationId::from_uuid(Uuid::from_u128(1)));
    let alias = RepositoryAlias::parse("demo").expect("an alias");
    let expected = Some(MaintenanceError::Unavailable(Box::new(mistake())));
    assert_eq!(use_case.groups(op, &alias).await.err(), expected);
    assert_eq!(
        use_case
            .preview(op, &alias, &MaintenanceKind::Check)
            .await
            .err(),
        expected
    );
    assert_eq!(
        use_case
            .assess(op, &alias, MaintenanceKind::Check)
            .await
            .err(),
        expected
    );
}

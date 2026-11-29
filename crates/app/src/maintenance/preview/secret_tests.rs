use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use domain::planning::{
    AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{FileRead, SecretRef};
use domain::{AgentId, OperationId, RepositoryId, Timestamp, Uuid};
use futures::stream;

use super::*;
use crate::fakes::{
    FakeClock, FakeRetention, FakeSecrets, FakeSources, InMemoryConfigStore, InMemoryOperationStore,
};
use crate::ports::JobControl;

struct Gone;

#[async_trait]
impl JobControl for Gone {
    async fn stop(&mut self) {}
}

/// An engine that names the repository it is asked to identify.
struct Identifies;

#[async_trait]
impl Engine for Identifies {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        let Job::Identify(_) = job else {
            return Err(EngineError::StartTimedOut);
        };
        let id = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
        Ok(RunningJob {
            events: stream::iter([EngineEvent::Succeeded(EngineResult::Repository { id })]).boxed(),
            control: Box::new(Gone),
        })
    }
}

/// A run whose repository's password came from a file other users can
/// read carries it as a warning from its start, by the file's path and
/// mode (#386).
#[tokio::test]
async fn a_run_whose_password_file_others_can_read_carries_the_warning() {
    let path = "/home/demo/demo-password";
    let secrets = FakeSecrets::default();
    secrets.write_file(path, b"correct-horse\n", 0o644);
    let alias = RepositoryAlias::parse("demo").expect("an alias");
    let repository = RepositoryConfig {
        locations: Default::default(),
        id: None,
        settings: RepositorySettings {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretRef::File {
                path: path.to_owned(),
                read: FileRead::FirstLine,
            },
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance: Maintenance::Local,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    };
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(alias.clone(), repository)]),
        Vec::new(),
    )
    .expect("a valid configuration");
    let configs = InMemoryConfigStore::new();
    configs
        .save(&config)
        .await
        .expect("the configuration saves");
    let use_case = RunMaintenance::new(
        Arc::new(Identifies),
        Arc::new(FakeClock::auto_advancing(Timestamp::UNIX_EPOCH)),
        Arc::new(InMemoryOperationStore::new()),
        ResolveRepository::new(Arc::new(secrets)),
        Arc::new(FakeRetention),
        Arc::new(configs),
        Arc::default(),
        AgentId::from_uuid(Uuid::from_u128(1)),
        "demo-host".to_owned(),
        Arc::new(FakeSources),
    );
    let assessment = use_case
        .assess(
            OperationId::from_uuid(Uuid::from_u128(1)),
            &alias,
            MaintenanceKind::Check,
        )
        .await
        .expect("the check is assessed");
    let prepared = use_case.start(assessment).await.expect("the check starts");
    assert_eq!(
        prepared.operation().warnings(),
        [Warning {
            kind: WarningKind::SecretFileReadable,
            item: Some(path.to_owned()),
            during: "secret".to_owned(),
            detail: "0644".to_owned(),
        }]
    );
}

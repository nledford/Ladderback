use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::planning::{Maintenance, RepositoryConfig, RepositorySettings};
use domain::secrets::{SecretRef, SecretValue};
use domain::{OperationId, RepositoryAlias, RepositoryId, SignedDuration, Timestamp, Uuid};
use futures::StreamExt;
use futures::stream;

use super::{MaintenanceError, READ_TIMEOUT, list, run_read};
use crate::fakes::{FakeClock, InMemoryConfigStore};
use crate::ports::{
    Engine, EngineError, EngineEvent, EngineResult, Job, JobControl, RepositoryAccess, RunningJob,
    SavedEntry,
};
use crate::repositories::{ConfigWrites, RecordOpened};

struct Nothing;

#[async_trait]
impl JobControl for Nothing {
    async fn stop(&mut self) {}
}

/// An engine whose every job starts and then says nothing, as a
/// repository that never answers does.
struct Silent;

#[async_trait]
impl Engine for Silent {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Ok(RunningJob {
            events: stream::pending().boxed(),
            control: Box::new(Nothing),
        })
    }
}

fn access() -> RepositoryAccess {
    RepositoryAccess {
        repository: "/srv/demo/repo".to_owned(),
        repo_hot: None,
        password: SecretValue::new("demo-password"),
        options: BTreeMap::new(),
        options_hot: BTreeMap::new(),
        options_cold: BTreeMap::new(),
        secrets: Vec::new(),
        id: None,
        entry: None,
    }
}

#[tokio::test]
async fn a_read_nobody_answers_is_given_up_exactly_when_the_timeout_ends() {
    let clock = Arc::new(FakeClock::new(Timestamp::UNIX_EPOCH));
    let waiting = Arc::clone(&clock);
    let read = tokio::spawn(async move {
        run_read(
            &Silent,
            waiting.as_ref(),
            OperationId::from_uuid(Uuid::from_u128(1)),
            Job::Identify(access()),
        )
        .await
    });
    for _ in 0..200 {
        if clock.sleepers() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(clock.sleepers(), 1, "the read set a timer");
    clock.advance(READ_TIMEOUT - SignedDuration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!read.is_finished(), "a second before the timeout ends");
    clock.advance(SignedDuration::from_secs(1));
    let outcome = tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("the read ends when the timeout does")
        .expect("the read task ran");
    assert_eq!(outcome.unwrap_err(), MaintenanceError::TimedOut);
}

/// Identifies the repository it is asked to, and refuses every other
/// job, as an engine that can no longer be started does.
struct RefusesAfterIdentify;

#[async_trait]
impl Engine for RefusesAfterIdentify {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        if !matches!(job, Job::Identify(_)) {
            return Err(EngineError::Unavailable {
                detail: "no such file or directory".to_owned(),
            });
        }
        let id = RepositoryId::parse(&"a".repeat(64)).expect("a repository ID");
        Ok(RunningJob {
            events: stream::iter([
                EngineEvent::Started {
                    index_read_at: Timestamp::UNIX_EPOCH,
                    repository: Some(id.clone()),
                },
                EngineEvent::Succeeded(EngineResult::Repository { id }),
            ])
            .boxed(),
            control: Box::new(Nothing),
        })
    }
}

/// A read of a repository whose entry records no ID runs after an
/// identify (decision 81); an engine that refuses it then refuses the
/// read as it would have refused it alone.
#[tokio::test]
async fn a_read_the_engine_refuses_after_its_identify_is_refused_as_the_engine_refused_it() {
    let engine = RecordOpened::new(
        Arc::new(RefusesAfterIdentify),
        Arc::new(InMemoryConfigStore::new()),
        Arc::new(ConfigWrites::new(())),
        Arc::new(|_| {}),
    );
    let mut unrecorded = access();
    unrecorded.entry = Some(SavedEntry {
        alias: RepositoryAlias::parse("demo").expect("an alias"),
        entry: RepositoryConfig {
            locations: Default::default(),
            settings: RepositorySettings {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: SecretRef::Inline(SecretValue::new("demo-password")),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            id: None,
            maintenance: Maintenance::None,
            group_by: Default::default(),
            hooks: Default::default(),
            schedules: Default::default(),
        },
    });
    let clock = FakeClock::new(Timestamp::UNIX_EPOCH);
    let refused = list(
        &engine,
        &clock,
        OperationId::from_uuid(Uuid::from_u128(1)),
        unrecorded,
    )
    .await;
    assert_eq!(
        refused,
        Err(MaintenanceError::Engine {
            detail: "no such file or directory".to_owned(),
        })
    );
}

/// A retention whose read of the repository ran out of time is refused as a
/// read that timed out, not as an engine that couldn't run (#346).
#[test]
fn a_retention_read_that_ran_out_of_time_is_refused_as_timed_out() {
    let plan = domain::PlanId::parse("home").expect("a plan ID");
    assert_eq!(
        super::retention_failed(crate::ports::RetentionError::TimedOut, &plan),
        MaintenanceError::TimedOut
    );
}

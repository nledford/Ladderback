//! Steps for `features/execution/data_folder_backup.feature` and
//! `features/planning/plan_leaves_out.feature`: a backup run
//! through `RunOperation` with the fresh copy of the database it takes at
//! its start, over the daily copy's in-memory fake and its clock, and an
//! engine that notes how many copies had been taken when it was asked.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use app::data_folder::{CopyBeforeBackup, walks_data_folder};
use app::execution::RunOperation;
use app::fakes::{FakeSources, InMemoryDailyCopy};
use app::ports::{
    BackupJob, BackupSummary, Engine, EngineError, EngineEvent, EngineResult, Job, JobControl,
    RepositoryAccess, RunningJob,
};
use async_trait::async_trait;
use cucumber::{given, then, when};
use domain::execution::Trigger;
use domain::execution::data_folder::DataFolder;
use domain::execution::plan_tags::PlanTags;
use domain::planning::{Source, SourceFilter};
use domain::secrets::SecretValue;
use domain::{AgentId, OperationId, PlanId, RepositoryId, SignedDuration, SnapshotId, Uuid};
use futures::StreamExt;

use super::Agent;

/// The scenario's data folder and plan, how many copies had been taken
/// when the engine was asked for the backup, and whether the opened plan
/// says what its backups leave out.
#[derive(Default)]
pub struct DataFolderBackupWorld {
    folder: Option<PathBuf>,
    plan: Option<(String, Vec<String>)>,
    copies_when_begun: Arc<Mutex<Option<usize>>>,
    says_left_out: Option<bool>,
}

#[given(expr = "Ladderback's data folder is {string}")]
fn the_data_folder(agent: &mut Agent, folder: String) {
    agent.data_folder_backup.folder = Some(PathBuf::from(folder));
}

#[given(expr = "the plan {string} has the sources {string}")]
fn one_source(agent: &mut Agent, plan: String, source: String) {
    agent.data_folder_backup.plan = Some((plan, vec![source]));
}

#[given(expr = "the plan {string} has the sources {string} and {string}")]
fn two_sources(agent: &mut Agent, plan: String, first: String, second: String) {
    agent.data_folder_backup.plan = Some((plan, vec![first, second]));
}

/// The plan as its page reads it: whether its sources, as the backup
/// walks them, hold the data folder, which is when it says what every
/// backup of it leaves out.
#[when(expr = "the person opens the plan {string}")]
async fn opens_the_plan(agent: &mut Agent, plan: String) {
    let world = &mut agent.data_folder_backup;
    let (named, sources) = world.plan.clone().expect("the scenario has a plan");
    assert_eq!(named, plan, "the scenario's plan");
    let folder = world
        .folder
        .clone()
        .expect("the scenario has a data folder");
    let sources: Vec<Source> = sources
        .iter()
        .map(|source| Source::parse(source).expect("a source"))
        .collect();
    world.says_left_out =
        Some(walks_data_folder(&DataFolder::new(folder, None), &FakeSources, &sources).await);
}

#[then("the plan says its backups leave out the key files and the live database")]
fn says_what_it_leaves_out(agent: &mut Agent) {
    assert_eq!(agent.data_folder_backup.says_left_out, Some(true));
}

#[then("the plan says nothing of the key files or the live database")]
fn says_nothing_of_them(agent: &mut Agent) {
    assert_eq!(agent.data_folder_backup.says_left_out, Some(false));
}

#[when(expr = "the daemon backs up the plan {string}")]
async fn backs_up(agent: &mut Agent, plan: String) {
    let world = &agent.data_folder_backup;
    let (named, sources) = world.plan.clone().expect("the scenario has a plan");
    assert_eq!(named, plan, "the scenario's plan");
    let folder = world
        .folder
        .clone()
        .expect("the scenario has a data folder");
    let copies = agent.daily_copy.copies.clone();
    let copy = Arc::new(CopyBeforeBackup {
        folder: DataFolder::new(folder, None),
        copies: copies.clone(),
        sources: Arc::new(FakeSources),
        reports: Arc::new(|_| {}),
    });
    let engine = Arc::new(Noting {
        copies,
        when_begun: world.copies_when_begun.clone(),
    });
    let job = Job::Backup(BackupJob {
        repository: RepositoryAccess {
            repository: "/srv/demo".to_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: None,
            entry: None,
        },
        sources,
        tags: PlanTags::new(PlanId::parse(&plan).expect("a plan ID"), agent_id()),
        extra_tags: Vec::new(),
        label: None,
        host: None,
        filter: SourceFilter::default(),
        left_out: Vec::new(),
        deadline_budget: SignedDuration::from_hours(1),
        latest_deadline: None,
    });
    let id = OperationId::from_uuid(Uuid::from_u128(0x0192));
    let finished = RunOperation::new(engine, agent.clock.clone(), agent.store.clone())
        .with_database_copy(copy)
        .run(id, Trigger::Manual, job, futures::future::pending())
        .await;
    agent.finished = Some(finished);
}

#[then("the copy was taken before the backup began")]
fn taken_before_it_began(agent: &mut Agent) {
    let when_begun = *agent
        .data_folder_backup
        .copies_when_begun
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        when_begun,
        Some(1),
        "copies taken when the engine was asked"
    );
}

#[then(expr = "the operation has a {string} warning")]
fn has_a_warning(agent: &mut Agent, code: String) {
    let codes: Vec<&str> = agent
        .operation()
        .warnings()
        .iter()
        .map(|warning| warning.kind.code())
        .collect();
    assert_eq!(codes, [code.as_str()]);
}

fn agent_id() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0192))
}

/// An engine whose backup starts and succeeds, noting how many copies of
/// the database had been taken when it was asked.
struct Noting {
    copies: Arc<InMemoryDailyCopy>,
    when_begun: Arc<Mutex<Option<usize>>>,
}

#[async_trait]
impl Engine for Noting {
    async fn run(&self, _op: OperationId, job: Job) -> Result<RunningJob, EngineError> {
        assert!(matches!(job, Job::Backup(_)), "a backup");
        *self
            .when_begun
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(self.copies.taken().len());
        let at = domain::Timestamp::from_second(1_800_000_000).expect("a time");
        let events = vec![
            EngineEvent::Started {
                index_read_at: at,
                repository: None,
            },
            EngineEvent::Succeeded(EngineResult::Backup(BackupSummary {
                repository: RepositoryId::parse(&"1".repeat(64)).expect("a repository ID"),
                snapshot: SnapshotId::parse(&"2".repeat(64)).expect("a snapshot ID"),
                parent: None,
                files_new: 1,
                files_changed: 0,
                files_unmodified: 0,
                bytes_processed: Some(100),
                data_added: 10,
                data_added_packed: 5,
                error_count: 0,
            })),
        ];
        Ok(RunningJob {
            events: futures::stream::iter(events).boxed(),
            control: Box::new(Stop),
        })
    }
}

struct Stop;

#[async_trait]
impl JobControl for Stop {
    async fn stop(&mut self) {}
}

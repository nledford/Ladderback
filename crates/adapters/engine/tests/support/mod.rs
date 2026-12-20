//! Shared helpers of the engine's integration tests: scratch repositories
//! made with `rustic_core` itself, and a `WorkerEngine` on the real worker.

#![expect(dead_code, reason = "each test file uses a part of this")]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use app::ports::{
    BackupJob, BackupSummary, CheckJob, Deletion, Engine, EngineEvent, EngineResult, Job, PruneJob,
    RepositoryAccess, RunningJob,
};
use domain::execution::deadline::KeepDelete;
use domain::execution::plan_tags::{PlanTags, UserTag};
use domain::planning::SourceFilter;
use domain::secrets::SecretValue;
use domain::{AgentId, OperationId, PlanId, SignedDuration, Uuid};
use engine::WorkerEngine;
use futures::StreamExt;
use rustic_backend::BackendOptions;
use rustic_core::repofile::{IndexFile, SnapshotFile};
use rustic_core::{
    ConfigOptions, Credentials, KeyOptions, LsOptions, OpenStatus, PruneOptions,
    RepairIndexOptions, Repository, RepositoryBackends, RepositoryOptions,
};
use tempfile::TempDir;

pub const PASSWORD: &str = "correct horse battery staple";

/// A repository somewhere under a scratch directory, local or through OpenDAL,
/// in one place or in a hot half and a cold half.
#[derive(Clone)]
pub struct Location {
    /// The repository; next to a `repo_hot`, its cold half.
    pub repository: String,
    pub repo_hot: Option<String>,
    pub options: BTreeMap<String, String>,
    pub options_hot: BTreeMap<String, String>,
    pub options_cold: BTreeMap<String, String>,
}

impl Location {
    pub fn local(dir: &Path) -> Self {
        Self {
            repository: dir.to_string_lossy().into_owned(),
            repo_hot: None,
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        }
    }

    /// A hot/cold repository with both halves in local folders.
    pub fn hot_cold(cold: &Path, hot: &Path) -> Self {
        Self {
            repo_hot: Some(hot.to_string_lossy().into_owned()),
            ..Self::local(cold)
        }
    }

    /// OpenDAL's `fs` service, rooted at `dir`. With `atomic_write_dir`
    /// OpenDAL writes a file there and renames it into place; without it, it
    /// writes in place, and a kill leaves half a file under its final name.
    pub fn opendal_fs(dir: &Path, atomic_write_dir: Option<&Path>) -> Self {
        let mut options = BTreeMap::from([("root".to_owned(), dir.to_string_lossy().into_owned())]);
        if let Some(atomic) = atomic_write_dir {
            options.insert(
                "atomic_write_dir".to_owned(),
                atomic.to_string_lossy().into_owned(),
            );
        }
        Self {
            repository: "opendal:fs".to_owned(),
            options,
            ..Self::local(dir)
        }
    }

    pub fn access(&self, password: &str) -> RepositoryAccess {
        RepositoryAccess {
            repository: self.repository.clone(),
            repo_hot: self.repo_hot.clone(),
            password: SecretValue::new(password),
            options: self.options.clone(),
            options_hot: self.options_hot.clone(),
            options_cold: self.options_cold.clone(),
            secrets: Vec::new(),
            id: None,
            entry: None,
        }
    }

    fn backends(&self) -> RepositoryBackends {
        let options = BackendOptions::default()
            .repository(self.repository.clone())
            .options(self.options.clone())
            .options_hot(self.options_hot.clone())
            .options_cold(self.options_cold.clone());
        match &self.repo_hot {
            Some(hot) => options.repo_hot(hot.clone()),
            None => options,
        }
        .to_backends()
        .unwrap()
    }

    pub fn init(&self) -> Repository<OpenStatus> {
        self.init_with(&ConfigOptions::default())
    }

    pub fn init_with(&self, config: &ConfigOptions) -> Repository<OpenStatus> {
        Repository::new(
            &RepositoryOptions::default().no_cache(true),
            &self.backends(),
        )
        .unwrap()
        .init(
            &Credentials::password(PASSWORD),
            &KeyOptions::default(),
            config,
        )
        .unwrap()
    }

    pub fn open(&self) -> Repository<OpenStatus> {
        Repository::new(
            &RepositoryOptions::default().no_cache(true),
            &self.backends(),
        )
        .unwrap()
        .open(&Credentials::password(PASSWORD))
        .unwrap()
    }

    pub fn snapshots(&self) -> Vec<SnapshotFile> {
        self.open().get_all_snapshots().unwrap()
    }

    /// The name of every file and folder `snapshot` holds, at any depth, as
    /// rustic itself lists them.
    pub fn names_in(&self, snapshot: &SnapshotFile) -> Vec<String> {
        let repository = self.open().to_indexed().unwrap();
        let root = repository
            .node_from_snapshot_and_path(snapshot, "")
            .unwrap();
        repository
            .ls(&root, &LsOptions::default())
            .unwrap()
            .map(|entry| entry.unwrap().1.name().to_string_lossy().into_owned())
            .collect()
    }
}

/// Runs `f` on a thread outside the test's tokio runtime. `rustic_core`'s
/// OpenDAL backend blocks on a runtime of its own, which tokio refuses to
/// start from a thread already inside one.
pub fn off_runtime<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| s.spawn(f).join().unwrap())
}

/// A scratch directory with a local repository and a source folder in it.
pub struct Scratch {
    pub dir: TempDir,
}

impl Scratch {
    pub fn new() -> Self {
        let scratch = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(scratch.source()).unwrap();
        scratch
    }

    pub fn repo_dir(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    /// Where the hot half of a hot/cold repository is.
    pub fn hot_dir(&self) -> PathBuf {
        self.dir.path().join("hot")
    }

    pub fn source(&self) -> PathBuf {
        self.dir.path().join("source")
    }

    pub fn local(&self) -> Location {
        Location::local(&self.repo_dir())
    }

    /// A hot/cold repository: the cold half is `repo_dir`, the hot half
    /// `hot_dir`.
    pub fn hot_cold(&self) -> Location {
        Location::hot_cold(&self.repo_dir(), &self.hot_dir())
    }

    /// OpenDAL's `fs` service on the scratch repository, writing through a
    /// directory of its own so that a write is all or nothing.
    /// `LADDERBACK_KILL_IN_PLACE=1` leaves that out, to see what a kill does
    /// to a repository that is written in place.
    pub fn opendal_fs(&self) -> Location {
        let atomic = std::env::var_os("LADDERBACK_KILL_IN_PLACE")
            .is_none()
            .then(|| self.dir.path().join("atomic"));
        if let Some(atomic) = &atomic {
            fs::create_dir_all(atomic).unwrap();
        }
        Location::opendal_fs(&self.repo_dir(), atomic.as_deref())
    }
}

pub fn write_file(path: impl AsRef<Path>, contents: &[u8]) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Makes `path` look two days old: old enough to be a leftover of a worker
/// that was killed.
pub fn two_days_old(path: &Path) {
    fs::set_times(
        path,
        FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(2 * 24 * 3600)),
    )
    .unwrap();
}

/// A worker engine on this crate's own worker binary, with timings short
/// enough for tests.
pub fn engine() -> WorkerEngine {
    WorkerEngine::new(env!("CARGO_BIN_EXE_engine-worker"), Vec::<OsString>::new())
        .with_stop_grace(Duration::from_secs(5))
        .with_watchdog_interval(Duration::from_millis(50))
}

pub fn op() -> OperationId {
    OperationId::from_uuid(Uuid::from_u128(1))
}

pub fn plan_tags(plan: &str) -> PlanTags {
    PlanTags::new(
        PlanId::parse(plan).unwrap(),
        AgentId::from_uuid(Uuid::from_u128(7)),
    )
}

pub fn backup_job(location: &Location, source: &Path, plan: &str, budget: SignedDuration) -> Job {
    Job::Backup(BackupJob {
        repository: location.access(PASSWORD),
        sources: vec![source.to_string_lossy().into_owned()],
        tags: plan_tags(plan),
        extra_tags: vec![UserTag::new("extra").unwrap()],
        label: Some("home".to_owned()),
        host: None,
        filter: SourceFilter::default(),
        left_out: Vec::new(),
        deadline_budget: budget,
        latest_deadline: None,
    })
}

pub fn prune_job(location: &Location) -> Job {
    Job::Prune(PruneJob {
        repository: location.access(PASSWORD),
        keep_delete: KeepDelete::MIN,
    })
}

/// What `prune_job` would do, as a read.
pub fn prune_plan_job(location: &Location) -> Job {
    Job::PrunePlan(PruneJob {
        repository: location.access(PASSWORD),
        keep_delete: KeepDelete::MIN,
    })
}

pub fn check_job(location: &Location, read: domain::planning::DataRead) -> Job {
    Job::Check(CheckJob {
        repository: location.access(PASSWORD),
        read,
    })
}

/// Marks every pack no snapshot uses, as a prune that ran once they were
/// older than any backup's budget did. The worker's own prune leaves packs
/// that young alone (#2186), so this one is rustic's, without `keep-pack`,
/// and, like every prune, deleting nothing at once (I2).
pub fn marked_by_an_earlier_prune(location: &Location) {
    let options = PruneOptions::default()
        .instant_delete(false)
        .early_delete_index(false);
    let repository = location.open();
    let plan = off_runtime(|| repository.prune_plan(&options)).unwrap();
    off_runtime(|| repository.prune(&options, plan)).unwrap();
}

/// Makes every pack look older than any `keep-pack`: the index files go, and
/// rustic's `repair index` lists each pack again with no time, which a prune
/// takes as old enough to mark or repack. rustic stamps a pack with the
/// clock as it writes it and offers no way to write an index file with
/// another time, so this stands in for packs a day old (#2186).
pub fn packs_of_unknown_age(location: &Location, root: &Path) {
    for file in fs::read_dir(root.join("index")).unwrap() {
        fs::remove_file(file.unwrap().path()).unwrap();
    }
    let repository = location.open();
    off_runtime(|| repository.repair_index(&RepairIndexOptions::default(), false)).unwrap();
}

/// How many packs the index files mark for deletion.
pub fn packs_marked_in_index(location: &Location) -> usize {
    let repository = location.open();
    off_runtime(|| {
        repository
            .stream_files::<IndexFile>()
            .unwrap()
            .map(|file| file.unwrap().1.packs_to_delete.len())
            .sum()
    })
}

/// Runs a job to its end and returns every event, letting a prune that asks
/// delete.
pub async fn run_to_end(engine: &WorkerEngine, job: Job) -> Vec<EngineEvent> {
    run_answering(engine, job, Deletion::Permitted).await
}

/// Runs a job to its end and returns every event, answering a prune that
/// asks before it deletes with `deletion`.
pub async fn run_answering(
    engine: &WorkerEngine,
    job: Job,
    deletion: Deletion,
) -> Vec<EngineEvent> {
    let RunningJob {
        mut events,
        control,
    } = engine.run(op(), job).await.unwrap();
    let mut all = Vec::new();
    while let Some(event) = events.next().await {
        if let EngineEvent::DeletionAsked(ask) = &event {
            ask.answer(deletion);
        }
        all.push(event);
    }
    drop(control);
    all
}

pub fn succeeded(events: &[EngineEvent]) -> &EngineResult {
    match events.last() {
        Some(EngineEvent::Succeeded(result)) => result,
        other => panic!("the job did not succeed: {other:?}\nall events: {events:?}"),
    }
}

pub fn backed_up(events: &[EngineEvent]) -> &BackupSummary {
    match succeeded(events) {
        EngineResult::Backup(summary) => summary,
        other => panic!("not a backup result: {other:?}"),
    }
}

/// SplitMix64: a small seeded generator, so a failing run can be repeated.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    /// Incompressible bytes: deduplication and compression can't shrink them.
    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            bytes.extend_from_slice(&self.next().to_le_bytes());
        }
        bytes.truncate(len);
        bytes
    }
}

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use domain::browse::{DisplayName, FolderPage, FolderPath};
use domain::execution::deadline::KeepDelete;
use domain::execution::logged_entry::{LoggedEntry, RestoredTo};
use domain::execution::plan_tags::{PlanTags, UserTag};
use domain::execution::{FailureReason, OperationKind, Target, Warning};
use domain::find::{NamePattern, SearchAnswer, SearchCaps};
use domain::planning::{
    AgentConfig, DataRead, Hostname, RepositoryConfig, SourceFilter, masked_options,
};
use domain::secrets::{REDACTED, Redactor, RepositorySecrets, SecretValue};
use domain::{
    Offset, OperationId, PlanId, RepositoryAlias, RepositoryId, SignedDuration, SnapshotId,
    Timestamp,
};
use futures::channel::oneshot;
use futures::stream::BoxStream;

/// Runs operations against a repository and reports what happens as a stream
/// of [`EngineEvent`]s.
///
/// Contract (checked by `contract::engine`):
/// - An accepted job's stream starts with exactly one [`EngineEvent::Started`]
///   and ends with exactly one [`EngineEvent::Succeeded`] or
///   [`EngineEvent::Failed`], after which it yields nothing. An engine that
///   fails before it starts yields only the `Failed` event.
/// - A job with a deadline ([`Job::deadline_budget`]) that is still running
///   at it starts no snapshot write and ends with
///   `Failed(FailureReason::DeadlinePassed)`. A backup that was archiving may
///   still be saving the index of what it wrote after that event, or
///   finishing a snapshot write it began before the deadline, until it ends
///   or [`JobControl::stop`] ends it.
/// - [`JobControl::stop`] stops the job: once it returns, the stream never
///   yields `Succeeded`, and it ends.
/// - Dropping the [`RunningJob`] stops the job at once, without a grace period.
#[async_trait]
pub trait Engine: Send + Sync {
    async fn run(&self, op: OperationId, job: Job) -> Result<RunningJob, EngineError>;
}

/// An accepted job: what it reports, and how to stop it.
pub struct RunningJob {
    pub events: BoxStream<'static, EngineEvent>,
    pub control: Box<dyn JobControl>,
}

/// Stops a running job.
#[async_trait]
pub trait JobControl: Send {
    /// Asks the job to stop, waits up to the engine's grace period, then
    /// forces it (for a worker process: SIGTERM, then SIGKILL). Returns once
    /// the job has stopped. Calling it after the job ended does nothing.
    ///
    /// A job whose engine is still starting it, as one an identify precedes
    /// (§16, decision 81), is stopped without waiting for the start: nothing
    /// more of it is passed on, and the started job is stopped when its
    /// events are next read, or killed when they are dropped.
    async fn stop(&mut self);
}

/// The engine couldn't start the operation at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The engine couldn't be started, or refused the job. `detail` is the
    /// platform's own message.
    Unavailable { detail: String },
    /// The engine started but didn't take its job in time: writing it to the
    /// worker stayed blocked, as it does for a spec larger than the pipe's
    /// buffer when the worker doesn't read. A worker that took its job and
    /// then sent nothing is not this error: `run` doesn't wait for it, and
    /// its events fail with `FailureReason::EngineStartTimedOut` instead.
    StartTimedOut,
    /// The engine refused the job before starting it: the job's secrets,
    /// with whatever else the engine masks in what it shows (the proxy
    /// credentials of its environment), come to more than `limit` bytes,
    /// more than it masks (I4, §10.2). `field` names where they passed it,
    /// such as `HTTPS_PROXY`, and is `None` when the job's own secrets did.
    SecretsTooLargeToMask { field: Option<String>, limit: usize },
}

/// What an operation the engine never started failed with.
impl From<EngineError> for FailureReason {
    fn from(error: EngineError) -> Self {
        match error {
            EngineError::Unavailable { detail } => Self::EngineUnavailable { detail },
            EngineError::StartTimedOut => Self::EngineStartTimedOut,
            EngineError::SecretsTooLargeToMask { field, limit } => {
                Self::SecretsTooLargeToMask { field, limit }
            }
        }
    }
}

/// The engine's refusal a job's failure stands for, for a caller that
/// answers a refusal otherwise than a failure. A job the engine is asked to
/// start after its run began, as a job that runs after an identify does
/// (decision 81), can't be refused through [`Engine::run`]'s error: its
/// refusal ends its events as the reason [`From`] gives, and this gives the
/// refusal back. Only the reasons nothing but a refusal gives are given
/// back: `EngineStartTimedOut` is also what a worker that took its job and
/// then sent nothing fails with, so it stays a failure.
impl TryFrom<FailureReason> for EngineError {
    type Error = FailureReason;

    fn try_from(reason: FailureReason) -> Result<Self, FailureReason> {
        match reason {
            FailureReason::EngineUnavailable { detail } => Ok(Self::Unavailable { detail }),
            FailureReason::SecretsTooLargeToMask { field, limit } => {
                Ok(Self::SecretsTooLargeToMask { field, limit })
            }
            reason => Err(reason),
        }
    }
}

/// What an operation should do.
#[expect(
    clippy::large_enum_variant,
    reason = "one job per operation, built once and moved to the engine: boxing the backup would only add an allocation"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Touches no repository. Exercises the engine boundary (worker process,
    /// event protocol, crash handling) in tests and diagnostics.
    Fake(FakeJob),
    /// Opens a repository and reports its ID.
    Identify(RepositoryAccess),
    /// Tries one location of a repository reached at several (decision 80):
    /// opens it with no cache and writes nothing, and answers with what it
    /// found there. A read, never written to the operation log; the daemon
    /// kills it at its bound.
    Probe(RepositoryAccess),
    /// Initializes a repository at the location, with default key options,
    /// and reports its ID. It refuses when a repository already exists
    /// there, and never overwrites one.
    Init(RepositoryAccess),
    Backup(BackupJob),
    Forget(ForgetJob),
    /// Rewrites the named snapshots with the tags given, as new snapshot
    /// files over the same trees, and removes the originals (§7.3).
    Rewrite(RewriteJob),
    Prune(PruneJob),
    /// What a [`Prune`](Self::Prune) of the same repository would do, worked
    /// out and not done: a read, so it takes no I7 slot and is never written
    /// to the operation log (§9). It is what a person reviews before a prune
    /// starts.
    PrunePlan(PruneJob),
    Check(CheckJob),
    /// Lists the repository's snapshots, newest first. A read, not an
    /// operation: it takes no I7 slot and is never written to the operation
    /// log (§9).
    Ls(RepositoryAccess),
    /// Reads one page of one folder of a snapshot (§16, decision 102). A
    /// read, like [`Ls`](Self::Ls): no I7 slot, no operation log row.
    Browse(BrowseJob),
    /// Finds entries by name across the repository's snapshots (§16,
    /// decision 132). A read, like [`Browse`](Self::Browse).
    Find(FindJob),
    /// Reads the repository's stats: its snapshots, then every index file
    /// (§16, decision 104). A read, not an operation: it takes no I7 slot and
    /// is never written to the operation log.
    Stats(RepositoryAccess),
    /// Restores one entry of a snapshot into a new folder or in place
    /// (§10.4): an operation, with the deadline a backup of its repository
    /// has, that only reads the repository, so it takes no I7 slot.
    Restore(RestoreJob),
    /// What a [`Restore`](Self::Restore) in place would do, worked out and
    /// not done: rustic's dry run, which writes nothing. A read, never
    /// written to the operation log; what a person reviews before an
    /// in-place restore starts.
    RestorePlan(RestoreJob),
    /// Hands one entry of a snapshot over a piece at a time, for a download
    /// (§10.4): a file as itself, a folder as one archive. A read with a
    /// backup's deadline: no I7 slot, never queued; the download use case
    /// records it in the operation log itself.
    Dump(DumpJob),
}

impl Job {
    /// How long the job may run after it starts reading the index; `None`
    /// when it has no deadline. See `domain::execution::deadline`.
    pub fn deadline_budget(&self) -> Option<SignedDuration> {
        match self {
            Self::Fake(job) => job.deadline_budget,
            Self::Backup(job) => Some(job.deadline_budget),
            Self::Restore(job) => Some(job.deadline_budget),
            Self::Dump(job) => Some(job.deadline_budget),
            Self::Forget(_)
            | Self::Rewrite(_)
            | Self::Identify(_)
            | Self::Probe(_)
            | Self::Init(_)
            | Self::Prune(_)
            | Self::PrunePlan(_)
            | Self::Check(_)
            | Self::Ls(_)
            | Self::Browse(_)
            | Self::Find(_)
            | Self::Stats(_)
            | Self::RestorePlan(_) => None,
        }
    }

    /// The kind of operation this job makes.
    pub fn kind(&self) -> OperationKind {
        match self {
            Self::Fake(_) => OperationKind::Fake,
            // A probe is never recorded: it is part of the job it chooses for.
            Self::Identify(_) | Self::Probe(_) => OperationKind::Identify,
            Self::Init(_) => OperationKind::Init,
            Self::Backup(_) => OperationKind::Backup,
            Self::Forget(_) => OperationKind::Forget,
            Self::Rewrite(_) => OperationKind::Adopt,
            // A plan is never recorded; it names the kind it plans.
            Self::Prune(_) | Self::PrunePlan(_) => OperationKind::Prune,
            Self::Check(_) => OperationKind::Check,
            // A browse and a search are an `ls` of trees (§4.1); a stats
            // read is never recorded either: it reads as a listing.
            Self::Ls(_) | Self::Browse(_) | Self::Find(_) | Self::Stats(_) => OperationKind::Ls,
            // A dry run is never recorded; it names the kind it plans.
            Self::Restore(_) | Self::RestorePlan(_) => OperationKind::Restore,
            Self::Dump(_) => OperationKind::Download,
        }
    }

    /// The repository the job opens: every job's but a fake one's.
    pub fn access(&self) -> Option<&RepositoryAccess> {
        match self {
            Self::Fake(_) => None,
            Self::Identify(access)
            | Self::Probe(access)
            | Self::Init(access)
            | Self::Ls(access)
            | Self::Stats(access) => Some(access),
            Self::Backup(job) => Some(&job.repository),
            Self::Forget(job) => Some(&job.repository),
            Self::Rewrite(job) => Some(&job.repository),
            Self::Prune(job) | Self::PrunePlan(job) => Some(&job.repository),
            Self::Check(job) => Some(&job.repository),
            Self::Browse(job) => Some(&job.repository),
            Self::Find(job) => Some(&job.repository),
            Self::Dump(job) => Some(&job.repository),
            Self::Restore(job) | Self::RestorePlan(job) => Some(&job.repository),
        }
    }

    /// [`Self::access`], to name the ID an identify found.
    pub(crate) fn access_mut(&mut self) -> Option<&mut RepositoryAccess> {
        match self {
            Self::Fake(_) => None,
            Self::Identify(access)
            | Self::Probe(access)
            | Self::Init(access)
            | Self::Ls(access)
            | Self::Stats(access) => Some(access),
            Self::Backup(job) => Some(&mut job.repository),
            Self::Forget(job) => Some(&mut job.repository),
            Self::Rewrite(job) => Some(&mut job.repository),
            Self::Prune(job) | Self::PrunePlan(job) => Some(&mut job.repository),
            Self::Check(job) => Some(&mut job.repository),
            Self::Browse(job) => Some(&mut job.repository),
            Self::Find(job) => Some(&mut job.repository),
            Self::Dump(job) => Some(&mut job.repository),
            Self::Restore(job) | Self::RestorePlan(job) => Some(&mut job.repository),
        }
    }

    /// The alias of the repository the job reads, as the operation log keeps
    /// it from the queued row on, so the Operations page names the run by it
    /// and a later rename leaves the row as it was (§16, decision 52, #893):
    /// a restore's and a backup's, made from a configuration entry. A
    /// backup's row is still named by its plan; its alias lets an entry that
    /// records no repository ID find what the backup noticed (#2232). `None`
    /// for every other job: a maintenance run and a download write their
    /// own, and a dry run is never logged.
    pub fn logged_alias(&self) -> Option<RepositoryAlias> {
        match self {
            Self::Backup(job) => job
                .repository
                .entry
                .as_ref()
                .map(|saved| saved.alias.clone()),
            Self::Restore(job) => job
                .repository
                .entry
                .as_ref()
                .map(|saved| saved.alias.clone()),
            _ => None,
        }
    }

    /// What the job works on: a backup's plan, and the repository of any job
    /// that opens one whose ID is already known.
    pub fn target(&self) -> Target {
        let plan = match self {
            Self::Backup(job) => Some(job.tags.plan().clone()),
            Self::Rewrite(job) => Some(job.tags.plan().clone()),
            _ => None,
        };
        Target {
            plan,
            repository: self.access().and_then(|access| access.id.clone()),
        }
    }

    /// The entry of a snapshot the job reads, as the operation log names it,
    /// masked with the repository's own secrets (I4, #847): a restore's and
    /// a download's. `None` for every other job, a dry run included, which
    /// the log never keeps.
    pub fn entry(&self) -> Option<LoggedEntry> {
        match self {
            Self::Restore(job) => Some(LoggedEntry::of(&job.entry, &job.repository.redactor())),
            Self::Dump(job) => Some(LoggedEntry::of(&job.entry, &job.repository.redactor())),
            _ => None,
        }
    }

    /// Where a restore writes, as the operation log names it (#813): over
    /// the entry's own path, or into its new folder, masked with the
    /// repository's own secrets as the entry is (I4). `None` for every other
    /// job.
    pub fn restored_to(&self) -> Option<RestoredTo> {
        match self {
            Self::Restore(job) => Some(match &job.target {
                RestoreTarget::NewFolder(path) => {
                    RestoredTo::folder(path, &job.repository.redactor())
                }
                RestoreTarget::InPlace => RestoredTo::InPlace,
            }),
            _ => None,
        }
    }
}

/// How to reach and open one repository.
#[derive(Clone, PartialEq, Eq)]
pub struct RepositoryAccess {
    /// rustic's `repository` string: a path, `rest:…`, `opendal:…`, `rclone:…`.
    /// Next to a `repo_hot`, it is the cold half.
    pub repository: String,
    /// rustic's `repo-hot`: the hot half of a hot/cold repository. `None` for
    /// a repository that is all in `repository`.
    pub repo_hot: Option<String>,
    pub password: SecretValue,
    /// Backend options, as rustic's `[repository.options]`: both halves get
    /// them.
    pub options: BTreeMap<String, String>,
    /// rustic's `options-hot`: the options of the hot half only. They apply
    /// to nothing without a `repo_hot`.
    pub options_hot: BTreeMap<String, String>,
    /// rustic's `options-cold`: the options of the cold half only.
    pub options_cold: BTreeMap<String, String>,
    /// What the `${…}` references in the repository's settings resolved to.
    /// They may sit anywhere in `repository`, `repo_hot` and the three sets
    /// of options, whatever the option's name, so the engine hides every one
    /// of them wherever it reports text (I4, technical design §10.2). The
    /// password isn't listed: it has a field of its own.
    pub secrets: Vec<SecretValue>,
    /// The repository's ID when already known; the engine uses it to give
    /// each worker its own cache dir. `None` before the first `Identify`.
    pub id: Option<RepositoryId>,
    /// The configuration entry the job was made from, when it was made from
    /// one, as the job read it. The engine doesn't use it: the daemon
    /// records in it the ID of the repository the job opened, when the entry
    /// records none (§6.1, decision 57). `None` for a repository a request
    /// gave, which no entry holds yet.
    pub entry: Option<SavedEntry>,
}

/// A repository's entry in the configuration, under its alias, as a job read
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedEntry {
    pub alias: RepositoryAlias,
    pub entry: RepositoryConfig,
}

impl RepositoryAccess {
    /// Everything of this repository that is a secret or can hold one, in the
    /// one form a [`Redactor`] is built from. A caller with more to hide than
    /// the repository holds, such as the proxy credentials of the daemon's
    /// environment, replaces `resolved` with the longer list.
    pub fn known_secrets(&self) -> RepositorySecrets<'_> {
        RepositorySecrets {
            repository: &self.repository,
            repo_hot: self.repo_hot.as_deref(),
            password: &self.password,
            options: &self.options,
            options_hot: &self.options_hot,
            options_cold: &self.options_cold,
            resolved: &self.secrets,
        }
    }

    /// What hides this repository's secrets wherever text about it is shown.
    pub fn redactor(&self) -> Redactor {
        Redactor::for_repository(self.known_secrets())
    }

    /// What hides, in the output of the hooks of a run that opens this
    /// repository, every secret one of them can print (I4, security.md
    /// §10.2): this repository's secrets as the run resolved them, every
    /// secret `config` holds as written, which a hook can read from the
    /// configuration file, and the `environment` secrets the hook runner
    /// gives every hook.
    pub fn hooks_redactor(&self, config: &AgentConfig, environment: &[SecretValue]) -> Redactor {
        let mut secrets = self.known_secrets().values();
        secrets.extend(config.written_secrets());
        secrets.extend_from_slice(environment);
        Redactor::new(&secrets)
    }
}

/// Everything that can hold a secret is masked (I4): the password, the
/// password in the URL of either half, the passwords in URLs that options
/// hold, every option's value, and what the references resolved to. The rest
/// of the URLs and the options' names stay, for diagnosing.
impl std::fmt::Debug for RepositoryAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redactor = self.redactor();
        let repository = redactor.redact(&self.repository);
        let repo_hot = self.repo_hot.as_deref().map(|hot| redactor.redact(hot));
        let secrets: Vec<&str> = self.secrets.iter().map(|_| REDACTED).collect();
        f.debug_struct("RepositoryAccess")
            .field("repository", &repository)
            .field("repo_hot", &repo_hot)
            .field("password", &self.password)
            .field("options", &masked_options(&self.options))
            .field("options_hot", &masked_options(&self.options_hot))
            .field("options_cold", &masked_options(&self.options_cold))
            .field("secrets", &secrets)
            .field("id", &self.id)
            .field("entry", &self.entry.as_ref().map(|saved| &saved.alias))
            .finish()
    }
}

/// Back up `sources` as a snapshot of the plan named by `tags`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupJob {
    pub repository: RepositoryAccess,
    pub sources: Vec<String>,
    /// Added to the snapshot, and used to choose its parent
    /// ([`PlanTags::parent`]).
    pub tags: PlanTags,
    /// The user's own tags, added next to the plan tags. None uses the
    /// reserved `ladderback-` prefix.
    pub extra_tags: Vec<UserTag>,
    pub label: Option<String>,
    /// The snapshot host the snapshot records ([`Plan::snapshot_host`]).
    /// `None` leaves the name to the engine: the machine's own.
    ///
    /// [`Plan::snapshot_host`]: domain::planning::Plan::snapshot_host
    pub host: Option<Hostname>,
    /// What the backup leaves out of `sources`: the plan's source filter.
    pub filter: SourceFilter,
    /// Globs of files no backup takes (§16, decisions 120 and 122): iglobs
    /// matched after every glob of `filter`, its glob files' lines
    /// included, so none of the plan's own brings one back.
    pub left_out: Vec<String>,
    /// See [`Job::deadline_budget`].
    pub deadline_budget: SignedDuration,
    /// The latest the backup's deadline comes, whatever its index read: the
    /// end of the lease its budget counts on plus rustic's budget, which the
    /// worker's watchdog enforces too (I3; decision 257). None without one.
    pub latest_deadline: Option<Timestamp>,
}

/// Prune unreferenced data. Packs are only marked, and deleted by a later
/// prune once marked for at least `keep_delete`: never instantly (I2), and
/// never sooner than rustic's default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneJob {
    pub repository: RepositoryAccess,
    pub keep_delete: KeepDelete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckJob {
    pub repository: RepositoryAccess,
    /// What it reads of the data beyond the structure (decision 184).
    pub read: DataRead,
}

/// The most snapshot IDs one `Forget` or `Rewrite` job may name. A job's
/// spec travels to the worker as one message under a cap of 1 MiB, and an ID
/// takes about 70 bytes of it, so a run that must name more is split into
/// several jobs of at most this many. An engine refuses a job that names
/// more.
pub const MAX_JOB_IDS: usize = 5_000;

/// Remove exactly `ids` from the repository: the snapshots a forget run's
/// selection named (I6 — the selection is the owner's own decision, made
/// before the job runs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgetJob {
    pub repository: RepositoryAccess,
    /// The snapshots to remove, each of them one the selection named.
    pub ids: Vec<SnapshotId>,
}

/// What an adoption rewrites: the group's snapshots, each becoming a new
/// snapshot file with the plan's tags over the same tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteJob {
    pub repository: RepositoryAccess,
    /// The snapshots to rewrite, each of them one the selection named.
    pub ids: Vec<SnapshotId>,
    /// `ladderback-plan:<id>` and `ladderback-machine:<id>`: what the rewritten
    /// snapshots carry instead of the `ladderback-*` tags they had.
    pub tags: PlanTags,
}

/// One page of one folder of a snapshot, from position `from` of the
/// folder's entries, at most `most` of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowseJob {
    pub repository: RepositoryAccess,
    pub snapshot: SnapshotId,
    pub folder: FolderPath,
    pub from: u64,
    /// From 1 to [`domain::browse::PAGE_ENTRIES`].
    pub most: u64,
}

/// A search of the repository's snapshots for entries whose names match
/// `pattern`: the newest snapshots, of `plan` when it names one, within
/// `caps`, and for at most [`domain::find::SEARCH_SECONDS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindJob {
    pub repository: RepositoryAccess,
    pub pattern: NamePattern,
    pub plan: Option<PlanId>,
    pub caps: SearchCaps,
}

/// One entry of a snapshot to restore, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreJob {
    pub repository: RepositoryAccess,
    pub snapshot: SnapshotId,
    /// The entry, by its keys from the snapshot's top; the top itself names
    /// none and restores the whole snapshot.
    pub entry: FolderPath,
    pub target: RestoreTarget,
    /// How long the restore may run after it starts reading the index: a
    /// backup's budget in the same repository (I3's reason: a prune may
    /// delete the packs it reads once `keep-delete` has passed).
    pub deadline_budget: SignedDuration,
}

/// Where a restore writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreTarget {
    /// The folder at this absolute path, which the engine makes, with the
    /// folders above it it needs, and refuses when it is already there: so
    /// no file that was there is touched.
    NewFolder(String),
    /// The entry's original path. It adds and overwrites, and never
    /// deletes a file the snapshot doesn't hold.
    InPlace,
}

/// One entry of a snapshot to hand over for a download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpJob {
    pub repository: RepositoryAccess,
    pub snapshot: SnapshotId,
    /// The entry, by its keys from the snapshot's top; the top itself names
    /// none and hands over the whole snapshot.
    pub entry: FolderPath,
    /// The archive a folder is handed over as; a file is handed over as
    /// itself whatever it says.
    pub format: domain::restore::download::ArchiveFormat,
    /// A backup's budget in the same repository, as a restore's: a prune
    /// may delete the packs it reads once `keep-delete` has passed (I3).
    pub deadline_budget: SignedDuration,
}

/// What a dump found at its entry, told before its first piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpHeader {
    /// A file as itself, or a folder as an archive.
    pub shape: domain::restore::download::DownloadShape,
    /// The entry's shown name (decision 102); none for the snapshot's top.
    pub name: Option<DisplayName>,
    /// The host the snapshot records, which names the top's archive.
    pub host: String,
}

/// How a dump ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpAnswer {
    /// Every piece was handed over: this many bytes in all.
    Done { bytes: u64 },
    /// The repository holds no snapshot by that ID.
    SnapshotUnknown,
    /// The snapshot holds no entry at that path.
    EntryUnknown,
}

/// A scripted job: count `steps`, waiting `step_delay` before each, report
/// `warnings` right after starting, then end as `end` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeJob {
    pub steps: u32,
    pub step_delay: Duration,
    pub warnings: Vec<Warning>,
    pub end: FakeEnd,
    /// Gives the fake job a deadline, counted from its start, so deadline
    /// handling can be tested without a repository.
    pub deadline_budget: Option<SignedDuration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeEnd {
    /// Report a result after the last step.
    Succeed,
    /// Report a failure with this detail after the last step.
    Fail { detail: String },
    /// Stop without reporting anything once `after_steps` steps are done,
    /// as a crashed engine would. The worker exits with `exit_code`; a
    /// process exit status is one byte, so the type keeps fakes honest.
    Exit { after_steps: u32, exit_code: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    /// The job is running. `index_read_at` is taken just before it starts
    /// reading the repository index (a fake job: when it starts); a deadline
    /// counts from it.
    Started {
        index_read_at: Timestamp,
        /// The ID of the repository the job opened. `None` for a job that
        /// opens none: a fake job, and an initialization, which reports the
        /// new repository's ID in its result.
        repository: Option<RepositoryId>,
    },
    Progress(ProgressEvent),
    Warning(Warning),
    /// What a [`Job::Ls`] found in the repository's `locks/` (#2173), told
    /// once before it reads the snapshots and once after, before its result
    /// or its failure. A listing that succeeds having told none couldn't look.
    Locks(domain::repository_activity::LockCheck),
    Succeeded(EngineResult),
    Failed(FailureReason),
    /// Which location of a repository reached at several the job opens, and
    /// why each earlier one was skipped (decision 80): the choice made when
    /// the job started, before any of the job's own events.
    Located(domain::execution::locations::LocationsRecord),
    /// What a dump found at its entry, before its first [`Self::Piece`].
    Dumping(DumpHeader),
    /// The next piece of a dump, at most `PIECE_BYTES` long: the entry's
    /// own bytes, never text to mask.
    Piece(Vec<u8>),
    /// A prune has come to its first delete, past its plan and any repack,
    /// and asks whether it may (§7.3; §16, decision 161). It deletes only
    /// once [`DeletionAsk::answer`] says [`Deletion::Permitted`]; a
    /// question dropped unanswered refuses.
    DeletionAsked(DeletionAsk),
}

/// Whether a prune that asked may delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deletion {
    /// The prune goes on with the plan it worked out.
    Permitted,
    /// The prune deletes nothing and fails with
    /// `FailureReason::LeaseLapsed`.
    Refused,
}

/// A prune's question before it deletes, which whoever plays the job's
/// events answers once. Copies share the one answer: the first given
/// counts. Dropped unanswered, every copy of it, it answers
/// [`Deletion::Refused`], so an event consumer that doesn't know the
/// question never lets a prune delete.
#[derive(Clone, Debug)]
pub struct DeletionAsk(Arc<Mutex<Option<oneshot::Sender<Deletion>>>>);

impl DeletionAsk {
    /// A question, and the answer it gets, for the engine to wait on.
    pub fn new() -> (Self, DeletionAnswer) {
        let (sender, receiver) = oneshot::channel();
        (
            Self(Arc::new(Mutex::new(Some(sender)))),
            DeletionAnswer(receiver),
        )
    }

    /// Answers the question; an answer after the first changes nothing.
    pub fn answer(&self, deletion: Deletion) {
        // The lock only guards a take: one a panic interrupted left the
        // sender as it was.
        let sender = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sender) = sender {
            // An engine that stopped waiting has nothing left to delete.
            let _ = sender.send(deletion);
        }
    }
}

/// Copies of one question are equal; two questions never are.
impl PartialEq for DeletionAsk {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DeletionAsk {}

/// The answer a [`DeletionAsk`] gets: [`Deletion::Refused`] when it is
/// dropped unanswered.
pub struct DeletionAnswer(oneshot::Receiver<Deletion>);

impl Future for DeletionAnswer {
    type Output = Deletion;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Deletion> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|answered| answered.unwrap_or(Deletion::Refused))
    }
}

#[cfg(test)]
mod deletion_tests {
    use futures::FutureExt;

    use super::{Deletion, DeletionAsk};

    /// A question no one answers refuses, so an event consumer that drops
    /// it never lets a prune delete (decision 161).
    #[test]
    fn a_question_dropped_unanswered_refuses() {
        let (ask, answer) = DeletionAsk::new();
        let copy = ask.clone();
        drop(ask);
        drop(copy);
        assert_eq!(answer.now_or_never(), Some(Deletion::Refused));
    }

    /// Copies share the one answer: the first given counts.
    #[test]
    fn the_first_answer_counts() {
        let (ask, answer) = DeletionAsk::new();
        let copy = ask.clone();
        assert_eq!(copy, ask);
        copy.answer(Deletion::Permitted);
        ask.answer(Deletion::Refused);
        assert_eq!(answer.now_or_never(), Some(Deletion::Permitted));
    }

    /// Copies of one question are equal; two questions never are, so a
    /// consumer can't take one prune's question for another's.
    #[test]
    fn two_questions_are_never_equal() {
        let (one, _) = DeletionAsk::new();
        let (other, _) = DeletionAsk::new();
        assert_ne!(one, other);
        assert_eq!(one.clone(), one);
    }
}

/// One progress bar's change; `key` tells concurrent bars apart. A bar names
/// the step of the operation it measures, when the engine knows it: the
/// engine's own text for it stays in the engine adapter (§4.4; §16,
/// decision 82).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressEvent {
    Begin {
        key: u32,
        kind: ProgressKind,
        step: Option<OperationStep>,
    },
    /// The bar measures another step, or one the adapter doesn't know.
    Title {
        key: u32,
        step: Option<OperationStep>,
    },
    Length {
        key: u32,
        len: u64,
    },
    Advance {
        key: u32,
        by: u64,
    },
    Finish {
        key: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressKind {
    Spinner,
    Counter,
    Bytes,
}

/// A step of a running operation (§3.1): what the engine is doing now, as
/// one of the stages it names. A stage it names in words the engine adapter
/// doesn't know is no step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationStep {
    /// Reading the repository's index.
    ReadingIndex,
    /// Reading the repository's snapshots.
    GettingSnapshots,
    /// Reading the source and writing what is new.
    BackingUp,
    /// Listing the packs in the repository.
    ListingPacks,
    /// Comparing the agent's cache of the repository with it.
    CheckingCache,
    /// Comparing the hot repository with the repository.
    CheckingHotRepository,
    /// Checking what each snapshot holds.
    CheckingTrees,
    /// Reading every pack's data to check it.
    ReadingPackData,
    /// Finding the data the snapshots use.
    FindingUsedData,
    /// Marking packs no index lists for deletion.
    MarkingUnusedPacks,
    /// Rewriting packs that hold unused data.
    Repacking,
    /// Writing the index anew.
    RebuildingIndex,
    /// Deleting packs and index files no longer needed.
    DeletingUnusedData,
    /// Deleting snapshots.
    DeletingSnapshots,
    /// Writing snapshots.
    SavingSnapshots,
}

/// What a successful operation produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineResult {
    Fake {
        steps_completed: u32,
    },
    Repository {
        id: RepositoryId,
    },
    Backup(BackupSummary),
    Prune(PruneSummary),
    /// What a [`Job::PrunePlan`] found.
    PrunePlan(PrunePlanSummary),
    Check(CheckSummary),
    Forget(ForgetSummary),
    /// What an adoption produced: the new snapshots, in the order of the
    /// originals the job was given.
    Rewrite(RewriteSummary),
    /// A repository's snapshots, newest first.
    Snapshots(Vec<SnapshotSummary>),
    /// What a [`Job::Probe`] found at its location.
    Probed(ProbeAnswer),
    /// What a [`Job::Browse`] found.
    Folder(FolderAnswer),
    /// What a [`Job::Find`] found.
    Found(SearchAnswer),
    /// What a [`Job::Stats`] read.
    Stats(domain::maintenance::RepositoryStats),
    /// What a [`Job::Restore`] wrote.
    Restore(RestoreSummary),
    /// What a [`Job::RestorePlan`] found.
    RestorePlan(RestorePlanSummary),
    /// How a [`Job::Dump`] ended.
    Dump(DumpAnswer),
}

/// What a restore did, counted as rustic counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestoreSummary {
    /// Files it wrote, new or overwritten.
    pub files_restored: u64,
    /// Files already as the snapshot holds them, left as they were.
    pub files_unchanged: u64,
    /// Folders it made.
    pub folders_restored: u64,
    /// Bytes it wrote.
    pub bytes_restored: u64,
}

/// What a restore in place would do, from rustic's dry run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestorePlanSummary {
    /// Files it would add, where nothing is.
    pub files_added: u64,
    /// Files it would overwrite, which differ from the snapshot's.
    pub files_overwritten: u64,
    /// Files already as the snapshot holds them.
    pub files_unchanged: u64,
    /// Entries the destination holds and the snapshot doesn't: they stay. A
    /// folder of them counts once, as rustic counts it.
    pub files_kept: u64,
    /// Bytes it would write.
    pub bytes_to_write: u64,
}

/// What a browse of a snapshot's folder found: the page, or that what it
/// names isn't there. Neither absence is the engine failing: the repository
/// opened and answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderAnswer {
    Page(FolderPage),
    /// The repository holds no snapshot by that ID: it was forgotten, or
    /// never there.
    SnapshotUnknown,
    /// The snapshot holds no folder at that path.
    FolderUnknown,
}

/// What a probe found at a location that answered. A location that didn't
/// answer by the bound, refused the connection or has no route ends its
/// probe without one: it is silent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeAnswer {
    /// A repository the password opens, with this ID.
    Holds(RepositoryId),
    /// The location refused the credentials (an HTTP 401 or 403, a failed
    /// SSH login).
    Refused,
    /// The location answers, and no repository's `config` is there.
    NotARepository,
    /// A repository is there, and the password opens nothing in it.
    PasswordNotAccepted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupSummary {
    pub repository: RepositoryId,
    pub snapshot: SnapshotId,
    pub parent: Option<SnapshotId>,
    pub files_new: u64,
    pub files_changed: u64,
    pub files_unmodified: u64,
    /// Bytes of the source the backup went through, changed or not. `None`
    /// in a result an earlier build logged, which didn't keep it.
    pub bytes_processed: Option<u64>,
    /// Bytes of new data before and after compression and packing.
    pub data_added: u64,
    pub data_added_packed: u64,
    /// Items that couldn't be backed up; each was also reported as a warning.
    pub error_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneSummary {
    pub repository: RepositoryId,
    /// Packs newly marked for deletion by a later prune.
    pub packs_marked: u64,
    /// Packs marked by an earlier prune, now deleted.
    pub packs_deleted: u64,
    /// Marked packs that a newer snapshot uses again, now marked for recovery,
    /// or brought back once marked for recovery for `keep_delete`.
    pub packs_recovered: u64,
}

/// What a prune would do, from the engine's own plan: the figures of a run
/// that was not made. They are estimates, since the plan is worked out again
/// when a prune runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrunePlanSummary {
    pub repository: RepositoryId,
    /// Packs a prune would newly mark for deletion: unused ones and ones to
    /// repack.
    pub packs_marked: u64,
    /// Packs marked by an earlier prune that this one would delete.
    pub packs_deleted: u64,
    /// Marked packs a newer snapshot uses again, which this one would mark for
    /// recovery, or bring back once marked for recovery for `keep_delete`.
    pub packs_recovered: u64,
    /// The bytes of the packs this prune would delete.
    pub bytes_deleted: u64,
}

/// A check that ran to the end succeeds even when it found problems; they
/// are counted here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckSummary {
    pub repository: RepositoryId,
    pub errors: u64,
    pub warnings: u64,
    /// What it read of the data beyond the structure (decision 184).
    pub read: DataRead,
    /// What it found of the data snapshots use that the index doesn't list.
    pub index: IndexFindings,
}

/// What a check found of the data snapshots use that the index it walked
/// doesn't list, each piece counted once (#2165; §16, decision 51). The
/// default is what a check recorded before these were counted reads as:
/// none found, and a walk not known to have run to its end, so it shows
/// nothing whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexFindings {
    /// Data no index file lists: the index is incomplete.
    pub incomplete: u64,
    /// Data only packs a prune marked hold: a later prune brings it back.
    pub awaiting_recovery: u64,
    /// Whether the walk through the snapshots' trees ran to its end. rustic
    /// stops it at its first tree it can't read, so the counts of a check
    /// whose walk stopped may leave data out.
    pub trees_walked: bool,
    /// The pack files the index lists, of the cold half, that the storage
    /// doesn't hold or holds at another size, leaving out each one prune
    /// would delete: one whose listing prune keeps marks it for deletion
    /// (#2234; §16, decision 231). rustic lists the packs before it walks
    /// the trees, so the count is whole whether the walk ran to its end or
    /// not. `None` for a check recorded before these were counted: it says
    /// nothing of them.
    pub packs_missing: Option<u64>,
}

/// What an adoption's rewrite left in the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteSummary {
    pub repository: RepositoryId,
    /// The copy of each snapshot the job named, in the order it named them:
    /// new, or one an earlier rewrite cut short had already saved.
    pub created: Vec<SnapshotId>,
}

/// What a forget run removed. What survived and why is the selection's own
/// story, told before the run; this is what the run did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgetSummary {
    pub repository: RepositoryId,
    /// The snapshots removed, in the order the job named them.
    pub removed: Vec<SnapshotId>,
}

/// One snapshot of a repository's list, as the engine reports it. The wire
/// form the UI sees is `api`'s snapshot DTO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotSummary {
    pub id: SnapshotId,
    /// When the snapshot was taken.
    pub time: Timestamp,
    /// The offset of the clock that took it, as the snapshot file records
    /// it: with `time`, the snapshot time (§3.1).
    pub offset: Offset,
    pub hostname: String,
    pub label: String,
    pub program_version: String,
    pub tags: Vec<String>,
    /// The snapshot's paths, capped (an input-derived size).
    pub paths: Vec<String>,
    /// The snapshot has more paths than `paths` holds, or one of them was
    /// cut short.
    pub paths_truncated: bool,
    /// The snapshot has more tags than `tags` holds, or one of them was cut
    /// short.
    pub tags_truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{AgentId, PlanId, Uuid};

    fn access(id: Option<RepositoryId>) -> RepositoryAccess {
        RepositoryAccess {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretValue::new("demo-password"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id,
            entry: None,
        }
    }

    #[test]
    fn an_engine_that_never_started_the_job_fails_it_with_the_reason_of_its_refusal() {
        for (error, reason) in [
            (
                EngineError::Unavailable {
                    detail: "no such program".to_owned(),
                },
                FailureReason::EngineUnavailable {
                    detail: "no such program".to_owned(),
                },
            ),
            (
                EngineError::StartTimedOut,
                FailureReason::EngineStartTimedOut,
            ),
            (
                EngineError::SecretsTooLargeToMask {
                    field: Some("HTTPS_PROXY".to_owned()),
                    limit: 262_144,
                },
                FailureReason::SecretsTooLargeToMask {
                    field: Some("HTTPS_PROXY".to_owned()),
                    limit: 262_144,
                },
            ),
            (
                EngineError::SecretsTooLargeToMask {
                    field: None,
                    limit: 262_144,
                },
                FailureReason::SecretsTooLargeToMask {
                    field: None,
                    limit: 262_144,
                },
            ),
        ] {
            assert_eq!(FailureReason::from(error), reason);
        }
    }

    #[test]
    fn a_failure_only_a_refusal_gives_is_read_back_as_the_refusal_and_any_other_stays_one() {
        for error in [
            EngineError::Unavailable {
                detail: "no such program".to_owned(),
            },
            EngineError::SecretsTooLargeToMask {
                field: Some("HTTPS_PROXY".to_owned()),
                limit: 262_144,
            },
            EngineError::SecretsTooLargeToMask {
                field: None,
                limit: 262_144,
            },
        ] {
            assert_eq!(
                EngineError::try_from(FailureReason::from(error.clone())),
                Ok(error)
            );
        }
        for reason in [
            // A worker that took its job and then sent nothing fails so too.
            FailureReason::EngineStartTimedOut,
            FailureReason::JobRejected {
                detail: "no such job".to_owned(),
            },
            FailureReason::EngineFailed {
                detail: "the password is wrong".to_owned(),
            },
            FailureReason::EngineExited { exit_code: None },
            FailureReason::RepositoryNotFound,
        ] {
            assert_eq!(EngineError::try_from(reason.clone()), Err(reason));
        }
    }

    #[test]
    fn a_job_knows_its_kind_and_what_it_targets() {
        let repository = RepositoryId::parse(&"ab".repeat(32)).unwrap();
        let plan = PlanId::parse("demo-home").unwrap();
        let on_repository = Target {
            plan: None,
            repository: Some(repository.clone()),
        };
        let access = access(Some(repository.clone()));

        let fake = Job::Fake(FakeJob {
            steps: 0,
            step_delay: Duration::ZERO,
            warnings: Vec::new(),
            end: FakeEnd::Succeed,
            deadline_budget: None,
        });
        assert_eq!(fake.kind(), OperationKind::Fake);
        assert_eq!(fake.target(), Target::default());

        let identify = Job::Identify(access.clone());
        assert_eq!(identify.kind(), OperationKind::Identify);
        assert_eq!(identify.target(), on_repository);

        let backup = Job::Backup(BackupJob {
            repository: access.clone(),
            sources: vec!["/home/demo".to_owned()],
            tags: PlanTags::new(plan.clone(), AgentId::from_uuid(Uuid::from_u128(1))),
            extra_tags: Vec::new(),
            label: None,
            host: None,
            filter: SourceFilter::default(),
            left_out: Vec::new(),
            deadline_budget: SignedDuration::from_hours(6),
            latest_deadline: None,
        });
        assert_eq!(backup.kind(), OperationKind::Backup);
        let on_plan = Target {
            plan: Some(plan.clone()),
            repository: Some(repository),
        };
        assert_eq!(backup.target(), on_plan);

        let rewrite = Job::Rewrite(RewriteJob {
            repository: access.clone(),
            ids: Vec::new(),
            tags: PlanTags::new(plan, AgentId::from_uuid(Uuid::from_u128(1))),
        });
        assert_eq!(rewrite.kind(), OperationKind::Adopt);
        assert_eq!(rewrite.target(), on_plan);

        let prune = Job::Prune(PruneJob {
            repository: access.clone(),
            keep_delete: KeepDelete::MIN,
        });
        assert_eq!(prune.kind(), OperationKind::Prune);
        assert_eq!(prune.target(), on_repository);

        let plan = Job::PrunePlan(PruneJob {
            repository: access.clone(),
            keep_delete: KeepDelete::MIN,
        });
        assert_eq!(plan.kind(), OperationKind::Prune);
        assert_eq!(plan.target(), on_repository);
        assert_eq!(plan.deadline_budget(), None);

        let check = Job::Check(CheckJob {
            repository: access,
            read: domain::planning::DataRead::Structure,
        });
        assert_eq!(check.kind(), OperationKind::Check);
        assert_eq!(check.target(), on_repository);
    }

    #[test]
    fn a_repository_that_is_not_identified_yet_is_not_a_target() {
        let identify = Job::Identify(access(None));
        assert_eq!(identify.target(), Target::default());
    }

    fn access_at(repository: &str) -> RepositoryAccess {
        RepositoryAccess {
            repository: repository.to_owned(),
            repo_hot: None,
            password: SecretValue::new("hunter2"),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: None,
            entry: None,
        }
    }

    #[test]
    fn a_job_never_shows_its_secrets_in_its_debug_form() {
        let access = RepositoryAccess {
            options: BTreeMap::from([(
                "secret_access_key".to_owned(),
                "AKIAEXAMPLEKEY".to_owned(),
            )]),
            ..access_at("rest:https://demo:s3cr3t@nas:8000/backups")
        };
        let debug = format!("{:?}", Job::Identify(access));
        for secret in ["hunter2", "s3cr3t", "AKIAEXAMPLEKEY"] {
            assert!(!debug.contains(secret), "{secret} leaked: {debug}");
        }
        for kept in ["https://demo:", "@nas:8000/backups", "secret_access_key"] {
            assert!(debug.contains(kept), "{kept} is gone: {debug}");
        }
    }

    #[test]
    fn a_job_hides_what_its_references_resolved_to_wherever_that_shows() {
        let access = RepositoryAccess {
            secrets: vec![
                SecretValue::new("canary-from-a-file"),
                SecretValue::new("canary-from-env"),
            ],
            ..access_at("rest:https://canary-from-env:8000/canary-from-a-file/backups")
        };
        let debug = format!("{:?}", Job::Identify(access));
        for secret in ["canary-from-a-file", "canary-from-env"] {
            assert!(!debug.contains(secret), "{secret} leaked: {debug}");
        }
        assert!(
            debug.contains("rest:https://***:8000/***/backups"),
            "{debug}"
        );
    }

    #[test]
    fn a_job_never_shows_the_secrets_of_its_hot_and_cold_halves_in_its_debug_form() {
        let access = RepositoryAccess {
            repo_hot: Some("rest:https://demo:hot-s3cr3t@hot.example:8000/hot".to_owned()),
            options_hot: BTreeMap::from([
                ("secret_access_key".to_owned(), "AKIA-HOT-KEY".to_owned()),
                ("region".to_owned(), "eu-hot-1".to_owned()),
            ]),
            options_cold: BTreeMap::from([
                ("sas_token".to_owned(), "sv=COLD-TOKEN".to_owned()),
                ("region".to_owned(), "eu-cold-1".to_owned()),
            ]),
            ..access_at("/srv/demo/cold")
        };
        let debug = format!("{:?}", Job::Identify(access));
        for secret in [
            "hot-s3cr3t",
            "AKIA-HOT-KEY",
            "sv=COLD-TOKEN",
            "eu-hot-1",
            "eu-cold-1",
        ] {
            assert!(!debug.contains(secret), "{secret} leaked: {debug}");
        }
        // What helps with diagnosing stays: the hot repository's URL without
        // its password, and the names of the options of both halves.
        for kept in [
            "rest:https://demo:",
            "@hot.example:8000/hot",
            "options_hot",
            "options_cold",
            "secret_access_key",
            "sas_token",
            "region",
        ] {
            assert!(debug.contains(kept), "{kept} is gone: {debug}");
        }
    }

    #[test]
    fn a_job_hides_what_its_references_resolved_to_in_the_hot_repository_too() {
        let access = RepositoryAccess {
            secrets: vec![SecretValue::new("canary-hot-reference")],
            repo_hot: Some("rest:https://hot.example:8000/canary-hot-reference/hot".to_owned()),
            ..access_at("/srv/demo/cold")
        };
        let debug = format!("{:?}", Job::Identify(access));
        assert!(!debug.contains("canary-hot-reference"), "{debug}");
        assert!(
            debug.contains("rest:https://hot.example:8000/***/hot"),
            "{debug}"
        );
    }

    /// #2232: a backup made from an entry logs the entry's alias, so an
    /// entry that records no repository ID still finds what the backup
    /// noticed; one with no entry logs none.
    #[test]
    fn a_backup_made_from_an_entry_logs_its_alias() {
        use domain::planning::{GroupBy, Hooks, Maintenance, RepositorySettings};
        use domain::secrets::SecretRef;

        let alias = RepositoryAlias::parse("nas").expect("an alias");
        let entry = RepositoryConfig {
            locations: Default::default(),
            id: None,
            settings: RepositorySettings {
                repository: "/srv/demo/repo".to_owned(),
                repo_hot: None,
                password: SecretRef::Inline(SecretValue::new("demo-password")),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance: Maintenance::None,
            group_by: GroupBy::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        };
        let backup = |entry: Option<SavedEntry>| {
            Job::Backup(BackupJob {
                repository: RepositoryAccess {
                    entry,
                    ..access(None)
                },
                sources: vec!["/home/demo".to_owned()],
                tags: PlanTags::new(
                    PlanId::parse("demo-home").unwrap(),
                    AgentId::from_uuid(Uuid::from_u128(1)),
                ),
                extra_tags: Vec::new(),
                label: None,
                host: None,
                filter: SourceFilter::default(),
                left_out: Vec::new(),
                deadline_budget: SignedDuration::from_hours(6),
                latest_deadline: None,
            })
        };
        assert_eq!(
            backup(Some(SavedEntry {
                alias: alias.clone(),
                entry,
            }))
            .logged_alias(),
            Some(alias)
        );
        assert_eq!(backup(None).logged_alias(), None);
    }

    #[test]
    fn the_redactor_of_a_runs_hooks_masks_its_resolved_written_and_environment_secrets() {
        use domain::planning::{AgentSettings, GroupBy, Hooks, Maintenance, RepositorySettings};
        use domain::secrets::SecretRef;

        let written = RepositoryConfig {
            locations: Default::default(),
            id: None,
            settings: RepositorySettings {
                repository: "/srv/other/repo".to_owned(),
                repo_hot: None,
                password: SecretRef::Inline(SecretValue::new("canary-written")),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            maintenance: Maintenance::None,
            group_by: GroupBy::default(),
            hooks: Hooks::default(),
            schedules: Default::default(),
        };
        let config = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            BTreeMap::from([(RepositoryAlias::parse("other").expect("an alias"), written)]),
            Vec::new(),
        )
        .expect("a valid configuration");
        let access = RepositoryAccess {
            password: SecretValue::new("canary-password"),
            options: BTreeMap::from([("secret_access_key".to_owned(), "canary-option".to_owned())]),
            secrets: vec![SecretValue::new("canary-reference")],
            ..access_at("/srv/demo/repo")
        };
        let redactor = access.hooks_redactor(&config, &[SecretValue::new("canary-proxy-password")]);
        assert_eq!(
            redactor.redact(
                "canary-password canary-option canary-reference canary-written \
                 canary-proxy-password /srv/demo/repo"
            ),
            "*** *** *** *** *** /srv/demo/repo"
        );
    }
}

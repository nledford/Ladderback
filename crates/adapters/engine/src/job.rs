//! The worker protocol. Only the daemon and the worker speak it, and both
//! link this crate, so it isn't part of the published `api`.
//!
//! The daemon writes one [`JobSpec`] as one line of JSON to the worker's
//! stdin. For every job but a prune it then closes it; a prune's stays open
//! for the one [`DeleteAnswer`] line the daemon writes when the prune asks,
//! with [`WorkerEvent::ReadyToDelete`], whether it may delete. The worker
//! answers with one [`WorkerEvent`] per line on stdout, and ends the stream
//! with a [`WorkerEvent::Result`] or a [`WorkerEvent::Failed`]. The job
//! carries the repository password and every secret its settings resolved
//! to, so it travels over stdin only: never as an argument, in the
//! environment or in a file (invariant I4).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use api::{ErrorCode, MsgArg, WarningCode};
use domain::planning::masked_options;
use domain::secrets::{REDACTED, Redactor, RepositorySecrets, SecretValue};
use domain::{AgentId, OperationId, PlanId, RepositoryId, SignedDuration, SnapshotId, Timestamp};
use serde::{Deserialize, Serialize};

/// Exit codes of a worker beyond 0 (the job ended and reported its result)
/// and 1 (the job failed and said why).
pub mod exit_code {
    /// The deadline watchdog stopped the job once its deadline had passed.
    pub const DEADLINE_PASSED: i32 = 75;
    /// SIGTERM stopped the worker; the shell convention for that is 128 + 15.
    pub const TERMINATED: i32 = 143;
    /// The event stream could not be written, because the daemon is gone
    /// (sysexits' `EX_IOERR`).
    pub const EVENTS_UNWRITABLE: i32 = 74;
}

/// The worker's argument after `worker`, what it lowers itself to (§16,
/// decision 209): an argument, not a field of the [`JobSpec`], because the
/// worker lowers itself before it reads anything. It holds no secret. Only
/// background work carries it; a worker without it runs at the priority it
/// started with.
pub mod priority_arg {
    use domain::planning::{DiskPriority, Lowering, Nice};

    /// The flag the lowering follows: `worker --priority 19/idle`.
    pub const FLAG: &str = "--priority";

    /// Each disk priority as the argument names it.
    const DISKS: [(DiskPriority, &str); 3] = [
        (DiskPriority::AsStarted, "as-started"),
        (DiskPriority::Idle, "idle"),
        (DiskPriority::LowestBestEffort, "lowest-best-effort"),
    ];

    /// The lowering as the argument says it: the nice, then the disk,
    /// `19/idle`.
    pub fn format(lowering: Lowering) -> String {
        let disk = DISKS
            .iter()
            .find_map(|(disk, name)| (*disk == lowering.disk).then_some(*name))
            .unwrap_or_default();
        format!("{}/{disk}", lowering.nice.get())
    }

    /// The lowering an argument of [`format()`] says.
    pub fn parse(arg: &str) -> Result<Lowering, String> {
        let (nice, disk) = arg.split_once('/').unwrap_or_default();
        let nice = nice
            .parse::<i64>()
            .ok()
            .and_then(|nice| Nice::new(nice).ok());
        let disk = DISKS
            .iter()
            .find_map(|(value, name)| (*name == disk).then_some(*value));
        nice.zip(disk)
            .map(|(nice, disk)| Lowering { nice, disk })
            .ok_or_else(|| {
                format!(
                    "{arg:?} isn't a nice from 0 to {}, a `/`, and `as-started`, `idle` or `lowest-best-effort`",
                    Nice::MAX
                )
            })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_lowering_reads_back_as_it_was_written() {
            let idle = Lowering {
                nice: Nice::POLITEST,
                disk: DiskPriority::Idle,
            };
            assert_eq!(format(idle), "19/idle");
            assert_eq!(parse("19/idle"), Ok(idle));
            for value in 0..=i64::from(Nice::MAX) {
                for (disk, name) in DISKS {
                    let lowering = Lowering {
                        nice: Nice::new(value).unwrap(),
                        disk,
                    };
                    assert_eq!(format(lowering), format!("{value}/{name}"));
                    assert_eq!(parse(&format(lowering)), Ok(lowering));
                }
            }
        }

        #[test]
        fn an_argument_that_names_no_lowering_is_refused() {
            for arg in [
                "",
                "19",
                "idle",
                "/idle",
                "20/idle",
                "-1/idle",
                "19/Idle",
                "19/idle/",
                "19 /idle",
                "background",
            ] {
                assert!(parse(arg).is_err(), "{arg:?}");
            }
        }
    }
}

/// The longest message either side accepts: the job spec on the worker's
/// stdin, and each event line on its stdout. Bytes from another process
/// never size an allocation unbounded (technical design §13.5), and a
/// message past the cap fails the job.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// How much of one message to read: one byte past the cap, so a message of
/// exactly [`MAX_MESSAGE_BYTES`] is told from one that is too long.
pub(crate) const MAX_MESSAGE_READ: u64 = MAX_MESSAGE_BYTES as u64 + 1;

/// The most snapshots a listing carries. A repository with more fails the
/// listing instead of being listed in part, so a list is always whole; the
/// daemon holds it in memory, and a bound is what keeps a hostile repository
/// from sizing that allocation (§13.5).
pub const MAX_LISTED_SNAPSHOTS: usize = 200_000;

/// The most the daemon holds of a listing, counted in the bytes of its texts
/// (a snapshot also costs a fixed amount). The count above bounds a listing
/// of small snapshots, this one a listing of the largest: 200,000 snapshots
/// of 128 KiB each would otherwise be 25 GiB.
pub const MAX_LISTED_BYTES: usize = 256 * 1024 * 1024;

/// How much of a listing one `snapshots` event carries, serialized. A
/// listing is sent as a series of them, so that none outgrows
/// [`MAX_MESSAGE_BYTES`]. A snapshot is cut to a size that fits one event
/// ([`MAX_LISTED_TEXT_BYTES`]), so a batch is never empty for its length.
pub(crate) const LISTING_BATCH_BYTES: usize = 512 * 1024;

/// The longest text of one listed snapshot (a path, a tag, the host or the
/// label). At most 64 paths and 64 tags of it, and every character escaped
/// to six bytes at worst, one snapshot is under 800 KiB: inside the
/// message cap alone.
pub(crate) const MAX_LISTED_TEXT_BYTES: usize = 1024;

/// Ends a text of an event that the worker cut short, at its cap for one
/// field. The worker masks before it cuts, but only what it knows: the
/// daemon masks the rest of such a text as a text that was cut.
pub(crate) const TRUNCATED: &str = "…";

/// The one job a worker runs, read from its stdin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobSpec {
    pub op_id: OperationId,
    /// Where rustic keeps its cache for this worker; `None` runs without one.
    pub cache_dir: Option<PathBuf>,
    /// The longest the deadline watchdog sleeps between two looks at the
    /// wall clock. A machine that was suspended notices a passed deadline
    /// within this time of waking.
    pub watchdog_interval_ms: u64,
    /// A prune's deletion hold (I1, #2214): the file the worker creates and
    /// holds locked from before it asks to delete until it exits, so the
    /// daemon can tell a prune that may still delete, after the daemon that
    /// started it is gone, from one that has ended. A prune that can't take
    /// it asks nothing and deletes nothing. `None` for every other job.
    #[serde(default)]
    pub deletion_hold: Option<PathBuf>,
    pub job: JobKind,
}

#[expect(
    clippy::large_enum_variant,
    reason = "one spec per worker, read once: boxing the backup would only add an allocation"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobKind {
    Fake(FakeJobSpec),
    Identify(RepositorySpec),
    /// Tries one location of a repository reached at several (decision 80):
    /// opens it with no cache and writes nothing, not even the removal of a
    /// killed worker's leftovers, and says what is there. A read, never an
    /// operation.
    Probe(RepositorySpec),
    /// Initializes a repository where nothing is yet, with default key
    /// options. It refuses when one already exists there.
    Init(RepositorySpec),
    Backup(BackupJobSpec),
    /// Removes exactly the snapshots the job names: the selection was made
    /// by the owner before the job ran (I6).
    Forget(ForgetJobSpec),
    /// Rewrites exactly the snapshots the job names with the tags given:
    /// new snapshot files over the same trees, the originals removed. The
    /// selection was made by the owner before the job ran (§7.3, step 3).
    Rewrite(RewriteJobSpec),
    Prune(PruneJobSpec),
    /// What a [`Prune`](Self::Prune) of the same repository would do, worked
    /// out and not done: the plan, then the result, with nothing deleted or
    /// marked. A read.
    PrunePlan(PruneJobSpec),
    Check(CheckJobSpec),
    /// Lists the repository's snapshots. A read, never an operation.
    Ls(RepositorySpec),
    /// Reads one page of one folder of a snapshot. A read, never an
    /// operation.
    Browse(BrowseJobSpec),
    /// Finds entries by name across the repository's snapshots. A read,
    /// never an operation.
    Find(FindJobSpec),
    /// Reads the repository's stats: the snapshots, then every index file.
    /// A read, never an operation.
    Stats(RepositorySpec),
    /// Restores one entry of a snapshot (§10.4). It adds and overwrites, and
    /// never deletes a file the snapshot doesn't hold. An operation, with a
    /// backup's deadline.
    Restore(RestoreJobSpec),
    /// What a [`Restore`](Self::Restore) would do, worked out and not done:
    /// rustic's dry run, which writes nothing. A read, never an operation.
    RestorePlan(RestoreJobSpec),
    /// Hands one entry of a snapshot over for a download (§10.4): a file as
    /// itself, a folder as one archive, in pieces on the event stream. A
    /// read that writes nothing, with a backup's deadline.
    Dump(DumpJobSpec),
}

/// A repository and what it takes to open it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositorySpec {
    /// rustic's `repository` string: a path, `rest:…`, `opendal:…`, `rclone:…`.
    /// Next to a `repo_hot`, it is the cold half.
    pub repository: String,
    /// rustic's `repo-hot`: the hot half of a hot/cold repository.
    pub repo_hot: Option<String>,
    #[serde(with = "secret")]
    pub password: SecretValue,
    /// Backend options, as rustic's `[repository.options]`: both halves get
    /// them.
    pub options: BTreeMap<String, String>,
    /// rustic's `options-hot`: the options of the hot half only.
    pub options_hot: BTreeMap<String, String>,
    /// rustic's `options-cold`: the options of the cold half only.
    pub options_cold: BTreeMap<String, String>,
    /// What the `${…}` references in the repository's settings resolved to
    /// (the password is not among them). They are masked wherever they show,
    /// whatever the option they sit in is called.
    #[serde(with = "secrets")]
    pub secrets: Vec<SecretValue>,
    /// The repository ID the configuration recorded for the repository
    /// (§7.3), when it recorded one: the job opens only a repository with
    /// this ID and refuses any other (`repository-replaced`) before it reads
    /// or writes anything.
    pub id: Option<RepositoryId>,
}

impl RepositorySpec {
    /// What hides this repository's secrets wherever the job reports text.
    pub(crate) fn redactor(&self) -> Redactor {
        Redactor::for_repository(RepositorySecrets {
            repository: &self.repository,
            repo_hot: self.repo_hot.as_deref(),
            password: &self.password,
            options: &self.options,
            options_hot: &self.options_hot,
            options_cold: &self.options_cold,
            resolved: &self.secrets,
        })
    }
}

/// Everything that can hold a secret is masked: the password, the password
/// in the URL of either half, every secret the job carries, and the value of
/// every option of the three sets (`secret_access_key` and the like). What
/// helps with diagnosing stays: the rest of the URLs and the options' names.
/// The secrets show as one mask each, so how many there are is visible and
/// what they are is not.
impl fmt::Debug for RepositorySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redactor = self.redactor();
        let repository = redactor.redact(&self.repository);
        let repo_hot = self.repo_hot.as_deref().map(|hot| redactor.redact(hot));
        let secrets: Vec<&str> = self.secrets.iter().map(|_| REDACTED).collect();
        f.debug_struct("RepositorySpec")
            .field("repository", &repository)
            .field("repo_hot", &repo_hot)
            .field("password", &self.password)
            .field("options", &masked_options(&self.options))
            .field("options_hot", &masked_options(&self.options_hot))
            .field("options_cold", &masked_options(&self.options_cold))
            .field("secrets", &secrets)
            .field("id", &self.id)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupJobSpec {
    pub repo: RepositorySpec,
    pub sources: Vec<String>,
    /// With `agent`, the plan tags and the parent choice (§7.3).
    pub plan: PlanId,
    pub agent: AgentId,
    pub extra_tags: Vec<String>,
    pub label: Option<String>,
    /// The host the snapshot records. The worker checks it as the daemon's
    /// `Hostname` does; `None` leaves the machine's own name to rustic.
    pub host: Option<String>,
    /// What the backup leaves out of `sources`.
    pub filter: SourceFilterSpec,
    /// Counted from the start of the index read; once it passes, the worker
    /// stops (I3).
    pub deadline_budget: SignedDuration,
    /// The latest the deadline comes, whatever the index read: the end of
    /// the lease the budget counts on plus rustic's budget (decision 257).
    /// A spec from a daemon that sends none has none.
    #[serde(default)]
    pub latest_deadline: Option<Timestamp>,
}

/// A plan's source filter as the worker takes it: the fields of rustic's
/// `Excludes` and `LocalSourceFilterOptions` that a plan sets (§6.1), and
/// the globs no plan sets that leave out the key files (`left_out`). Its
/// lists are as long as the plan's; the message cap bounds them, as it does
/// every list in a spec (§4.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFilterSpec {
    pub globs: Vec<String>,
    pub iglobs: Vec<String>,
    pub glob_files: Vec<String>,
    pub iglob_files: Vec<String>,
    pub git_ignore: bool,
    pub no_require_git: bool,
    pub custom_ignorefiles: Vec<String>,
    pub exclude_if_present: Vec<String>,
    pub exclude_if_xattr: Vec<String>,
    pub one_file_system: bool,
    /// Iglobs matched after every glob above, the iglob files' lines
    /// included (`app::ports::BackupJob::left_out`).
    pub left_out: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetJobSpec {
    pub repo: RepositorySpec,
    /// The snapshots to remove, each a hex snapshot ID.
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewriteJobSpec {
    pub repo: RepositorySpec,
    /// The snapshots to rewrite, each a hex snapshot ID.
    pub ids: Vec<String>,
    /// The `ladderback-*` tags the rewritten snapshots carry instead of the
    /// ones they had. The user's own tags stay.
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneJobSpec {
    pub repo: RepositorySpec,
    pub keep_delete: SignedDuration,
    /// rustic's `keep-pack`: no indexed pack younger than it is marked or
    /// repacked, so a running backup's packs are left alone (#2186). One
    /// shorter than the longest backup budget and its margin is refused, and
    /// so is a spec without one.
    pub keep_pack: SignedDuration,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckJobSpec {
    pub repo: RepositorySpec,
    /// What the check reads beyond the structure; its text, read back with
    /// the domain's checks, since a spec from outside isn't trusted. A spec
    /// without it, as an older daemon's, reads the structure only, which is
    /// all that daemon's checks read.
    #[serde(default)]
    pub read: domain::planning::DataRead,
}

/// One page of one folder of a snapshot (§16, decision 102).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseJobSpec {
    pub repo: RepositorySpec,
    pub snapshot: SnapshotId,
    /// The names that lead from the snapshot's top to the folder, each as
    /// rustic records it (its escaped form); none for the top.
    pub folder: Vec<String>,
    /// The position in the folder the page starts at.
    pub from: u64,
    /// The most entries the page holds, from 1 to
    /// [`domain::browse::PAGE_ENTRIES`].
    pub most: u64,
}

/// A search of the repository's snapshots for entries by name (§16,
/// decision 132).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindJobSpec {
    pub repo: RepositorySpec,
    /// The name pattern, as written: the worker parses it again.
    pub pattern: String,
    /// Only this plan's snapshots, by their first `ladderback-plan:` tag.
    pub plan: Option<PlanId>,
    /// The most snapshots it reads, from 1 to [`domain::find::MAX_SNAPSHOTS`].
    pub snapshots: u32,
    /// The most matches it returns, from 1 to [`domain::find::MAX_MATCHES`].
    pub matches: u32,
}

/// One entry of a snapshot to restore, and where (§10.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreJobSpec {
    pub repo: RepositorySpec,
    pub snapshot: SnapshotId,
    /// The names that lead from the snapshot's top to the entry, each as
    /// rustic records it (its escaped form); none for the top, which
    /// restores the whole snapshot.
    pub entry: Vec<String>,
    pub target: RestoreTargetSpec,
    /// Counted from the start of the index read; once it passes, the worker
    /// stops (I3). A dry run has none.
    pub deadline_budget: SignedDuration,
}

/// Where a restore writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum RestoreTargetSpec {
    /// The folder at this absolute path, which the worker makes, with the
    /// folders above it, and refuses when it is there already; the entry is
    /// restored into it.
    NewFolder { path: String },
    /// The entry's original path: `/` joined with its names.
    InPlace,
}

/// One entry of a snapshot to hand over for a download (§10.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpJobSpec {
    pub repo: RepositorySpec,
    pub snapshot: SnapshotId,
    /// The names that lead from the snapshot's top to the entry, each as
    /// rustic records it (its escaped form); none for the top, which hands
    /// over the whole snapshot.
    pub entry: Vec<String>,
    /// The archive a folder is handed over as; a file goes as itself.
    pub archive: ArchiveSpec,
    /// Counted from the start of the index read; once it passes, the worker
    /// stops (I3), however far the browser has read.
    pub deadline_budget: SignedDuration,
}

/// The archive a folder is handed over as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveSpec {
    Tar,
    Zip,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FakeJobSpec {
    pub steps: u32,
    pub step_delay_ms: u64,
    pub warnings: Vec<FakeWarning>,
    pub end: FakeEndSpec,
    /// Counted from the start of the job.
    pub deadline_budget: Option<SignedDuration>,
    /// As a backup's [`BackupJobSpec::latest_deadline`].
    #[serde(default)]
    pub latest_deadline: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FakeWarning {
    pub code: WarningCode,
    pub item: Option<String>,
    pub during: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum FakeEndSpec {
    Succeed,
    Fail { detail: String },
    Exit { after_steps: u32, exit_code: u8 },
}

/// One line of the worker's stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WorkerEvent {
    /// The job began its work. Nothing but a log line precedes it, and
    /// `index_read_at` is when the worker started reading the repository
    /// index, which is what a deadline counts from. `repository` is the ID
    /// of the repository the job opened, and `None` for a job that opens
    /// none: a fake one, and an initialization, whose result names the new
    /// repository.
    Started {
        op_id: OperationId,
        pid: u32,
        index_read_at: Timestamp,
        repository: Option<RepositoryId>,
    },
    ProgressStart {
        key: u32,
        kind: ProgressKind,
        prefix: String,
    },
    ProgressLength {
        key: u32,
        len: u64,
    },
    /// Increments are coalesced: a few messages a second per key at most.
    ProgressInc {
        key: u32,
        inc: u64,
    },
    ProgressTitle {
        key: u32,
        title: String,
    },
    ProgressFinish {
        key: u32,
    },
    Warning {
        item: Option<String>,
        during: String,
        code: WarningCode,
        detail: String,
    },
    /// Never localized (§8.4).
    Log {
        level: Level,
        message: String,
    },
    /// A batch of a repository's listing, newest first, sent before the
    /// result that closes the listing. A listing is a series of these
    /// instead of one message, which a large repository would outgrow the
    /// cap with.
    Snapshots {
        snapshots: Vec<SnapshotResult>,
    },
    /// What a listing found in the repository's `locks/` (#2173), sent
    /// once before the snapshots are read, so a listing that then fails
    /// still tells of a lock restic holds, and once after, so a lock taken
    /// during the read is seen.
    Locks {
        locks: domain::repository_activity::LockCheck,
    },
    /// What a dump found at its entry, before its first piece: a file of
    /// this size, or a folder written as an archive. `name` is the entry's
    /// name as a person reads it, none for the snapshot's top; `host` is the
    /// host the snapshot records. Each is cut to
    /// `MAX_LISTED_TEXT_BYTES`.
    Dumping {
        found: DumpFound,
        name: Option<String>,
        host: String,
    },
    /// The next piece of a dump, at most
    /// [`domain::restore::download::PIECE_BYTES`] before it is written as
    /// base64: 64 KiB is 87 KiB of text, well under [`MAX_MESSAGE_BYTES`].
    /// The entry's own bytes, never text to mask.
    Piece {
        bytes: String,
    },
    /// A prune has come to its first delete, past its plan, warm-up and
    /// repack, and waits for the daemon's [`DeleteAnswer`] on its stdin
    /// before it removes anything (technical design §7.3; §16, decision
    /// 161). Only a prune sends it, once; with no answer in time, it
    /// deletes nothing.
    ReadyToDelete,
    Result(OpResult),
    Failed {
        code: ErrorCode,
        args: Vec<(String, MsgArg)>,
        detail: Option<String>,
    },
}

/// The daemon's answer to a [`WorkerEvent::ReadyToDelete`]: one JSON line on
/// the prune's stdin, after its job spec's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum DeleteAnswer {
    /// The machine may still maintain the repository: delete as planned.
    Delete,
    /// It may no longer: delete nothing.
    DeleteNothing,
}

/// The longest answer line the worker reads, its newline aside: the longest
/// answer is 27 bytes, and a longer line is no answer.
pub(crate) const MAX_ANSWER_BYTES: usize = 64;

impl WorkerEvent {
    /// The last line of a stream: after it the worker writes nothing more.
    pub fn is_final(&self) -> bool {
        matches!(self, Self::Result(_) | Self::Failed { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressKind {
    Spinner,
    Counter,
    Bytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpResult {
    Fake {
        steps_completed: u32,
    },
    Repository {
        id: RepositoryId,
    },
    Backup(BackupResult),
    Forget(ForgetResult),
    Rewrite(RewriteResult),
    Prune(PruneResult),
    /// What a [`JobKind::PrunePlan`] found.
    PrunePlan(PrunePlanResult),
    Check(CheckResult),
    /// A listing's end: how many snapshots the `snapshots` events before it
    /// carried, so a daemon knows it has them all.
    Snapshots {
        count: u64,
    },
    /// What a [`JobKind::Probe`] found at a location that answered.
    Probed(ProbeResult),
    /// What a [`JobKind::Browse`] found.
    Folder(FolderResult),
    /// What a [`JobKind::Find`] found.
    Found(FindResult),
    /// What a [`JobKind::Stats`] read.
    Stats(StatsResult),
    /// What a [`JobKind::Restore`] wrote.
    Restore(RestoreResult),
    /// What a [`JobKind::RestorePlan`] found.
    RestorePlan(RestorePlanResult),
    /// How a [`JobKind::Dump`] ended.
    Dump(DumpResult),
}

/// What a dump found at its entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum DumpFound {
    /// A file, handed over as itself: this many bytes.
    File { size: u64 },
    /// A folder, or the snapshot's top, handed over as this archive.
    Archive { archive: ArchiveSpec },
}

/// How a dump ended: every piece sent, or that the snapshot or the entry
/// isn't there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "found", rename_all = "snake_case")]
pub enum DumpResult {
    /// Every piece was sent: this many bytes in all.
    Done {
        bytes: u64,
    },
    SnapshotUnknown,
    /// No entry at that path, or one that is neither a file nor a folder.
    EntryUnknown,
}

/// What a browse found: one page of the folder, or that the snapshot or the
/// folder isn't there. The page is one message: at most
/// [`domain::browse::PAGE_ENTRIES`] entries, serialized to at most
/// `LISTING_BATCH_BYTES`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "found", rename_all = "snake_case")]
pub enum FolderResult {
    Page {
        entries: Vec<EntryResult>,
        /// How many entries the folder holds in all.
        total: u64,
        /// Where the next page starts; `None` on the last.
        next: Option<u64>,
    },
    SnapshotUnknown,
    FolderUnknown,
}

/// One entry of a folder's page, as the worker reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryResult {
    /// The name as rustic records it: its escaped form, the key a request
    /// opens the entry by.
    pub name: String,
    /// The name as a person reads it; made visible again as it is read.
    pub display: domain::browse::DisplayName,
    pub kind: domain::browse::EntryKind,
    pub size: Option<u64>,
    pub modified: Option<Timestamp>,
}

/// What a search found: one message, of at most `LISTING_BATCH_BYTES`
/// serialized, whatever the snapshots hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindResult {
    /// The snapshots read to the end, newest first.
    pub searched: Vec<SearchedResult>,
    /// How many snapshots it chose from weren't read to the end.
    pub left_out: u64,
    pub matches: Vec<MatchResult>,
    /// The cap that ended the search, if one did.
    pub stopped: Option<domain::find::SearchStop>,
}

/// A snapshot a search read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchedResult {
    pub snapshot: SnapshotId,
    pub time: Timestamp,
}

/// An entry whose name matched, at one path, and each snapshot it is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchResult {
    /// The names that lead from the snapshot's top to the entry, each as
    /// rustic records it (its escaped form).
    pub path: Vec<String>,
    /// The path as a person reads it, its names joined by `/`.
    pub display: domain::browse::DisplayName,
    pub kind: domain::browse::EntryKind,
    /// Newest snapshot first.
    pub seen: Vec<SeenResult>,
}

/// One snapshot that holds a match, and the entry as it holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenResult {
    pub snapshot: SnapshotId,
    pub size: Option<u64>,
    pub modified: Option<Timestamp>,
}

/// What a probe found at a location that answered. A location that didn't
/// answer, refused the connection or has no route fails the probe instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "found", rename_all = "snake_case")]
pub enum ProbeResult {
    /// A repository the password opens, with this ID.
    Holds { id: RepositoryId },
    /// The location refused the credentials.
    Refused,
    /// No repository's `config` is there, and the location's folders list
    /// as empty or not there. A listing that fails otherwise fails the probe.
    NotARepository,
    /// A repository is there, and the password opens nothing in it.
    PasswordNotAccepted,
}

/// One snapshot of a listing, as the worker reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotResult {
    pub id: SnapshotId,
    pub time: Timestamp,
    /// The offset of the clock that took the snapshot, in seconds east of
    /// UTC, as the snapshot file records it.
    pub offset_seconds: i32,
    pub hostname: String,
    pub label: String,
    pub program_version: String,
    pub tags: Vec<String>,
    pub paths: Vec<String>,
    /// The snapshot has more paths than `paths` holds, or one was cut short.
    #[serde(default)]
    pub paths_truncated: bool,
    /// The snapshot has more tags than `tags` holds, or one was cut short.
    #[serde(default)]
    pub tags_truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupResult {
    pub repository: RepositoryId,
    pub snapshot: SnapshotId,
    /// The parent rustic recorded in the snapshot, not the one asked for.
    pub parent: Option<SnapshotId>,
    pub files_new: u64,
    pub files_changed: u64,
    pub files_unmodified: u64,
    /// Bytes of the source the backup went through, changed or not.
    pub bytes_processed: u64,
    pub data_added: u64,
    pub data_added_packed: u64,
    pub error_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneResult {
    pub repository: RepositoryId,
    pub packs_marked: u64,
    pub packs_deleted: u64,
    pub packs_recovered: u64,
}

/// The figures of a prune that was only planned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrunePlanResult {
    pub repository: RepositoryId,
    pub packs_marked: u64,
    pub packs_deleted: u64,
    pub packs_recovered: u64,
    /// The bytes of the packs a prune would delete.
    pub bytes_deleted: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetResult {
    pub repository: RepositoryId,
    /// The snapshots removed, as the job was asked to remove them.
    pub removed: Vec<SnapshotId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewriteResult {
    pub repository: RepositoryId,
    /// The snapshots the rewrite created, as new IDs over the same trees.
    pub created: Vec<SnapshotId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub repository: RepositoryId,
    /// What the check read beyond the structure: the job's own.
    pub read: domain::planning::DataRead,
    pub errors: u64,
    pub warnings: u64,
    /// The pieces of data snapshots use that no index file lists (#2165).
    pub index_incomplete: u64,
    /// The pieces of data snapshots use that only packs a prune marked hold.
    pub awaiting_recovery: u64,
    /// Whether the walk through the snapshots' trees ran to its end.
    pub trees_walked: bool,
    /// The cold half's packs the index lists as live or marked for recovery
    /// that the storage doesn't hold as it lists them (#2234).
    pub packs_missing: u64,
}

/// What a [`JobKind::Stats`] read: the snapshots, counted and their sources'
/// sizes added up, and the index's blobs, their sizes in the packs and raw.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsResult {
    pub snapshots: u64,
    pub total_size: u64,
    pub stored_size: u64,
    pub raw_size: u64,
}

/// What a [`JobKind::Restore`] did, counted as rustic counts it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreResult {
    /// Files written, new or overwritten.
    pub files_restored: u64,
    /// Files already as the snapshot holds them, left as they were.
    pub files_unchanged: u64,
    /// Folders made.
    pub folders_restored: u64,
    /// Bytes written.
    pub bytes_restored: u64,
}

/// What a [`JobKind::RestorePlan`] found, from rustic's dry run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePlanResult {
    /// Files it would add, where nothing is.
    pub files_added: u64,
    /// Files it would overwrite, which differ from the snapshot's.
    pub files_overwritten: u64,
    /// Files already as the snapshot holds them.
    pub files_unchanged: u64,
    /// Entries the destination holds and the snapshot doesn't, which stay:
    /// a folder of them counts once, as rustic counts it.
    pub files_kept: u64,
    /// Bytes it would write.
    pub bytes_to_write: u64,
}

/// A secret travels as the plain string it is: the protocol is the one place
/// that must, and its only reader is the worker's stdin.
mod secret {
    use domain::secrets::SecretValue;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        secret: &SecretValue,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(secret.expose())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<SecretValue, D::Error> {
        String::deserialize(deserializer).map(SecretValue::new)
    }
}

/// A list of secrets, each a plain string like [`secret`].
mod secrets {
    use domain::secrets::SecretValue;
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        secrets: &[SecretValue],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(secrets.len()))?;
        for secret in secrets {
            seq.serialize_element(secret.expose())?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<SecretValue>, D::Error> {
        Vec::<String>::deserialize(deserializer)
            .map(|values| values.into_iter().map(SecretValue::new).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> RepositorySpec {
        RepositorySpec {
            repository: "/backups/home".to_owned(),
            repo_hot: None,
            password: SecretValue::new("hunter2"),
            options: BTreeMap::from([("retry".to_owned(), "3".to_owned())]),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
            secrets: Vec::new(),
            id: Some(RepositoryId::parse(&"cd".repeat(32)).unwrap()),
        }
    }

    fn spec(job: JobKind) -> JobSpec {
        JobSpec {
            op_id: OperationId::from_uuid(domain::Uuid::from_u128(7)),
            deletion_hold: None,
            cache_dir: Some(PathBuf::from("/cache/ladderback/abc/0")),
            watchdog_interval_ms: 5_000,
            job,
        }
    }

    fn round_trip(spec: &JobSpec) -> JobSpec {
        serde_json::from_slice(&serde_json::to_vec(spec).unwrap()).unwrap()
    }

    #[test]
    fn every_kind_of_job_round_trips() {
        let backup = BackupJobSpec {
            repo: repository(),
            sources: vec!["/home/demo".to_owned()],
            plan: PlanId::parse("home").unwrap(),
            agent: AgentId::from_uuid(domain::Uuid::from_u128(1)),
            extra_tags: vec!["weekly".to_owned()],
            label: Some("laptop".to_owned()),
            host: Some("demo-laptop".to_owned()),
            filter: SourceFilterSpec {
                globs: vec!["!*.tmp".to_owned()],
                iglobs: vec!["!node_modules".to_owned()],
                glob_files: vec!["/home/demo/.globs".to_owned()],
                iglob_files: vec!["/home/demo/.iglobs".to_owned()],
                git_ignore: true,
                no_require_git: true,
                custom_ignorefiles: vec![".rusticignore".to_owned()],
                exclude_if_present: vec![".nobackup".to_owned()],
                exclude_if_xattr: vec!["user.nobackup".to_owned()],
                one_file_system: true,
                left_out: vec!["!/home/demo/.ladderback/hub-key*".to_owned()],
            },
            deadline_budget: SignedDuration::from_hours(6),
            latest_deadline: None,
        };
        for job in [
            JobKind::Identify(repository()),
            JobKind::Backup(backup),
            JobKind::Prune(PruneJobSpec {
                repo: repository(),
                keep_delete: SignedDuration::from_hours(144),
                keep_pack: SignedDuration::from_hours(23),
            }),
            JobKind::PrunePlan(PruneJobSpec {
                repo: repository(),
                keep_delete: SignedDuration::from_hours(144),
                keep_pack: SignedDuration::from_hours(23),
            }),
            JobKind::Check(CheckJobSpec {
                repo: repository(),
                read: domain::planning::DataRead::All,
            }),
        ] {
            let spec = spec(job);
            assert_eq!(round_trip(&spec), spec);
        }
    }

    /// A spec without the options of the hot and cold halves is refused, not
    /// read as one with none: an old daemon's spec says nothing of a hot half,
    /// and reading it so would open a hot/cold repository as a cold-only one.
    /// A missing `repo_hot` alone is `None`, as serde reads any optional field.
    #[test]
    fn a_spec_without_the_hot_and_cold_fields_is_refused() {
        let mut json = serde_json::to_value(spec(JobKind::Identify(repository()))).unwrap();
        let job = json["job"].as_object_mut().unwrap();
        for field in ["repo_hot", "options_hot", "options_cold"] {
            assert!(job.remove(field).is_some(), "{field} is not in the spec");
        }
        assert!(serde_json::from_value::<JobSpec>(json).is_err());
    }

    /// A check spec without `read`, as an older daemon's would be, reads the
    /// structure only, as that daemon's checks did.
    #[test]
    fn a_check_spec_without_a_read_reads_the_structure() {
        let check = JobKind::Check(CheckJobSpec {
            repo: repository(),
            read: domain::planning::DataRead::All,
        });
        let mut json = serde_json::to_value(spec(check)).unwrap();
        let job = json["job"].as_object_mut().unwrap();
        assert!(job.remove("read").is_some(), "no read in {job:?}");
        let JobKind::Check(read_back) = serde_json::from_value::<JobSpec>(json).unwrap().job else {
            panic!("not a check");
        };
        assert_eq!(read_back.read, domain::planning::DataRead::Structure);
    }

    /// A prune spec without `keep_pack`, as an older daemon's would be, is
    /// refused: the daemon decides how young a pack the prune leaves, and a
    /// refused prune deletes nothing (#2186).
    #[test]
    fn a_prune_spec_without_a_keep_pack_is_refused() {
        let prune = PruneJobSpec {
            repo: repository(),
            keep_delete: SignedDuration::from_hours(144),
            keep_pack: SignedDuration::from_hours(23),
        };
        for kind in [JobKind::Prune(prune.clone()), JobKind::PrunePlan(prune)] {
            let mut json = serde_json::to_value(spec(kind)).unwrap();
            assert!(serde_json::from_value::<JobSpec>(json.clone()).is_ok());
            let job = json["job"].as_object_mut().unwrap();
            assert!(job.remove("keep_pack").is_some(), "no keep_pack in {job:?}");
            assert!(serde_json::from_value::<JobSpec>(json).is_err());
        }
    }

    /// A backup spec without `filter`, as an older daemon's would be, is
    /// refused: read as no filter, it would back up what the plan leaves out.
    /// One without `host` is read as no host, so rustic records the machine's
    /// own name, as it did before a spec carried one.
    #[test]
    fn a_backup_spec_without_a_filter_is_refused_and_one_without_a_host_has_none() {
        let backup = BackupJobSpec {
            repo: repository(),
            sources: vec!["/home/demo".to_owned()],
            plan: PlanId::parse("home").unwrap(),
            agent: AgentId::from_uuid(domain::Uuid::from_u128(1)),
            extra_tags: Vec::new(),
            label: None,
            host: Some("demo-laptop".to_owned()),
            filter: SourceFilterSpec::default(),
            deadline_budget: SignedDuration::from_hours(6),
            latest_deadline: None,
        };
        let json = serde_json::to_value(spec(JobKind::Backup(backup))).unwrap();
        let without = |field: &str| {
            let mut json = json.clone();
            let job = json["job"].as_object_mut().unwrap();
            assert!(job.remove(field).is_some(), "{field} is not in the spec");
            serde_json::from_value::<JobSpec>(json)
        };
        assert!(without("filter").is_err());
        match without("host").unwrap().job {
            JobKind::Backup(read) => assert_eq!(read.host, None),
            other => panic!("not a backup: {other:?}"),
        }
    }

    #[test]
    fn a_deadline_budget_keeps_zero_negative_and_fractions_of_a_second() {
        for budget in [
            SignedDuration::ZERO,
            SignedDuration::from_hours(-3),
            SignedDuration::from_millis(15),
            SignedDuration::from_secs(1) + SignedDuration::from_millis(500),
        ] {
            let job = FakeJobSpec {
                steps: 1,
                step_delay_ms: 0,
                warnings: Vec::new(),
                end: FakeEndSpec::Succeed,
                deadline_budget: Some(budget),
                latest_deadline: None,
            };
            let spec = spec(JobKind::Fake(job));
            assert_eq!(round_trip(&spec), spec, "budget {budget:?}");
        }
    }

    #[test]
    fn the_password_travels_as_a_plain_string_and_stays_out_of_debug() {
        let spec = spec(JobKind::Identify(repository()));
        let json: serde_json::Value = serde_json::to_value(&spec).unwrap();
        assert_eq!(json["job"]["password"], "hunter2");
        assert!(!format!("{spec:?}").contains("hunter2"));
    }

    #[test]
    fn debug_output_hides_the_password_the_url_credentials_and_the_option_values() {
        let spec = spec(JobKind::Backup(BackupJobSpec {
            repo: RepositorySpec {
                repository: "rest:https://demo:s3cr3t@nas:8000/backups".to_owned(),
                repo_hot: None,
                password: SecretValue::new("hunter2"),
                options: BTreeMap::from([
                    ("secret_access_key".to_owned(), "AKIAEXAMPLEKEY".to_owned()),
                    ("retry".to_owned(), "3".to_owned()),
                ]),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
                secrets: Vec::new(),
                id: None,
            },
            sources: vec!["/home/demo".to_owned()],
            plan: PlanId::parse("home").unwrap(),
            agent: AgentId::from_uuid(domain::Uuid::from_u128(1)),
            extra_tags: Vec::new(),
            label: None,
            host: None,
            filter: SourceFilterSpec::default(),
            deadline_budget: SignedDuration::from_hours(6),
            latest_deadline: None,
        }));
        let text = format!("{spec:?}");
        for secret in ["hunter2", "s3cr3t", "AKIAEXAMPLEKEY"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        // What helps with diagnosing stays.
        for kept in ["nas:8000", "secret_access_key", "retry", "/home/demo"] {
            assert!(text.contains(kept), "{kept} is missing: {text}");
        }
    }

    #[test]
    fn a_spec_with_secrets_round_trips_and_they_travel_as_plain_strings() {
        let mut repo = repository();
        repo.secrets = vec![SecretValue::new("tok-1"), SecretValue::new("tok-2")];
        let spec = spec(JobKind::Identify(repo));
        assert_eq!(round_trip(&spec), spec);
        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(
            json["job"]["secrets"],
            serde_json::json!(["tok-1", "tok-2"])
        );
    }

    #[test]
    fn debug_output_hides_the_secrets_but_counts_them() {
        let mut repo = repository();
        repo.repository = "rest:https://nas:8000/CANARY-ref/backups".to_owned();
        repo.secrets = vec![
            SecretValue::new("CANARY-ref"),
            SecretValue::new("CANARY-two"),
        ];
        let text = format!("{:?}", spec(JobKind::Identify(repo)));
        for secret in ["CANARY-ref", "CANARY-two"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert!(
            text.contains("nas:8000") && text.contains("backups"),
            "{text}"
        );
        assert!(text.contains(r#"secrets: ["***", "***"]"#), "{text}");
    }

    #[test]
    fn debug_output_hides_the_secrets_of_the_hot_and_cold_halves_and_keeps_what_names_them() {
        let mut repo = repository();
        repo.repo_hot = Some("rest:https://demo:hot-s3cr3t@hot.example:8000/hot".to_owned());
        repo.options_hot = BTreeMap::from([
            ("secret_access_key".to_owned(), "AKIA-HOT-KEY".to_owned()),
            ("region".to_owned(), "eu-hot-1".to_owned()),
        ]);
        repo.options_cold = BTreeMap::from([
            ("sas_token".to_owned(), "sv=COLD-TOKEN".to_owned()),
            ("region".to_owned(), "eu-cold-1".to_owned()),
        ]);
        repo.secrets = vec![SecretValue::new("canary-in-the-hot-url")];
        repo.repo_hot = repo
            .repo_hot
            .map(|hot| format!("{hot}/canary-in-the-hot-url"));
        let text = format!("{:?}", spec(JobKind::Identify(repo)));
        for secret in [
            "hot-s3cr3t",
            "AKIA-HOT-KEY",
            "sv=COLD-TOKEN",
            "eu-hot-1",
            "eu-cold-1",
            "canary-in-the-hot-url",
        ] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        for kept in [
            "rest:https://demo:",
            "@hot.example:8000/hot",
            "options_hot",
            "options_cold",
            "secret_access_key",
            "sas_token",
            "region",
        ] {
            assert!(text.contains(kept), "{kept} is gone: {text}");
        }
    }

    #[test]
    fn a_result_names_its_operation() {
        let result = WorkerEvent::Result(OpResult::Prune(PruneResult {
            repository: RepositoryId::parse(&"ab".repeat(32)).unwrap(),
            packs_marked: 3,
            packs_deleted: 2,
            packs_recovered: 1,
        }));
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["event"], "result");
        assert_eq!(json["op"], "prune");
        assert_eq!(serde_json::from_value::<WorkerEvent>(json).unwrap(), result);
    }

    #[test]
    fn a_prune_plan_names_its_own_job_and_result() {
        let job = serde_json::to_value(spec(JobKind::PrunePlan(PruneJobSpec {
            repo: repository(),
            keep_delete: SignedDuration::from_hours(144),
            keep_pack: SignedDuration::from_hours(23),
        })))
        .unwrap();
        assert_eq!(job["job"]["kind"], "prune_plan");
        let result = WorkerEvent::Result(OpResult::PrunePlan(PrunePlanResult {
            repository: RepositoryId::parse(&"ab".repeat(32)).unwrap(),
            packs_marked: 3,
            packs_deleted: 2,
            packs_recovered: 1,
            bytes_deleted: 4096,
        }));
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["op"], "prune_plan");
        assert_eq!(serde_json::from_value::<WorkerEvent>(json).unwrap(), result);
    }

    #[test]
    fn only_a_result_or_a_failure_ends_the_stream() {
        let failed = WorkerEvent::Failed {
            code: ErrorCode::OperationFailed,
            args: Vec::new(),
            detail: None,
        };
        let result = WorkerEvent::Result(OpResult::Fake { steps_completed: 0 });
        let log = WorkerEvent::Log {
            level: Level::Info,
            message: String::new(),
        };
        assert!(failed.is_final());
        assert!(result.is_final());
        assert!(!log.is_final());
        assert!(!WorkerEvent::ReadyToDelete.is_final());
    }

    /// A prune's question and the daemon's answers are one short line each,
    /// and the longest answer fits the worker's cap (decision 161).
    #[test]
    fn a_prune_asks_and_is_answered_in_one_short_line() {
        assert_eq!(
            serde_json::to_string(&WorkerEvent::ReadyToDelete).unwrap(),
            r#"{"event":"ready_to_delete"}"#
        );
        for (answer, line) in [
            (DeleteAnswer::Delete, r#"{"answer":"delete"}"#),
            (
                DeleteAnswer::DeleteNothing,
                r#"{"answer":"delete_nothing"}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&answer).unwrap(), line);
            assert!(line.len() <= MAX_ANSWER_BYTES);
            assert_eq!(serde_json::from_str::<DeleteAnswer>(line).unwrap(), answer);
        }
    }
}

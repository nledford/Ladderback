//! The engine's result as `operations.summary_json` keeps it: the app has no
//! serde, and this is the persistence format, so it is spelled out here
//! rather than taken from a type that may change with the app.
//!
//! Reading ignores fields it doesn't know, so a database written by a newer
//! version that added one can still be read; a missing field or an unknown
//! `type` is an error.

use app::ports::{
    BackupSummary, CheckSummary, DumpAnswer, EngineResult, FolderAnswer, ForgetSummary,
    IndexFindings, ProbeAnswer, PrunePlanSummary, PruneSummary, RestorePlanSummary, RestoreSummary,
    RewriteSummary, SnapshotSummary,
};
use domain::browse::FolderPage;
use domain::find::SearchAnswer;
use domain::maintenance::RepositoryStats;
use domain::planning::DataRead;
use domain::{RepositoryId, SnapshotId, Timestamp};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Summary {
    Fake {
        steps_completed: u32,
    },
    Repository {
        id: RepositoryId,
    },
    Backup {
        repository: RepositoryId,
        snapshot: SnapshotId,
        parent: Option<SnapshotId>,
        files_new: u64,
        files_changed: u64,
        files_unmodified: u64,
        /// Absent from a summary an earlier build wrote, and read as `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes_processed: Option<u64>,
        data_added: u64,
        data_added_packed: u64,
        error_count: u64,
    },
    Prune {
        repository: RepositoryId,
        packs_marked: u64,
        packs_deleted: u64,
        packs_recovered: u64,
    },
    /// A read's result, like [`Summary::Snapshots`]: a prune plan is never
    /// logged as an operation, so no row ever holds this variant either.
    PrunePlan {
        repository: RepositoryId,
        packs_marked: u64,
        packs_deleted: u64,
        packs_recovered: u64,
        bytes_deleted: u64,
    },
    Check {
        repository: RepositoryId,
        errors: u64,
        warnings: u64,
        /// What it read of the data beyond the structure, as its text
        /// (decision 184). Absent from a summary an earlier build wrote, which
        /// read only the structure, and read as that.
        #[serde(default)]
        read: DataRead,
        /// What it found of the data snapshots use that the index doesn't
        /// list (#2165). Absent from a summary an earlier build wrote, and
        /// read as none found by a walk not known to have run to its end.
        #[serde(default)]
        index_incomplete: u64,
        #[serde(default)]
        awaiting_recovery: u64,
        #[serde(default)]
        trees_walked: bool,
        /// The pack files missing it counted (#2234). Absent from a summary
        /// an earlier build wrote, and read as `None`: not counted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        packs_missing: Option<u64>,
    },
    Forget {
        repository: RepositoryId,
        removed: Vec<SnapshotId>,
    },
    Rewrite {
        repository: RepositoryId,
        created: Vec<SnapshotId>,
    },
    /// A read's result. A listing is never logged as an operation (§9), so
    /// no row ever holds this variant; the format knows it only because
    /// [`EngineResult`] does.
    Snapshots {
        snapshots: Vec<Snapshot>,
    },
    /// A read's result: a probe of a location is never logged as an
    /// operation (decision 80), so no row holds this variant either.
    Probed {
        answer: Probed,
    },
    /// A read's result: a browse of a snapshot's folder is never logged as
    /// an operation (§9), so no row holds this variant either. It keeps
    /// only how many entries the folder holds, the least the format can
    /// say of it.
    Folder {
        total: u64,
    },
    /// A read's result: a search of the snapshots is never logged as an
    /// operation (§9), so no row holds this variant either, and it keeps
    /// nothing of what the search found.
    Found,
    /// A read's result: a stats read is never logged as an operation; its
    /// readings are kept in `repo_stats` (decision 104), so no row holds this
    /// variant either.
    Stats {
        snapshots: u64,
        total_size: u64,
        stored_size: u64,
        raw_size: u64,
    },
    /// What a restore wrote (§10.4).
    Restore {
        files_restored: u64,
        files_unchanged: u64,
        folders_restored: u64,
        bytes_restored: u64,
    },
    /// A read's result: a restore's dry run is never logged as an
    /// operation, so no row holds this variant either.
    RestorePlan {
        files_added: u64,
        files_overwritten: u64,
        files_unchanged: u64,
        files_kept: u64,
        bytes_to_write: u64,
    },
    /// What a download handed over: how many bytes, all of them when it
    /// succeeded.
    Dump {
        bytes: u64,
    },
}

/// What a probe found, as the summary keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "found", rename_all = "snake_case")]
pub(crate) enum Probed {
    Holds { id: RepositoryId },
    Refused,
    NotARepository,
    PasswordNotAccepted,
}

/// One snapshot of a listing, as the summary keeps it: spelled out here
/// rather than taken from `app`, like every other part of [`Summary`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub id: SnapshotId,
    pub time: Timestamp,
    /// The offset of the clock that took it, in seconds east of UTC.
    pub offset_seconds: i32,
    pub hostname: String,
    pub label: String,
    #[serde(default)]
    pub program_version: String,
    pub tags: Vec<String>,
    pub paths: Vec<String>,
    #[serde(default)]
    pub paths_truncated: bool,
    #[serde(default)]
    pub tags_truncated: bool,
}

impl From<&EngineResult> for Summary {
    fn from(result: &EngineResult) -> Self {
        match result {
            EngineResult::Fake { steps_completed } => Self::Fake {
                steps_completed: *steps_completed,
            },
            EngineResult::Repository { id } => Self::Repository { id: id.clone() },
            EngineResult::Probed(answer) => Self::Probed {
                answer: match answer {
                    ProbeAnswer::Holds(id) => Probed::Holds { id: id.clone() },
                    ProbeAnswer::Refused => Probed::Refused,
                    ProbeAnswer::NotARepository => Probed::NotARepository,
                    ProbeAnswer::PasswordNotAccepted => Probed::PasswordNotAccepted,
                },
            },
            EngineResult::Backup(summary) => Self::Backup {
                repository: summary.repository.clone(),
                snapshot: summary.snapshot.clone(),
                parent: summary.parent.clone(),
                files_new: summary.files_new,
                files_changed: summary.files_changed,
                files_unmodified: summary.files_unmodified,
                bytes_processed: summary.bytes_processed,
                data_added: summary.data_added,
                data_added_packed: summary.data_added_packed,
                error_count: summary.error_count,
            },
            EngineResult::Prune(summary) => Self::Prune {
                repository: summary.repository.clone(),
                packs_marked: summary.packs_marked,
                packs_deleted: summary.packs_deleted,
                packs_recovered: summary.packs_recovered,
            },
            EngineResult::PrunePlan(summary) => Self::PrunePlan {
                repository: summary.repository.clone(),
                packs_marked: summary.packs_marked,
                packs_deleted: summary.packs_deleted,
                packs_recovered: summary.packs_recovered,
                bytes_deleted: summary.bytes_deleted,
            },
            EngineResult::Forget(summary) => Self::Forget {
                repository: summary.repository.clone(),
                removed: summary.removed.clone(),
            },
            EngineResult::Rewrite(summary) => Self::Rewrite {
                repository: summary.repository.clone(),
                created: summary.created.clone(),
            },
            EngineResult::Check(summary) => Self::Check {
                repository: summary.repository.clone(),
                errors: summary.errors,
                warnings: summary.warnings,
                read: summary.read,
                index_incomplete: summary.index.incomplete,
                awaiting_recovery: summary.index.awaiting_recovery,
                trees_walked: summary.index.trees_walked,
                packs_missing: summary.index.packs_missing,
            },
            EngineResult::Snapshots(snapshots) => Self::Snapshots {
                snapshots: snapshots
                    .iter()
                    .map(|s| Snapshot {
                        id: s.id.clone(),
                        time: s.time,
                        offset_seconds: s.offset.seconds(),
                        hostname: s.hostname.clone(),
                        label: s.label.clone(),
                        program_version: s.program_version.clone(),
                        tags: s.tags.clone(),
                        paths: s.paths.clone(),
                        paths_truncated: s.paths_truncated,
                        tags_truncated: s.tags_truncated,
                    })
                    .collect(),
            },
            EngineResult::Folder(answer) => Self::Folder {
                total: match answer {
                    FolderAnswer::Page(page) => page.total,
                    FolderAnswer::SnapshotUnknown | FolderAnswer::FolderUnknown => 0,
                },
            },
            EngineResult::Found(_) => Self::Found,
            EngineResult::Stats(stats) => Self::Stats {
                snapshots: stats.snapshots,
                total_size: stats.total_size,
                stored_size: stats.stored_size,
                raw_size: stats.raw_size,
            },
            EngineResult::Restore(summary) => Self::Restore {
                files_restored: summary.files_restored,
                files_unchanged: summary.files_unchanged,
                folders_restored: summary.folders_restored,
                bytes_restored: summary.bytes_restored,
            },
            EngineResult::RestorePlan(summary) => Self::RestorePlan {
                files_added: summary.files_added,
                files_overwritten: summary.files_overwritten,
                files_unchanged: summary.files_unchanged,
                files_kept: summary.files_kept,
                bytes_to_write: summary.bytes_to_write,
            },
            EngineResult::Dump(answer) => Self::Dump {
                bytes: match answer {
                    DumpAnswer::Done { bytes } => *bytes,
                    DumpAnswer::SnapshotUnknown | DumpAnswer::EntryUnknown => 0,
                },
            },
        }
    }
}

impl From<Summary> for EngineResult {
    fn from(summary: Summary) -> Self {
        match summary {
            Summary::Fake { steps_completed } => Self::Fake { steps_completed },
            Summary::Repository { id } => Self::Repository { id },
            Summary::Backup {
                repository,
                snapshot,
                parent,
                files_new,
                files_changed,
                files_unmodified,
                bytes_processed,
                data_added,
                data_added_packed,
                error_count,
            } => Self::Backup(BackupSummary {
                repository,
                snapshot,
                parent,
                files_new,
                files_changed,
                files_unmodified,
                data_added,
                data_added_packed,
                error_count,
                bytes_processed,
            }),
            Summary::Prune {
                repository,
                packs_marked,
                packs_deleted,
                packs_recovered,
            } => Self::Prune(PruneSummary {
                repository,
                packs_marked,
                packs_deleted,
                packs_recovered,
            }),
            Summary::PrunePlan {
                repository,
                packs_marked,
                packs_deleted,
                packs_recovered,
                bytes_deleted,
            } => Self::PrunePlan(PrunePlanSummary {
                repository,
                packs_marked,
                packs_deleted,
                packs_recovered,
                bytes_deleted,
            }),
            Summary::Forget {
                repository,
                removed,
            } => Self::Forget(ForgetSummary {
                repository,
                removed,
            }),
            Summary::Rewrite {
                repository,
                created,
            } => Self::Rewrite(RewriteSummary {
                repository,
                created,
            }),
            Summary::Check {
                repository,
                errors,
                warnings,
                read,
                index_incomplete,
                awaiting_recovery,
                trees_walked,
                packs_missing,
            } => Self::Check(CheckSummary {
                repository,
                errors,
                warnings,
                read,
                index: IndexFindings {
                    incomplete: index_incomplete,
                    awaiting_recovery,
                    trees_walked,
                    packs_missing,
                },
            }),
            Summary::Stats {
                snapshots,
                total_size,
                stored_size,
                raw_size,
            } => Self::Stats(RepositoryStats {
                snapshots,
                total_size,
                stored_size,
                raw_size,
            }),
            Summary::Probed { answer } => Self::Probed(match answer {
                Probed::Holds { id } => ProbeAnswer::Holds(id),
                Probed::Refused => ProbeAnswer::Refused,
                Probed::NotARepository => ProbeAnswer::NotARepository,
                Probed::PasswordNotAccepted => ProbeAnswer::PasswordNotAccepted,
            }),
            Summary::Snapshots { snapshots } => Self::Snapshots(
                snapshots
                    .into_iter()
                    .map(|s| SnapshotSummary {
                        id: s.id,
                        time: s.time,
                        // No row holds a listing (above), and an offset no
                        // clock has is read as UTC, as rustic reads a time
                        // with none.
                        offset: domain::Offset::from_seconds(s.offset_seconds)
                            .unwrap_or(domain::Offset::UTC),
                        hostname: s.hostname,
                        label: s.label,
                        program_version: s.program_version,
                        tags: s.tags,
                        paths: s.paths,
                        paths_truncated: s.paths_truncated,
                        tags_truncated: s.tags_truncated,
                    })
                    .collect(),
            ),
            // No row holds a browse (above): it reads back as the folder's
            // count, with none of its entries.
            Summary::Folder { total } => Self::Folder(FolderAnswer::Page(FolderPage {
                entries: Vec::new(),
                total,
                next: None,
            })),
            // No row holds a search (above): it reads back as one that found
            // nothing.
            Summary::Found => Self::Found(SearchAnswer {
                searched: Vec::new(),
                left_out: 0,
                matches: Vec::new(),
                stopped: None,
            }),
            Summary::Restore {
                files_restored,
                files_unchanged,
                folders_restored,
                bytes_restored,
            } => Self::Restore(RestoreSummary {
                files_restored,
                files_unchanged,
                folders_restored,
                bytes_restored,
            }),
            Summary::RestorePlan {
                files_added,
                files_overwritten,
                files_unchanged,
                files_kept,
                bytes_to_write,
            } => Self::RestorePlan(RestorePlanSummary {
                files_added,
                files_overwritten,
                files_unchanged,
                files_kept,
                bytes_to_write,
            }),
            // Only a download that handed every piece over keeps a result.
            Summary::Dump { bytes } => Self::Dump(DumpAnswer::Done { bytes }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(offset: domain::Offset) -> EngineResult {
        EngineResult::Snapshots(vec![SnapshotSummary {
            id: SnapshotId::parse(&"ab".repeat(32)).expect("a valid snapshot ID"),
            time: Timestamp::from_second(1_794_375_000).expect("an instant"),
            offset,
            hostname: "demo-host".to_owned(),
            label: String::new(),
            program_version: String::new(),
            tags: Vec::new(),
            paths: Vec::new(),
            paths_truncated: false,
            tags_truncated: false,
        }])
    }

    fn round_trip(result: &EngineResult) -> EngineResult {
        let json = serde_json::to_string(&Summary::from(result)).expect("a summary writes");
        serde_json::from_str::<Summary>(&json)
            .expect("a summary reads")
            .into()
    }

    /// A listing keeps the offset of each snapshot's clock (§16, decision
    /// 56): Chicago's, and one with seconds, as rustic records them.
    #[test]
    fn a_listing_keeps_each_snapshots_offset() {
        for seconds in [-6 * 3600, 19 * 60 + 32] {
            let result = listing(domain::Offset::from_seconds(seconds).expect("an offset"));
            assert_eq!(round_trip(&result), result);
        }
    }

    /// Every answer of a probe reads back as it was written.
    #[test]
    fn a_probes_answer_reads_back() {
        for answer in [
            ProbeAnswer::Holds(RepositoryId::parse(&"cd".repeat(32)).expect("an ID")),
            ProbeAnswer::Refused,
            ProbeAnswer::NotARepository,
            ProbeAnswer::PasswordNotAccepted,
        ] {
            let result = EngineResult::Probed(answer);
            assert_eq!(round_trip(&result), result);
        }
    }

    /// An offset no clock has (beyond ±25:59:59) is read as UTC, as rustic
    /// reads a time with none.
    #[test]
    fn an_offset_no_clock_has_is_read_as_utc() {
        let written = serde_json::to_string(&Summary::from(&listing(domain::Offset::UTC)))
            .expect("a summary writes");
        assert!(written.contains("\"offset_seconds\":0,"), "{written}");
        let json = written.replace("\"offset_seconds\":0,", "\"offset_seconds\":93600,");
        let read: EngineResult = serde_json::from_str::<Summary>(&json)
            .expect("a summary reads")
            .into();
        assert_eq!(read, listing(domain::Offset::UTC));
    }
}

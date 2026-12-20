//! A job as the worker takes it: each of `app`'s jobs mapped to its spec.

use api::WarningCode;
use app::ports::{
    DumpJob, EngineError, FakeEnd, FakeJob, ForgetJob, Job, MAX_JOB_IDS, RepositoryAccess,
    RestoreJob, RestoreTarget, RewriteJob,
};
use domain::browse::FolderPath;
use domain::execution::WarningKind;
use domain::execution::deadline::KeepPack;
use domain::planning::{BackgroundWork, GlobFile, SourceFilter};
use domain::restore::download::ArchiveFormat;

use crate::job::{
    ArchiveSpec, BackupJobSpec, BrowseJobSpec, CheckJobSpec, DumpJobSpec, FakeEndSpec, FakeJobSpec,
    FakeWarning, FindJobSpec, ForgetJobSpec, JobKind, PruneJobSpec, RepositorySpec, RestoreJobSpec,
    RestoreTargetSpec, RewriteJobSpec, SourceFilterSpec,
};

/// The background work `job` is, whose worker runs at the agent's priority
/// (§16, decision 209): what runs on its own, on a schedule or after a
/// backup, and what holds the repository's lock whoever started it. A check
/// or a forget a person starts is lowered too: it holds the lock as a
/// scheduled one does, and nobody waits on its result as they wait on a
/// restore. What a person waits for (a read, a preview, a restore, a test of
/// a repository) is `None`, and runs at the daemon's priority.
pub(crate) fn background_work(job: &Job) -> Option<BackgroundWork> {
    match job {
        Job::Backup(_) => Some(BackgroundWork::Backup),
        Job::Forget(_) | Job::Rewrite(_) | Job::Prune(_) | Job::Check(_) => {
            Some(BackgroundWork::Maintenance)
        }
        Job::Fake(_)
        | Job::Identify(_)
        | Job::Probe(_)
        | Job::Init(_)
        | Job::PrunePlan(_)
        | Job::Ls(_)
        | Job::Browse(_)
        | Job::Find(_)
        | Job::Stats(_)
        | Job::Restore(_)
        | Job::RestorePlan(_)
        | Job::Dump(_) => None,
    }
}

fn repository_spec(access: RepositoryAccess) -> RepositorySpec {
    RepositorySpec {
        repository: access.repository,
        repo_hot: access.repo_hot,
        password: access.password,
        options: access.options,
        options_hot: access.options_hot,
        options_cold: access.options_cold,
        secrets: access.secrets,
        id: access.id,
    }
}

/// A plan's source filter as the worker takes it, field for field, and
/// `left_out` to match after it.
pub(crate) fn filter_spec(filter: SourceFilter, left_out: Vec<String>) -> SourceFilterSpec {
    let SourceFilter {
        globs,
        iglobs,
        glob_files,
        iglob_files,
        git_ignore,
        no_require_git,
        custom_ignorefiles,
        exclude_if_present,
        exclude_if_xattr,
        one_file_system,
    } = filter;
    SourceFilterSpec {
        globs,
        iglobs,
        glob_files: glob_files.into_iter().map(GlobFile::into_string).collect(),
        iglob_files: iglob_files.into_iter().map(GlobFile::into_string).collect(),
        git_ignore,
        no_require_git,
        custom_ignorefiles,
        exclude_if_present,
        exclude_if_xattr,
        one_file_system,
        left_out,
    }
}

/// An entry's names from the snapshot's top, as the worker matches them
/// against the trees: its keys.
fn entry_names(entry: &FolderPath) -> Vec<String> {
    entry
        .names()
        .iter()
        .map(|name| name.as_str().to_owned())
        .collect()
}

/// A restore as the worker takes it: the entry by its keys, as a browse
/// names its folder.
fn restore_spec(job: RestoreJob) -> RestoreJobSpec {
    RestoreJobSpec {
        repo: repository_spec(job.repository),
        snapshot: job.snapshot,
        entry: entry_names(&job.entry),
        target: match job.target {
            RestoreTarget::NewFolder(path) => RestoreTargetSpec::NewFolder { path },
            RestoreTarget::InPlace => RestoreTargetSpec::InPlace,
        },
        deadline_budget: job.deadline_budget,
    }
}

/// A download's dump as the worker takes it: the entry by its keys.
fn dump_spec(job: DumpJob) -> DumpJobSpec {
    DumpJobSpec {
        repo: repository_spec(job.repository),
        snapshot: job.snapshot,
        entry: entry_names(&job.entry),
        archive: match job.format {
            ArchiveFormat::Tar => ArchiveSpec::Tar,
            ArchiveFormat::Zip => ArchiveSpec::Zip,
        },
        deadline_budget: job.deadline_budget,
    }
}

pub(super) fn job_kind(job: Job) -> Result<JobKind, EngineError> {
    // A spec names the snapshots it works on, each about 70 bytes of a
    // message that is capped: the caller splits a longer list into jobs.
    if let Job::Forget(ForgetJob { ids, .. }) | Job::Rewrite(RewriteJob { ids, .. }) = &job
        && ids.len() > MAX_JOB_IDS
    {
        return Err(EngineError::Unavailable {
            detail: format!(
                "a job names {} snapshots, over the {MAX_JOB_IDS} it takes",
                ids.len()
            ),
        });
    }
    Ok(match job {
        Job::Fake(FakeJob {
            steps,
            step_delay,
            warnings,
            end,
            deadline_budget,
        }) => JobKind::Fake(FakeJobSpec {
            steps,
            step_delay_ms: u64::try_from(step_delay.as_millis()).map_err(|_| {
                EngineError::Unavailable {
                    detail: "step delay out of range".to_owned(),
                }
            })?,
            warnings: warnings
                .into_iter()
                .map(|w| FakeWarning {
                    code: match w.kind {
                        WarningKind::SourceUnreadable => WarningCode::SourceUnreadable,
                        WarningKind::Hook => WarningCode::HookWarning,
                        WarningKind::MaintenancePartial => WarningCode::MaintenancePartial,
                        WarningKind::CheckWarning => WarningCode::CheckWarning,
                        WarningKind::CheckError => WarningCode::CheckError,
                        WarningKind::CheckPacksUnindexed => WarningCode::CheckPacksUnindexed,
                        WarningKind::CheckIndexMismatch => WarningCode::CheckIndexMismatch,
                        WarningKind::CheckPackTimeUnset => WarningCode::CheckPackTimeUnset,
                        WarningKind::RepositoryIndexIncomplete => {
                            WarningCode::RepositoryIndexIncomplete
                        }
                        WarningKind::RepositoryDataAwaitingRecovery => {
                            WarningCode::RepositoryDataAwaitingRecovery
                        }
                        WarningKind::OtherHosts => WarningCode::MaintenanceOtherHosts,
                        WarningKind::ResticLocksUnchecked => {
                            WarningCode::MaintenanceResticLocksUnchecked
                        }
                        WarningKind::LocationSkipped => WarningCode::LocationSkipped,
                        WarningKind::SecretFileReadable => WarningCode::SecretFileReadable,
                        WarningKind::SecretFileWritable => WarningCode::SecretFileWritable,
                        WarningKind::FullDiskAccessMissing => WarningCode::FullDiskAccessMissing,
                        WarningKind::DatabaseCopyNotTaken => WarningCode::DatabaseCopyNotTaken,
                        WarningKind::ParentDataReread => WarningCode::ParentDataReread,
                        WarningKind::PriorityNotLowered => WarningCode::PriorityNotLowered,
                        WarningKind::Other => WarningCode::Unknown,
                    },
                    item: w.item,
                    during: w.during,
                    detail: w.detail,
                })
                .collect(),
            end: match end {
                FakeEnd::Succeed => FakeEndSpec::Succeed,
                FakeEnd::Fail { detail } => FakeEndSpec::Fail { detail },
                FakeEnd::Exit {
                    after_steps,
                    exit_code,
                } => FakeEndSpec::Exit {
                    after_steps,
                    exit_code,
                },
            },
            deadline_budget,
            latest_deadline: None,
        }),
        Job::Identify(access) => JobKind::Identify(repository_spec(access)),
        Job::Probe(access) => JobKind::Probe(repository_spec(access)),
        Job::Init(access) => JobKind::Init(repository_spec(access)),
        Job::Ls(access) => JobKind::Ls(repository_spec(access)),
        Job::Browse(job) => JobKind::Browse(BrowseJobSpec {
            repo: repository_spec(job.repository),
            snapshot: job.snapshot,
            folder: job
                .folder
                .names()
                .iter()
                .map(|name| name.as_str().to_owned())
                .collect(),
            from: job.from,
            most: job.most,
        }),
        Job::Find(job) => JobKind::Find(FindJobSpec {
            repo: repository_spec(job.repository),
            pattern: job.pattern.as_str().to_owned(),
            plan: job.plan,
            snapshots: job.caps.snapshots(),
            matches: job.caps.matches(),
        }),
        Job::Stats(access) => JobKind::Stats(repository_spec(access)),
        Job::Restore(job) => JobKind::Restore(restore_spec(job)),
        Job::RestorePlan(job) => JobKind::RestorePlan(restore_spec(job)),
        Job::Dump(job) => JobKind::Dump(dump_spec(job)),
        Job::Backup(job) => JobKind::Backup(BackupJobSpec {
            repo: repository_spec(job.repository),
            sources: job.sources,
            plan: job.tags.plan().clone(),
            agent: job.tags.agent(),
            extra_tags: job
                .extra_tags
                .iter()
                .map(|tag| tag.as_str().to_owned())
                .collect(),
            label: job.label,
            host: job.host.map(|host| host.as_str().to_owned()),
            filter: filter_spec(job.filter, job.left_out),
            deadline_budget: job.deadline_budget,
            latest_deadline: job.latest_deadline,
        }),
        Job::Forget(job) => JobKind::Forget(ForgetJobSpec {
            repo: repository_spec(job.repository),
            ids: job.ids.iter().map(|id| id.as_str().to_owned()).collect(),
        }),
        Job::Rewrite(job) => JobKind::Rewrite(RewriteJobSpec {
            repo: repository_spec(job.repository),
            ids: job.ids.iter().map(|id| id.as_str().to_owned()).collect(),
            tags: job.tags.tags().to_vec(),
        }),
        Job::Prune(job) => JobKind::Prune(PruneJobSpec {
            repo: repository_spec(job.repository),
            keep_delete: job.keep_delete.get(),
            keep_pack: KeepPack::for_prune(job.keep_delete).get(),
        }),
        Job::PrunePlan(job) => JobKind::PrunePlan(PruneJobSpec {
            repo: repository_spec(job.repository),
            keep_delete: job.keep_delete.get(),
            keep_pack: KeepPack::for_prune(job.keep_delete).get(),
        }),
        Job::Check(job) => JobKind::Check(CheckJobSpec {
            repo: repository_spec(job.repository),
            read: job.read,
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use app::ports::Engine;
    use domain::{OperationId, Uuid};

    use super::*;
    use crate::client::WorkerEngine;
    use crate::client::test_support::access;
    use crate::job::MAX_MESSAGE_BYTES;

    /// A backup's worker steps aside as a backup, maintenance's as work that
    /// holds the lock, and what a person waits for doesn't (decision 209).
    #[test]
    fn each_kind_of_background_work_is_lowered_as_what_it_holds() {
        use app::ports::{BackupJob, CheckJob, PruneJob};
        use domain::execution::deadline::KeepDelete;
        use domain::execution::plan_tags::PlanTags;
        use domain::planning::{DataRead, SourceFilter};
        use domain::{AgentId, PlanId, SignedDuration};

        let tags = || {
            PlanTags::new(
                PlanId::parse("home").unwrap(),
                AgentId::from_uuid(Uuid::from_u128(1)),
            )
        };
        let prune = || PruneJob {
            repository: access(),
            keep_delete: KeepDelete::MIN,
        };
        let backup = Job::Backup(BackupJob {
            repository: access(),
            sources: vec!["/home/demo".to_owned()],
            tags: tags(),
            extra_tags: Vec::new(),
            label: None,
            host: None,
            filter: SourceFilter::default(),
            left_out: Vec::new(),
            deadline_budget: SignedDuration::from_hours(6),
            latest_deadline: None,
        });
        assert_eq!(background_work(&backup), Some(BackgroundWork::Backup));
        let maintenance = [
            Job::Forget(ForgetJob {
                repository: access(),
                ids: snapshot_ids(1),
            }),
            Job::Rewrite(RewriteJob {
                repository: access(),
                ids: snapshot_ids(1),
                tags: tags(),
            }),
            Job::Prune(prune()),
            Job::Check(CheckJob {
                repository: access(),
                read: DataRead::Structure,
            }),
        ];
        for job in &maintenance {
            assert_eq!(
                background_work(job),
                Some(BackgroundWork::Maintenance),
                "{:?}",
                job.kind()
            );
        }
        let waited_for = [
            Job::Identify(access()),
            Job::Probe(access()),
            Job::Init(access()),
            Job::PrunePlan(prune()),
            Job::Ls(access()),
            Job::Stats(access()),
        ];
        for job in &waited_for {
            assert_eq!(background_work(job), None, "{job:?}");
        }
    }

    /// Every prune and prune preview leaves the packs of the longest backup
    /// its `keep-delete` lets run, and that backup's margin: the default's
    /// for a longer one, as a prune a person starts keeps the default
    /// (#2186, #2185).
    #[test]
    fn a_prune_and_its_preview_keep_packs_younger_than_the_longest_backup() {
        use app::ports::PruneJob;
        use domain::SignedDuration;
        use domain::execution::deadline::KeepDelete;

        let hours = SignedDuration::from_hours;
        for (keep_delete, keep_pack) in [
            (KeepDelete::MIN, hours(23)),
            (KeepDelete::new(hours(36)).unwrap(), hours(36)),
            (KeepDelete::DEFAULT, hours(144)),
            (KeepDelete::new(hours(240)).unwrap(), hours(144)),
        ] {
            let prune = || PruneJob {
                repository: access(),
                keep_delete,
            };
            for job in [Job::Prune(prune()), Job::PrunePlan(prune())] {
                let (JobKind::Prune(spec) | JobKind::PrunePlan(spec)) = job_kind(job).unwrap()
                else {
                    panic!("not a prune");
                };
                assert_eq!(spec.keep_pack, keep_pack, "{keep_delete:?}");
                assert_eq!(spec.keep_delete, keep_delete.get());
            }
        }
    }

    /// The worker's watchdog enforces the latest a backup's deadline comes as
    /// the daemon does, so the spec carries it (I3, decision 257).
    #[test]
    fn a_backups_latest_deadline_goes_to_the_worker() {
        use app::ports::BackupJob;
        use domain::execution::plan_tags::PlanTags;
        use domain::planning::SourceFilter;
        use domain::{AgentId, PlanId, SignedDuration, Timestamp};

        let latest = Timestamp::from_second(1_800_000_000).unwrap();
        for sent in [None, Some(latest)] {
            let job = Job::Backup(BackupJob {
                repository: access(),
                sources: vec!["/home/demo".to_owned()],
                tags: PlanTags::new(
                    PlanId::parse("home").unwrap(),
                    AgentId::from_uuid(Uuid::from_u128(1)),
                ),
                extra_tags: Vec::new(),
                label: None,
                host: None,
                filter: SourceFilter::default(),
                left_out: Vec::new(),
                deadline_budget: SignedDuration::from_hours(6),
                latest_deadline: sent,
            });
            let JobKind::Backup(spec) = job_kind(job).unwrap() else {
                panic!("not a backup");
            };
            assert_eq!(spec.latest_deadline, sent);
        }
    }

    fn snapshot_ids(count: usize) -> Vec<domain::SnapshotId> {
        (0..count)
            .map(|n| domain::SnapshotId::parse(&format!("{n:064x}")).unwrap())
            .collect()
    }

    #[test]
    fn a_forget_of_the_most_one_job_may_name_fits_one_message_with_room_to_spare() {
        let job = Job::Forget(app::ports::ForgetJob {
            repository: access(),
            ids: snapshot_ids(app::ports::MAX_JOB_IDS),
        });
        let spec = serde_json::to_vec(&job_kind(job).unwrap()).unwrap();
        assert!(
            spec.len() < MAX_MESSAGE_BYTES / 2,
            "{} bytes for {} IDs",
            spec.len(),
            app::ports::MAX_JOB_IDS
        );
    }

    #[tokio::test]
    async fn a_forget_or_rewrite_naming_more_than_a_job_takes_is_refused_before_a_worker_starts() {
        let too_many = snapshot_ids(app::ports::MAX_JOB_IDS + 1);
        let forget = Job::Forget(app::ports::ForgetJob {
            repository: access(),
            ids: too_many.clone(),
        });
        let rewrite = Job::Rewrite(app::ports::RewriteJob {
            repository: access(),
            ids: too_many,
            tags: domain::execution::plan_tags::PlanTags::new(
                domain::PlanId::parse("home").unwrap(),
                domain::AgentId::from_uuid(Uuid::from_u128(1)),
            ),
        });
        // A program that can't start, so only the check before spawning can
        // produce the message.
        let engine = WorkerEngine::new("/nonexistent/ladderback-worker", ["worker"]);
        for job in [forget, rewrite] {
            let error = engine
                .run(OperationId::from_uuid(Uuid::from_u128(1)), job)
                .await
                .err()
                .expect("a job naming too many snapshots is refused");
            assert_matches!(
                &error,
                EngineError::Unavailable { detail } if detail.contains(&app::ports::MAX_JOB_IDS.to_string()),
                "the error should name the limit: {error:?}"
            );
        }
    }
}

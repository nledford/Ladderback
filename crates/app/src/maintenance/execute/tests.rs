use super::*;
use std::collections::BTreeMap;

use domain::secrets::SecretValue;
use domain::{AgentId, Timestamp, Uuid};

use crate::ports::{ForgetSummary, RewriteSummary};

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

fn ids(count: usize) -> Vec<SnapshotId> {
    (0..count)
        .map(|n| SnapshotId::parse(&format!("{n:064x}")).expect("a snapshot ID"))
        .collect()
}

fn forget(count: usize) -> Job {
    Job::Forget(ForgetJob {
        repository: access(),
        ids: ids(count),
    })
}

fn sizes(jobs: &[Job]) -> Vec<usize> {
    jobs.iter()
        .map(|job| match job {
            Job::Forget(job) => job.ids.len(),
            Job::Rewrite(job) => job.ids.len(),
            _ => 0,
        })
        .collect()
}

#[test]
fn a_forget_at_the_limit_of_one_job_stays_one_job() {
    assert_eq!(sizes(&split(forget(MAX_JOB_IDS))), [MAX_JOB_IDS]);
    assert_eq!(sizes(&split(forget(1))), [1]);
}

#[test]
fn a_forget_naming_no_snapshot_still_runs_as_one_job() {
    assert_eq!(sizes(&split(forget(0))), [0]);
}

#[test]
fn a_forget_one_past_the_limit_runs_as_two_jobs_in_order() {
    let jobs = split(forget(MAX_JOB_IDS + 1));
    assert_eq!(sizes(&jobs), [MAX_JOB_IDS, 1]);
    let named: Vec<SnapshotId> = jobs
        .iter()
        .flat_map(|job| match job {
            Job::Forget(job) => job.ids.clone(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(named, ids(MAX_JOB_IDS + 1), "every one once, in order");
}

#[test]
fn a_rewrite_past_the_limit_splits_with_the_same_tags_in_each_job() {
    let tags = PlanTags::new(
        PlanId::parse("home").expect("a plan ID"),
        AgentId::from_uuid(Uuid::from_u128(1)),
    );
    let jobs = split(Job::Rewrite(RewriteJob {
        repository: access(),
        ids: ids(2 * MAX_JOB_IDS + 3),
        tags: tags.clone(),
    }));
    assert_eq!(sizes(&jobs), [MAX_JOB_IDS, MAX_JOB_IDS, 3]);
    assert!(
        jobs.iter()
            .all(|job| matches!(job, Job::Rewrite(job) if job.tags == tags))
    );
}

#[test]
fn a_rewrite_splits_at_the_same_limit_as_a_forget() {
    let tags = PlanTags::new(
        PlanId::parse("home").expect("a plan ID"),
        AgentId::from_uuid(Uuid::from_u128(1)),
    );
    let rewrite = |count: usize| {
        Job::Rewrite(RewriteJob {
            repository: access(),
            ids: ids(count),
            tags: tags.clone(),
        })
    };
    assert_eq!(sizes(&split(rewrite(MAX_JOB_IDS))), [MAX_JOB_IDS]);
    assert_eq!(sizes(&split(rewrite(MAX_JOB_IDS + 1))), [MAX_JOB_IDS, 1]);
    assert_eq!(sizes(&split(rewrite(0))), [0]);
}

fn running() -> Operation {
    let mut operation = Operation::queue(
        OperationId::from_uuid(Uuid::from_u128(1)),
        domain::execution::OperationKind::Forget,
        Trigger::Manual,
        domain::execution::Target {
            plan: None,
            repository: None,
        },
        Timestamp::UNIX_EPOCH,
    );
    operation
        .start(Timestamp::UNIX_EPOCH)
        .expect("a queued operation starts");
    operation
}

#[test]
fn a_run_that_ends_after_some_jobs_says_how_many_snapshots_they_did() {
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let mut forgot = running();
    note_partial(&mut forgot, Some(&removed(&repository, ids(3))), 12);
    let [warning] = forgot.warnings() else {
        panic!("one warning: {:?}", forgot.warnings());
    };
    assert_eq!(warning.kind, WarningKind::MaintenancePartial);
    assert_eq!(warning.during, "forget");
    assert_eq!(warning.detail, "3/12");
    let mut adopted = running();
    let created = EngineResult::Rewrite(RewriteSummary {
        repository,
        created: ids(2),
    });
    note_partial(&mut adopted, Some(&created), 7);
    let [warning] = adopted.warnings() else {
        panic!("one warning: {:?}", adopted.warnings());
    };
    assert_eq!(warning.kind, WarningKind::MaintenancePartial);
    assert_eq!(warning.during, "adopt");
    assert_eq!(warning.detail, "2/7");
}

#[test]
fn a_run_that_ends_before_any_job_finished_has_nothing_to_say() {
    let mut operation = running();
    note_partial(&mut operation, None, 12);
    assert!(operation.warnings().is_empty());
}

#[test]
fn a_job_names_the_snapshots_it_acts_on_and_a_prune_names_none() {
    let tags = PlanTags::new(
        PlanId::parse("home").expect("a plan ID"),
        AgentId::from_uuid(Uuid::from_u128(1)),
    );
    assert_eq!(names(&forget(3)), 3);
    assert_eq!(
        names(&Job::Rewrite(RewriteJob {
            repository: access(),
            ids: ids(4),
            tags,
        })),
        4
    );
    assert_eq!(
        names(&Job::Prune(PruneJob {
            repository: access(),
            keep_delete: default_keep_delete(),
        })),
        0
    );
}

#[test]
fn a_job_that_names_no_snapshots_is_never_split() {
    let prune = Job::Prune(PruneJob {
        repository: access(),
        keep_delete: default_keep_delete(),
    });
    assert_eq!(split(prune.clone()), [prune]);
}

fn removed(repository: &RepositoryId, ids: Vec<SnapshotId>) -> EngineResult {
    EngineResult::Forget(ForgetSummary {
        repository: repository.clone(),
        removed: ids,
    })
}

#[test]
fn the_results_of_several_forget_jobs_merge_in_order() {
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let all = ids(4);
    let first = removed(&repository, all[..3].to_vec());
    let second = removed(&repository, all[3..].to_vec());
    assert_eq!(merge(Some(first), second), removed(&repository, all));
}

#[test]
fn the_results_of_several_rewrite_jobs_merge_in_order() {
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let all = ids(4);
    let created = |ids: Vec<SnapshotId>| {
        EngineResult::Rewrite(RewriteSummary {
            repository: repository.clone(),
            created: ids,
        })
    };
    assert_eq!(
        merge(Some(created(all[..1].to_vec())), created(all[1..].to_vec())),
        created(all)
    );
}

#[test]
fn the_first_result_stands_alone() {
    let repository = RepositoryId::parse(&"07".repeat(32)).expect("a repository ID");
    let only = removed(&repository, ids(2));
    assert_eq!(merge(None, only.clone()), only);
}

#[test]
fn a_manual_prune_keeps_packs_marked_for_six_days() {
    assert_eq!(
        default_keep_delete().get(),
        SignedDuration::from_hours(24 * 6),
        "just under the weekly prune interval (decision 9)"
    );
}

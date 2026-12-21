//! Result translation for maintenance jobs.

use app::ports::EngineResult;
use app::ports::{
    CheckSummary, ForgetSummary, IndexFindings, PrunePlanSummary, PruneSummary, RewriteSummary,
};
use domain::maintenance::RepositoryStats;

pub(super) fn rewrite(r: crate::job::RewriteResult) -> EngineResult {
    EngineResult::Rewrite(RewriteSummary {
        repository: r.repository,
        created: r.created,
    })
}

pub(super) fn forget(r: crate::job::ForgetResult) -> EngineResult {
    EngineResult::Forget(ForgetSummary {
        repository: r.repository,
        removed: r.removed,
    })
}

pub(super) fn prune(r: crate::job::PruneResult) -> EngineResult {
    EngineResult::Prune(PruneSummary {
        repository: r.repository,
        packs_marked: r.packs_marked,
        packs_deleted: r.packs_deleted,
        packs_recovered: r.packs_recovered,
    })
}

pub(super) fn prune_plan(r: crate::job::PrunePlanResult) -> EngineResult {
    EngineResult::PrunePlan(PrunePlanSummary {
        repository: r.repository,
        packs_marked: r.packs_marked,
        packs_deleted: r.packs_deleted,
        packs_recovered: r.packs_recovered,
        bytes_deleted: r.bytes_deleted,
    })
}

pub(super) fn check(r: crate::job::CheckResult) -> EngineResult {
    EngineResult::Check(CheckSummary {
        read: r.read,
        repository: r.repository,
        errors: r.errors,
        warnings: r.warnings,
        index: IndexFindings {
            incomplete: r.index_incomplete,
            awaiting_recovery: r.awaiting_recovery,
            trees_walked: r.trees_walked,
            packs_missing: Some(r.packs_missing),
        },
    })
}

pub(super) fn stats(r: crate::job::StatsResult) -> EngineResult {
    EngineResult::Stats(RepositoryStats {
        snapshots: r.snapshots,
        total_size: r.total_size,
        stored_size: r.stored_size,
        raw_size: r.raw_size,
    })
}

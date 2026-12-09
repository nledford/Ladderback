//! Result translation for restore jobs.

use app::ports::EngineResult;
use app::ports::{RestorePlanSummary, RestoreSummary};

pub(super) fn restore(r: crate::job::RestoreResult) -> EngineResult {
    EngineResult::Restore(RestoreSummary {
        files_restored: r.files_restored,
        files_unchanged: r.files_unchanged,
        folders_restored: r.folders_restored,
        bytes_restored: r.bytes_restored,
    })
}

pub(super) fn restore_plan(r: crate::job::RestorePlanResult) -> EngineResult {
    EngineResult::RestorePlan(RestorePlanSummary {
        files_added: r.files_added,
        files_overwritten: r.files_overwritten,
        files_unchanged: r.files_unchanged,
        files_kept: r.files_kept,
        bytes_to_write: r.bytes_to_write,
    })
}

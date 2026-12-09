//! Result translation for backup jobs.

use app::ports::BackupSummary;
use app::ports::EngineResult;

pub(super) fn backup(r: crate::job::BackupResult) -> EngineResult {
    EngineResult::Backup(BackupSummary {
        repository: r.repository,
        snapshot: r.snapshot,
        parent: r.parent,
        files_new: r.files_new,
        files_changed: r.files_changed,
        files_unmodified: r.files_unmodified,
        bytes_processed: Some(r.bytes_processed),
        data_added: r.data_added,
        data_added_packed: r.data_added_packed,
        error_count: r.error_count,
    })
}

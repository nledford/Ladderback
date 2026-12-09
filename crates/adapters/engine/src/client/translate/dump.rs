//! Dump result translation.

use app::ports::{DumpAnswer, EngineResult};

use crate::job::DumpResult;

pub(super) fn translate(result: DumpResult) -> EngineResult {
    EngineResult::Dump(match result {
        DumpResult::Done { bytes } => DumpAnswer::Done { bytes },
        DumpResult::SnapshotUnknown => DumpAnswer::SnapshotUnknown,
        DumpResult::EntryUnknown => DumpAnswer::EntryUnknown,
    })
}

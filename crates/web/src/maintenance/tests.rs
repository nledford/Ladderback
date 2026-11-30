//! Tests of the decisions behind the Snapshots page's maintenance (technical
//! design §4.4), one file for each module they test, and the helpers more
//! than one of them shares.

use api::{
    OperationDetailDto, OperationResultDto, OperationSummaryDto, OperationWarningDto, SnapshotDto,
    WarningCode,
};

use super::{end::*, follow::*, groups::*, panel::*, request::*, review::*, standing::*};

mod end;
mod follow;
mod groups;
mod panel;
mod request;
mod review;
mod standing;

fn snapshot(n: u8) -> SnapshotDto {
    SnapshotDto::new(
        format!("{n:02x}").repeat(32),
        "2026-05-01T10:00:00Z".to_owned(),
        "laptop".to_owned(),
        String::new(),
        vec!["ladderback-plan:home".to_owned()],
        vec!["/home".to_owned()],
    )
    .expect("a valid snapshot")
}

/// An operation of `kind` that is `status`, with `result`.
fn summary(kind: &str, status: &str, result: Option<OperationResultDto>) -> OperationSummaryDto {
    OperationSummaryDto {
        id: "01a1c74a-2d40-7288-86c8-04ba8db8aa1a".to_owned(),
        plan: "home".to_owned(),
        kind: kind.to_owned(),
        status: status.to_owned(),
        queued_at: "2026-11-09T10:00:00Z".to_owned(),
        started_at: None,
        finished_at: None,
        warning_codes: Vec::new(),
        failure_code: None,
        failure: None,
        result,
        repository: Some("demo".to_owned()),
        locations: Vec::new(),
        entry: None,
        restored_to: None,
    }
}

/// A check's result that counts `errors` and `warnings`.
fn checked(errors: u64, warnings: u64) -> Option<OperationResultDto> {
    Some(OperationResultDto::Check {
        errors,
        warnings,
        duration_ms: 1_000,
    })
}

/// A warning with `code` and `detail`, as a check records one.
fn found(code: WarningCode, detail: &str) -> OperationWarningDto {
    OperationWarningDto {
        code,
        item: None,
        during: "check".to_owned(),
        detail: detail.to_owned(),
    }
}

/// An ended check whose result counts `errors` and `warnings`, and which
/// recorded `recorded`.
fn ended_check(
    errors: u64,
    warnings: u64,
    recorded: Vec<OperationWarningDto>,
) -> OperationDetailDto {
    OperationDetailDto {
        operation: summary(
            "check",
            "succeeded-with-warnings",
            checked(errors, warnings),
        ),
        warnings: recorded,
    }
}

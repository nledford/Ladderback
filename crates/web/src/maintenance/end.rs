//! How the end of a maintenance run is announced, and what the page lists of
//! what a check found (technical design §4.4).

use api::{
    IndexFinding, MsgArg, OperationDetailDto, OperationResultDto, OperationSummaryDto, PackFinding,
    WarningCode,
};

use super::request::Kind;
use crate::announcer::Politeness;

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Finished,
    /// A check ran to its end and found something: `errors` errors (damage,
    /// or a part it could not read) and `warnings` things to tidy, as its
    /// result counts them.
    Found {
        errors: u64,
        warnings: u64,
    },
    Canceled,
    Failed,
}

/// What an end of a maintenance run is announced as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct End {
    pub(crate) kind: Kind,
    pub(crate) outcome: Outcome,
    pub(crate) politeness: Politeness,
}

impl End {
    /// The end of a `kind` run whose operation status is `status`: only a
    /// failure is assertive.
    pub(crate) fn of(kind: Kind, status: &str) -> End {
        let outcome = match status {
            "failed" => Outcome::Failed,
            "cancelled" => Outcome::Canceled,
            _ => Outcome::Finished,
        };
        End::told(kind, outcome)
    }

    /// The end of a `kind` run as its ended `operation` reads: by its status,
    /// but for a check that ran to its end and found something, which is
    /// told by how much of each it found, and assertively when any of it is an
    /// error.
    pub(crate) fn read(kind: Kind, operation: &OperationSummaryDto) -> End {
        let end = End::of(kind, &operation.status);
        match (end.outcome, operation.result.as_ref()) {
            (
                Outcome::Finished,
                Some(&OperationResultDto::Check {
                    errors, warnings, ..
                }),
            ) if errors > 0 || warnings > 0 => End::told(kind, Outcome::Found { errors, warnings }),
            _ => end,
        }
    }

    /// How an `outcome` is announced: a failure and errors a check found are
    /// assertive, the rest polite.
    fn told(kind: Kind, outcome: Outcome) -> End {
        let politeness = match outcome {
            Outcome::Failed => Politeness::Assertive,
            Outcome::Found { errors, .. } if errors > 0 => Politeness::Assertive,
            Outcome::Found { .. } | Outcome::Canceled | Outcome::Finished => Politeness::Polite,
        };
        End {
            kind,
            outcome,
            politeness,
        }
    }
}

/// How many of what a check found the page lists; the rest is counted.
pub(crate) const MAX_LISTED_FINDINGS: usize = 20;

/// One thing a check found, as its operation recorded it: its code, and
/// either the arguments of a finding Ladderback words ([`api::PackFinding`])
/// or rustic's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) code: WarningCode,
    /// The arguments its message reads, for a finding Ladderback words;
    /// empty otherwise.
    pub(crate) args: Vec<(&'static str, MsgArg)>,
    /// rustic's own words, for a finding Ladderback doesn't word.
    pub(crate) detail: Option<String>,
}

impl Finding {
    /// Whether a check's warning of `code` is an error (`Some(true)`) or a
    /// thing to tidy; `None` for a warning that is no finding.
    fn is_error(code: WarningCode) -> Option<bool> {
        match code {
            WarningCode::CheckError
            | WarningCode::CheckIndexMismatch
            | WarningCode::CheckPackTimeUnset
            | WarningCode::RepositoryIndexIncomplete
            | WarningCode::RepositoryDataAwaitingRecovery => Some(true),
            WarningCode::CheckWarning | WarningCode::CheckPacksUnindexed => Some(false),
            _ => None,
        }
    }

    /// The finding a check's warning of `code`, an error when `error`,
    /// records in `detail`. A finding Ladderback words whose detail doesn't
    /// read, as when a secret's mask changed it, is told as its level's
    /// finding in the words recorded, not as a message missing its
    /// arguments.
    fn of(code: WarningCode, error: bool, detail: &str) -> Finding {
        if let Some(index) = IndexFinding::parse(code, detail) {
            return Finding {
                code,
                args: index.args(),
                detail: (!index.first.is_empty()).then_some(index.first),
            };
        }
        match PackFinding::parse(code, detail) {
            Some(worded) => Finding {
                code,
                args: worded.args(),
                detail: None,
            },
            None => Finding {
                code: if error {
                    WarningCode::CheckError
                } else {
                    WarningCode::CheckWarning
                },
                args: Vec::new(),
                detail: Some(detail.to_owned()),
            },
        }
    }
}

/// What the page lists of what a check found, and how many more it found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Findings {
    pub(crate) listed: Vec<Finding>,
    pub(crate) more: u64,
}

impl Findings {
    /// What an ended check's `detail` lists of what it found: the errors
    /// first, then the things to tidy, each in the order found, at most
    /// [`MAX_LISTED_FINDINGS`]; `more` is how many more its result counts.
    /// Nothing for a run that is not a check.
    pub(crate) fn of(detail: &OperationDetailDto) -> Findings {
        let Some(&OperationResultDto::Check {
            errors, warnings, ..
        }) = detail.operation.result.as_ref()
        else {
            return Findings::default();
        };
        let of_level = |error: bool| {
            detail
                .warnings
                .iter()
                .filter(move |warning| Finding::is_error(warning.code) == Some(error))
                .map(move |warning| Finding::of(warning.code, error, &warning.detail))
        };
        let listed: Vec<Finding> = of_level(true)
            .chain(of_level(false))
            .take(MAX_LISTED_FINDINGS)
            .collect();
        let found = errors.saturating_add(warnings);
        let more = found.saturating_sub(u64::try_from(listed.len()).unwrap_or(u64::MAX));
        Findings { listed, more }
    }
}

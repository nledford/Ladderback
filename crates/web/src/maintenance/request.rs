//! The requests of the Snapshots page's maintenance (technical design §4.4):
//! what each button's request carries, the route each goes to, what a
//! start's answer names, and what an answer or a refusal says of the page.

use api::{AdoptionFromDto, ErrorCode, MaintenanceRequestDto};

use crate::backend::queued;

/// What a maintenance run does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Forget,
    Prune,
    Check,
    Adopt,
}

impl Kind {
    /// The kind text a request carries.
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Forget => "forget",
            Self::Prune => "prune",
            Self::Check => "check",
            Self::Adopt => "adopt",
        }
    }

    /// The kind a request's text names; the exact lower-case text only.
    #[cfg(test)]
    pub(crate) fn of(text: &str) -> Option<Kind> {
        match text {
            "forget" => Some(Self::Forget),
            "prune" => Some(Self::Prune),
            "check" => Some(Self::Check),
            "adopt" => Some(Self::Adopt),
            _ => None,
        }
    }
}

/// The request that starts or previews `kind`: its kind text and nothing
/// else. An adoption names its plan and group, so it has [`adoption`].
pub(crate) fn request(kind: Kind) -> MaintenanceRequestDto {
    MaintenanceRequestDto {
        kind: kind.wire().to_owned(),
        into: None,
        from: None,
        selection: None,
    }
}

/// The request that adopts the group `from` into the plan `into`.
pub(crate) fn adoption(into: &str, from: AdoptionFromDto) -> MaintenanceRequestDto {
    MaintenanceRequestDto {
        into: Some(into.to_owned()),
        from: Some(from),
        ..request(Kind::Adopt)
    }
}

/// The route that reads a repository's history, grouped by owner.
pub(crate) fn groups_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/groups")
}

/// The route that previews a maintenance run.
pub(crate) fn preview_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/maintenance/preview")
}

/// The route that starts a maintenance run.
pub(crate) fn start_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/maintenance")
}

/// What a maintenance start answers: the operation's ID and its status,
/// `queued` while it waits for its turn.
#[derive(serde::Deserialize)]
struct Started {
    operation: String,
    status: String,
}

/// The operation a maintenance start's answer names, and whether it waits
/// for its turn; `None` for an answer that isn't one.
pub(crate) fn started_run(answer: &str) -> Option<(String, bool)> {
    let started = serde_json::from_str::<Started>(answer).ok()?;
    let waiting = queued(&started.status);
    Some((started.operation, waiting))
}

/// The route that turns maintenance of a repository from this agent on or
/// off.
pub(crate) fn maintainer_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/maintainer")
}

/// The switch asks for the opposite of the state captured when it opened.
pub(crate) fn switch_request(maintained: bool) -> api::MaintainerDto {
    api::MaintainerDto {
        maintain_here: !maintained,
    }
}

/// The route that reads a run's operation: its status says how far it is.
pub(crate) fn operation_path(operation: &str) -> String {
    format!("/api/v1/operations/{operation}")
}

/// The route that asks a run to stop.
pub(crate) fn cancel_path(operation: &str) -> String {
    format!("/api/v1/operations/{operation}/cancel")
}

/// Whether a refusal of a preview or a start says that what the page shows
/// is out of date: another run holds the repository, or the history changed
/// after the review. The page reads the history again, so that what it shows
/// is what the next review would be about.
pub(crate) fn rereads(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::MaintenanceBusy | ErrorCode::MaintenanceSelectionChanged
    )
}

/// Whether the page says it cannot reach the daemon after a request: any
/// answer, a refusal too, says it can, and heals what an earlier silence
/// broke; only no answer says it cannot.
pub(crate) fn unreachable_after(answered: bool) -> bool {
    !answered
}

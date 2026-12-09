//! Probe result translation.

use app::ports::{EngineResult, ProbeAnswer};

use crate::job::ProbeResult;

pub(super) fn translate(found: ProbeResult) -> EngineResult {
    EngineResult::Probed(match found {
        ProbeResult::Holds { id } => ProbeAnswer::Holds(id),
        ProbeResult::Refused => ProbeAnswer::Refused,
        ProbeResult::NotARepository => ProbeAnswer::NotARepository,
        ProbeResult::PasswordNotAccepted => ProbeAnswer::PasswordNotAccepted,
    })
}

//! The machine's side of pairing, as `ladderback pair` and `hub-status` take
//! it at the terminal and the machine's web UI takes it over HTTP (§16,
//! decisions 120 and 121; #1849): each failure to pair or to connect as the
//! error code and arguments a person reads it with, so both say a failure
//! the same way.

use api::{ErrorCode, MsgArg};
use domain::Timestamp;
use domain::fleet::{Fingerprint, RouteRefused, WelcomeRefused};

use super::agent::{AgentPairingError, ChallengeRefused};
use super::client::PairFailure;
use super::connection::ConnectFailure;
use crate::ports::LinkError;

/// A failure as a person reads it: its error code, the arguments the code's
/// message takes, and the system's own words, when it gave some. An HTTP
/// route answers it as `api::ErrorDto::new(code, args, detail)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: ErrorCode,
    pub args: Vec<(&'static str, MsgArg)>,
    pub detail: Option<String>,
}

impl Refusal {
    /// A refusal of `code`, with no arguments and no detail.
    const fn of(code: ErrorCode) -> Self {
        Self {
            code,
            args: Vec::new(),
            detail: None,
        }
    }
}

impl PairFailure {
    /// What `pair` says this failure with, the token's hub at `address`.
    /// Nothing names anything of the token but its address (I4).
    pub fn refusal(&self, address: &str) -> Refusal {
        let at = |code, detail| Refusal {
            code,
            args: vec![("address", text(address))],
            detail,
        };
        let lost = || Refusal::of(ErrorCode::HubConnectionLost);
        match self {
            Self::Route(RouteRefused::PlainOffLoopback) => Refusal::of(ErrorCode::PlainAddress),
            Self::Route(RouteRefused::Malformed) => at(ErrorCode::HubUnreachable, None),
            Self::Link(LinkError::Unreachable { detail }) => {
                at(ErrorCode::HubUnreachable, Some(detail.clone()))
            }
            Self::Link(LinkError::PinMismatch) => at(ErrorCode::HubPinMismatch, None),
            Self::Link(LinkError::Untrusted { detail }) => {
                at(ErrorCode::HubUntrusted, Some(detail.clone()))
            }
            Self::Link(LinkError::TlsRefused { detail }) => {
                at(ErrorCode::HubTlsRefused, Some(detail.clone()))
            }
            Self::Link(LinkError::Closed {
                reason: Some(reason),
            }) => {
                // Before its proof, a peer names only what it can't serve:
                // any other reason would show advice nothing backs.
                wire_code(reason)
                    .filter(|code| *code == ErrorCode::BindingUnavailable)
                    .map_or_else(lost, Refusal::of)
            }
            Self::Link(LinkError::Closed { reason: None } | LinkError::Unreadable)
            | Self::OutOfTurn
            | Self::Pairing(AgentPairingError::Unsigned) => lost(),
            Self::Pairing(AgentPairingError::HubKeyMismatch) => {
                Refusal::of(ErrorCode::HubKeyMismatch)
            }
            Self::Pairing(AgentPairingError::HubProofInvalid) => {
                Refusal::of(ErrorCode::HubProofInvalid)
            }
            Self::Pairing(AgentPairingError::BindingUnavailable) => {
                Refusal::of(ErrorCode::BindingUnavailable)
            }
            Self::Pairing(AgentPairingError::Refused(refusal)) => Refusal {
                code: api::sync::refusal_code(refusal.code.as_str()),
                args: refusal.holder.as_ref().map_or_else(Vec::new, |holder| {
                    vec![
                        ("hostname", text(holder.hostname.as_str())),
                        ("last_seen", text(when(holder.last_seen.seconds()))),
                    ]
                }),
                detail: None,
            },
            Self::Pairing(AgentPairingError::PinnedToAnotherHub { pinned, token }) => Refusal {
                code: ErrorCode::PinnedToAnotherHub,
                args: vec![
                    ("pinned", text(Fingerprint::of_key(pinned))),
                    ("token", text(Fingerprint::of_key(token))),
                ],
                detail: None,
            },
            Self::Pairing(other) => Refusal {
                code: ErrorCode::Unknown,
                args: Vec::new(),
                detail: Some(format!("{other:?}")),
            },
        }
    }
}

impl ConnectFailure {
    /// What `hub-status` says this failure with, the hub at `address` the
    /// first tried. Nothing names anything of the pin but its address.
    pub fn refusal(&self, address: &str) -> Refusal {
        match self {
            Self::Route(route) => PairFailure::Route(*route).refusal(address),
            Self::Link(LinkError::Closed {
                reason: Some(reason),
            }) if wire_code(reason) == Some(ErrorCode::BindingUnavailable) => {
                Refusal::of(ErrorCode::BindingUnavailable)
            }
            Self::Link(LinkError::Closed { .. } | LinkError::Unreadable)
            | Self::OutOfTurn
            | Self::Unsigned
            | Self::Welcome(WelcomeRefused::Expiry | WelcomeRefused::Protocols) => {
                Refusal::of(ErrorCode::HubLinkLost)
            }
            Self::Link(link) => PairFailure::Link(link.clone()).refusal(address),
            Self::Challenge(ChallengeRefused::HubKeyMismatch) => {
                Refusal::of(ErrorCode::HubKeyMismatch)
            }
            Self::Challenge(ChallengeRefused::HubProofInvalid) => {
                Refusal::of(ErrorCode::HubProofInvalid)
            }
            Self::Challenge(ChallengeRefused::BindingUnavailable) => {
                Refusal::of(ErrorCode::BindingUnavailable)
            }
            Self::Challenge(ChallengeRefused::NoCommonHandshake)
            | Self::Welcome(WelcomeRefused::NoCommonProtocol) => {
                Refusal::of(ErrorCode::ProtocolOutOfDate)
            }
            Self::Welcome(WelcomeRefused::GenerationLower) => {
                Refusal::of(ErrorCode::GenerationLower)
            }
            // A hub refuses a proof only as `proof-refused`, a second
            // computer under the ID as `identity-conflict`, and a removed
            // machine as `machine-removed`; any other code, pairing's among
            // them, would show advice for something else.
            Self::Refused(refusal) => match api::sync::refusal_code(refusal.code.as_str()) {
                code @ (ErrorCode::ProofRefused
                | ErrorCode::IdentityConflict
                | ErrorCode::MachineRemoved) => Refusal::of(code),
                _ => Refusal {
                    code: ErrorCode::HubLinkLost,
                    args: Vec::new(),
                    detail: Some(refusal.code.as_str().to_owned()),
                },
            },
            Self::NotPaired
            | Self::PinFull
            | Self::Identity(_)
            | Self::Signing(_)
            | Self::Random(_) => Refusal {
                code: ErrorCode::Unknown,
                args: Vec::new(),
                detail: Some(format!("{self:?}")),
            },
        }
    }

    /// Whether the hub didn't prove the key this machine pinned. Such a
    /// failure is said in words of its own rather than its code's, whose
    /// advice to pair again can't be followed while the machine holds that
    /// pin.
    pub const fn hub_unproved(&self) -> bool {
        matches!(
            self,
            Self::Challenge(ChallengeRefused::HubKeyMismatch | ChallengeRefused::HubProofInvalid)
        )
    }
}

/// The error code a hub's wire name names, if this build knows it.
fn wire_code(name: &str) -> Option<ErrorCode> {
    serde_json::from_value(serde_json::Value::String(name.to_owned()))
        .ok()
        .filter(|code| *code != ErrorCode::Unknown)
}

/// A moment as `pair` shows it: the date and minute in UTC, or the seconds
/// themselves when they are past the last moment a timestamp holds.
fn when(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .map_or_else(
            || seconds.to_string(),
            |moment| moment.strftime("%Y-%m-%d %H:%M UTC").to_string(),
        )
}

fn text(value: impl std::fmt::Display) -> MsgArg {
    MsgArg::Text(value.to_string())
}

#[cfg(test)]
mod tests;

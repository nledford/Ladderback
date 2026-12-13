//! A connection whose hub proved itself, its `Challenge` showing the
//! pinned hub key or the one a token names, and then refused this
//! machine's build or sent a frame this build can't read (#2031): the two
//! builds don't read each other's frames, and a person upgrades one. Before
//! that proof, a close could come from anyone on the path, so none of this
//! is believed.
//!
//! What the proof covers depends on the connection's binding kind (§16,
//! decision 120). On a bound connection (kind 1, the hub's own TLS) the
//! proof binds the TLS session, so what follows on it is the hub's. On an
//! unbound one (kind 0, a CA-checked address or loopback) it signs only the
//! nonces: what follows rests on TLS and the CA, or on loopback (decision
//! 99), and the hub's build, which no proof signs, is only shown to the
//! person, never acted on.

use domain::fleet::{MachineVersion, PublicKey};

use super::session::VERSION_MISMATCH;
use crate::ports::LinkError;

/// The text an optional argument left out is bound to in a message
/// (`l10n`'s `ABSENT`): a hub's build of that text would read as none
/// named, so it isn't taken as a build.
const ABSENT: &str = "none";

/// The hub's build, as the hub told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubBuild {
    /// A build shaped like a version.
    Named(MachineVersion),
    /// The hub's `Challenge` named no build: the hub runs a release from
    /// before builds were named, older than this check.
    Unnamed,
    /// The hub named something that isn't shaped like a version, over 64
    /// bytes, or none where its close says it decided the builds differ.
    Unknown,
}

impl HubBuild {
    /// `text` as the hub's build.
    pub(super) fn of(text: &str) -> Self {
        match MachineVersion::parse(text) {
            Ok(version) if version.as_str() != ABSENT => Self::Named(version),
            _ => Self::Unknown,
        }
    }
}

/// Builds that don't read each other's frames: the hub's, as it told it,
/// and this machine's own, on a connection whose `Challenge` proved the
/// hub key `hub_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildMismatch {
    pub hub_key: PublicKey,
    pub hub: HubBuild,
    pub machine: MachineVersion,
}

/// The builds of a connection whose hub's `Challenge` proved the hub key
/// `hub_key`: the one the `Challenge` named, and the machine's own, none
/// when it doesn't read as a version, when nothing is told as a mismatch.
pub(super) struct ProvenBuilds {
    pub(super) hub_key: PublicKey,
    pub(super) hub: HubBuild,
    pub(super) machine: Option<MachineVersion>,
}

impl ProvenBuilds {
    /// The mismatch a failure to receive on the connection shows: the hub's
    /// close `version-mismatch`, with the hub's release when it names one
    /// that reads and the `Challenge`'s otherwise, or a frame that isn't one
    /// of this build's. None for any other failure.
    pub(super) fn refused(&self, error: &LinkError) -> Option<BuildMismatch> {
        match error {
            LinkError::Closed {
                reason: Some(reason),
            } => {
                let named = match reason.strip_prefix(VERSION_MISMATCH)? {
                    "" => None,
                    rest => Some(rest.strip_prefix(' ')?),
                };
                // The hub decided the builds differ, whatever it names; a
                // build its close doesn't name, or names unreadably, is
                // the `Challenge`'s.
                let hub = match (named.map(HubBuild::of), &self.hub) {
                    (Some(HubBuild::Named(hub)), _) => HubBuild::Named(hub),
                    (_, HubBuild::Named(hub)) => HubBuild::Named(hub.clone()),
                    _ => HubBuild::Unknown,
                };
                Some(BuildMismatch {
                    hub_key: self.hub_key,
                    hub,
                    machine: self.machine.clone()?,
                })
            }
            LinkError::Unreadable => self.unreadable(),
            _ => None,
        }
    }

    /// The mismatch a frame of the hub's that doesn't read as this build's
    /// shows, the hub's build the one its `Challenge` named: none when that
    /// is this machine's very build, as then the frame is a fault.
    pub(super) fn unreadable(&self) -> Option<BuildMismatch> {
        let machine = self.machine.clone()?;
        if self.hub == HubBuild::Named(machine.clone()) {
            return None;
        }
        Some(BuildMismatch {
            hub_key: self.hub_key,
            hub: self.hub.clone(),
            machine,
        })
    }
}

#[cfg(test)]
mod tests;

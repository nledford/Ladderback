//! The connections the hub refuses because a machine's build and its own
//! don't read each other's frames (#2031). While the handshake goes on, the
//! hub keeps the refusal of a machine it registered, waiting or approved,
//! which its pages show, until a later connection of that machine gets past
//! the handshake or a person removes it. Kept in memory only, bounded by
//! the registry: a restart lets them go, and the next attempt sets each
//! again.

use std::sync::PoisonError;

use api::UiEvent;
use domain::AgentId;
use domain::fleet::{MachineVersion, RefusedConnection, VersionMismatch};

use super::HubPairing;

impl HubPairing {
    /// The hub's own build, when it reads as a version.
    pub(in crate::pairing) fn own_version(&self) -> Option<MachineVersion> {
        MachineVersion::parse(&self.version).ok()
    }

    /// The connection of `agent` the hub last refused while it said who it
    /// was, until one of its connections gets past the handshake.
    pub fn refused_connection(&self, agent: AgentId) -> Option<RefusedConnection> {
        self.refused_connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&agent)
            .cloned()
    }

    /// Keeps that the hub refused `agent`'s connection for `mismatch`, when
    /// the registry holds `agent`; nothing of a machine ID it doesn't. The
    /// first refusal of a streak is logged.
    pub(in crate::pairing) async fn refused(&self, agent: AgentId, mismatch: VersionMismatch) {
        // A live connection of the machine proves its build and the hub's
        // read each other's frames: a refusal under its ID then came from
        // another device naming it, unauthenticated (decision 182).
        if self.is_online(agent) {
            return;
        }
        match self.registry.agent(agent).await {
            Ok(Some(_)) => {}
            Ok(None) => return,
            Err(error) => {
                log::warn!("the hub couldn't read the machine it refused: {error:?}");
                return;
            }
        }
        let refused = RefusedConnection {
            at: self.clock.now(),
            mismatch,
        };
        let line = super::logged::refused_connection(agent, &refused.mismatch);
        let first = self
            .refused_connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent, refused)
            .is_none();
        if first {
            log::warn!("{line}");
        }
        self.tell(refused_event(agent)).await;
    }

    /// Forgets the refused connection of `agent`, whom a person removed:
    /// its removal tells the browsers.
    pub(super) fn forget_refused(&self, agent: AgentId) {
        self.refused_connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&agent);
    }

    /// Forgets the refused connection of `agent`, whose connection got past
    /// the handshake or whom a person removed, telling the browsers when
    /// there was one.
    pub(in crate::pairing) async fn no_longer_refused(&self, agent: AgentId) {
        let had = self
            .refused_connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&agent)
            .is_some();
        if had {
            self.tell(refused_event(agent)).await;
        }
    }
}

fn refused_event(agent: AgentId) -> UiEvent {
    UiEvent::MachineRefused {
        machine: agent.as_uuid().to_string(),
    }
}

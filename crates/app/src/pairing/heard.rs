//! What this machine's hub last said of it, for its own page (§16,
//! decision 193; #1665): whether it holds the machine approved or waiting,
//! the machine's key, and the hostname it holds it under when that isn't
//! the machine's own. A pairing from the page tells it, and so does each
//! connection the reports make, so the page shows a person's approval once
//! the machine hears of it. It is held in memory only: after a restart the
//! machine says nothing of it until the hub has spoken again.
//!
//! Beside it, the hub refusing the machine's build (#2031, `HubRefusal`):
//! the sync keeps the last such failure until a connection passes or the
//! machine pairs again, so the page says which side to upgrade. It is only
//! shown, never acted on: on an unbound connection (binding kind 0) nothing
//! signs the hub's build (decision 120).

use std::sync::{Mutex, PoisonError};

use domain::Timestamp;
use domain::fleet::{Approval, Fingerprint, Hostname, PublicKey};

use super::agent::PairedHub;
use super::connection::Connected;
use super::proven::BuildMismatch;

/// What the hub whose key is `hub_key` last said of this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Heard {
    hub_key: PublicKey,
    agent_key: PublicKey,
    approved: bool,
    held_as: Option<Hostname>,
}

/// The hub refusing the machine's build: the last mismatch, and when the
/// first of the streak was seen, on the machine's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HubRefusal {
    mismatch: BuildMismatch,
    since: Timestamp,
}

/// What this machine's hub last said of it, none before it has said
/// anything since the daemon started, and its refusal of the machine's
/// build while that lasts.
#[derive(Debug, Default)]
pub struct HeardFromHub {
    heard: Mutex<Option<Heard>>,
    refused: Mutex<Option<HubRefusal>>,
}

impl HeardFromHub {
    /// A connection the hub refused at `at` because the two builds don't
    /// read each other's frames: kept until a connection passes, the streak
    /// dated from its first.
    pub fn refused(&self, mismatch: &BuildMismatch, at: Timestamp) {
        let _ = (mismatch, at, &self.refused);
        todo!()
    }

    /// The hub's refusal of the machine's build, as its page shows it;
    /// none while the hub takes the machine's connections.
    pub fn refusal(&self) -> Option<api::MachineRefusedDto> {
        todo!()
    }

    /// A pairing that `paired` this machine: all the hub said of it.
    pub fn paired(&self, paired: &PairedHub) {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner) = Some(Heard {
            hub_key: paired.pin.hub_key,
            agent_key: paired.agent_key,
            approved: paired.approved,
            held_as: paired.held_as.clone(),
        });
    }

    /// Whether the hub last said it holds the machine approved: none until
    /// it said anything since the daemon started (decision 210).
    pub fn approved(&self) -> Option<bool> {
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|heard| heard.approved)
    }

    /// A connection the hub took: whether it holds the machine approved.
    /// The hostname it holds the machine under is said only at a pairing,
    /// so it is kept while the hub and the machine's key are the same.
    pub fn connected(&self, connected: &Connected) {
        let mut held = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let held_as = held
            .take()
            .filter(|heard| {
                heard.hub_key == connected.pin.hub_key && heard.agent_key == connected.agent_key
            })
            .and_then(|heard| heard.held_as);
        *held = Some(Heard {
            hub_key: connected.pin.hub_key,
            agent_key: connected.agent_key,
            approved: connected.approval == Approval::Approved,
            held_as,
        });
    }

    /// What the hub whose key is `hub_key` last said of this machine, as
    /// its page shows it; none when that hub hasn't said anything, as when
    /// what was heard came from a hub the machine no longer pins.
    pub fn of(&self, hub_key: &PublicKey) -> Option<api::MachineHeardDto> {
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|heard| heard.hub_key == *hub_key)
            .map(|heard| api::MachineHeardDto {
                approved: heard.approved,
                fingerprint: Fingerprint::of_key(&heard.agent_key).to_string(),
                held_as: heard.held_as.as_ref().map(|name| name.as_str().to_owned()),
            })
    }
}

#[cfg(test)]
mod tests;

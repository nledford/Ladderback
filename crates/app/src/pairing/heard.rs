//! What this machine's hub last said of it, for its own page (§16,
//! decision 193; #1665): whether it holds the machine approved or waiting,
//! the machine's key, and the hostname it holds it under when that isn't
//! the machine's own. A pairing from the page tells it, and so does each
//! connection the reports make, so the page shows a person's approval once
//! the machine hears of it. It is held in memory only: after a restart the
//! machine says nothing of it until the hub has spoken again.

use std::sync::{Mutex, PoisonError};

use domain::fleet::{Approval, Fingerprint, Hostname, PublicKey};

use super::agent::PairedHub;
use super::connection::Connected;

/// What the hub whose key is `hub_key` last said of this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Heard {
    hub_key: PublicKey,
    agent_key: PublicKey,
    approved: bool,
    held_as: Option<Hostname>,
}

/// What this machine's hub last said of it, none before it has said
/// anything since the daemon started.
#[derive(Debug, Default)]
pub struct HeardFromHub(Mutex<Option<Heard>>);

impl HeardFromHub {
    /// A pairing that `paired` this machine: all the hub said of it.
    pub fn paired(&self, paired: &PairedHub) {
        let _ = paired;
        todo!()
    }

    /// A connection the hub took: whether it holds the machine approved.
    /// The hostname it holds the machine under is said only at a pairing,
    /// so it is kept while the hub and the machine's key are the same.
    pub fn connected(&self, connected: &Connected) {
        let _ = connected;
        todo!()
    }

    /// What the hub whose key is `hub_key` last said of this machine, as
    /// its page shows it; none when that hub hasn't said anything, as when
    /// what was heard came from a hub the machine no longer pins.
    pub fn of(&self, hub_key: &PublicKey) -> Option<api::MachineHeardDto> {
        let _ = (hub_key, Approval::Pending, Fingerprint::of_key);
        let _held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        todo!()
    }
}

#[cfg(test)]
mod tests;

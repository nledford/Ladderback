//! The machine's side of pairing as its own web page asks for it (§16,
//! decisions 120, 121 and 193; #1665, slice 5): the page shows the hub a
//! pasted token names before anything is sent, then pairs once the person
//! confirms, through the same [`PairWithHub`] and the same words for each
//! failure as `ladderback pair` ([`super::PairFailure::said`]). Pairing is a
//! high-impact action: a session's only, confirmed by a fresh step-up, and
//! refused beyond loopback while sign-in is off. With sign-in on the
//! step-up is the admin password; with it off, on loopback, it is the
//! fingerprint of the hub key the token names, which the page's review
//! sends once the person confirms it there (decision 193, answer 2). A
//! pairing tells the machine's reports to its hub, so they ask after its
//! approval at once rather than at their next look for a pairing.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use domain::AgentId;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{MachineZone, PairingToken};

use super::agent::PairedHub;
use super::client::PairWithHub;
use super::machine::{NotAHostname, Unpaired};
use crate::access::Access;

/// What this machine pairs as: its machine ID, read as it pairs, since a
/// new one taken since the daemon started is the one a pairing uses; its
/// own name; and its machine zone, none when its zone has no IANA name.
pub struct PairingAs {
    /// The machine ID, or the system's words for why it can't be read or
    /// made.
    pub agent_id: Box<dyn Fn() -> Result<AgentId, String> + Send + Sync>,
    pub hostname: Box<dyn Fn() -> String + Send + Sync>,
    pub zone: Option<MachineZone>,
}

/// A pairing the page asks for: the token pasted, the connection's address,
/// whose sign-in waits a wrong password counts against, whether the request
/// came from beyond loopback, and the step-up confirmation, `None` when
/// nothing was typed. Its `Debug` shows neither the token nor the
/// confirmation (I4).
pub struct PageAsk {
    pub token: PairingToken,
    pub peer: IpAddr,
    pub beyond_loopback: bool,
    pub confirmation: Option<StepUpConfirmation>,
}

impl fmt::Debug for PageAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageAsk")
            .field("peer", &self.peer)
            .field("beyond_loopback", &self.beyond_loopback)
            .finish_non_exhaustive()
    }
}

/// Why the page's pairing didn't pair. None carries the token (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageRefused {
    /// Beyond loopback with sign-in off: no confirmation helps.
    NeedsSignIn,
    /// The confirmation isn't the admin password, or with sign-in off the
    /// token's hub key's fingerprint.
    StepUpFailed,
    /// Too many wrong passwords from this address: it waits `seconds`.
    StepUpWait { seconds: u64 },
    /// The admin password couldn't be checked, in the platform's words.
    StepUpUnavailable(String),
    /// The machine ID can't be read or made, in the system's words.
    NoMachineId(String),
    /// This computer's name can't name the machine to a hub.
    NotAHostname(NotAHostname),
    /// The pairing failed, as `pair` says it.
    Unpaired(Unpaired),
}

/// Pairing this machine from its own page.
pub struct PairFromPage {
    pair: PairWithHub,
    machine: PairingAs,
    access: Option<Arc<Access>>,
    paired: Arc<dyn Fn() + Send + Sync>,
}

impl PairFromPage {
    /// Pairs through `pair` as `machine`, and calls `paired` each time it
    /// pairs. With sign-in off until [`Self::with_access`].
    pub fn new(pair: PairWithHub, machine: PairingAs, paired: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            pair,
            machine,
            access: None,
            paired,
        }
    }

    /// The same, with sign-in on: the step-up is the admin password.
    #[must_use]
    pub fn with_access(self, access: Arc<Access>) -> Self {
        Self {
            access: Some(access),
            ..self
        }
    }

    /// What the page shows of `token` before anything is sent: the hub it
    /// names, its address and how its certificate is checked, once this
    /// machine would pair with it, or why it wouldn't, as `pair` says it.
    pub async fn read(&self, token: &PairingToken) -> Result<api::PairedHubDto, Unpaired> {
        let _ = (token, &self.pair, &self.machine, &self.access, &self.paired);
        todo!()
    }

    /// Pairs this machine with the hub `ask`'s token names, once its
    /// step-up holds, and tells the reports to the hub. Nothing is read of
    /// the machine before the step-up holds.
    pub async fn pair(&self, ask: PageAsk) -> Result<PairedHub, PageRefused> {
        let _ = ask;
        todo!()
    }
}

/// What the page shows of `paired`: whether the hub holds this machine
/// approved already, this machine's key fingerprint in full, the hostname
/// the hub holds it under when that isn't its own, and the hub it pins.
#[must_use]
pub fn paired_shown(paired: &PairedHub) -> api::MachinePairedDto {
    let _ = paired;
    todo!()
}

#[cfg(test)]
mod tests;

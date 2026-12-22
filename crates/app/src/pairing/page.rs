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
//! approval at once rather than at their next look for a pairing. The review
//! offers the configured `allow-hub-commands` default and writes the person's
//! answer to the pin as consent to this one hub's commands (decision 259;
//! #2221).

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use domain::AgentId;
use domain::access::step_up::{StepUpConfirmation, StepUpFor};
use domain::fleet::{Fingerprint, MachineZone, PairingToken, needs_sign_in};

use super::agent::PairedHub;
use super::client::PairWithHub;
use super::heard::HeardFromHub;
use super::machine::{AskedName, NotAHostname, Unpaired};
use super::state::hub_shown;
use super::summary::{pairing_summary_dto, summary_now};
use crate::access::{Access, StepUpRefused, confirm_step_up};
use crate::leases::MaintenanceLeases;
use crate::ports::ConfigStore;

/// What this machine pairs as: its machine ID, read as it pairs, since a
/// new one taken since the daemon started is the one a pairing uses; its
/// own name; and its machine zone, none when its zone has no IANA name.
pub struct PairingAs {
    /// The machine ID, or the system's words for why it can't be read or
    /// made.
    pub agent_id: Box<dyn Fn() -> Result<AgentId, String> + Send + Sync>,
    /// The name it goes by, or the one a hub doesn't take, as it is.
    pub hostname: Box<dyn Fn() -> Result<AskedName, NotAHostname> + Send + Sync>,
    pub zone: Option<MachineZone>,
}

/// A pairing the page asks for: the token pasted, the connection's address,
/// whose sign-in waits a wrong password counts against, whether the request
/// came from beyond loopback, the step-up confirmation, `None` when
/// nothing was typed, and the person's answer to whether this hub may run
/// and cancel backups on this machine and read their run logs (decision 260;
/// #2221). Its
/// `Debug` shows neither the token nor the confirmation (I4).
pub struct PageAsk {
    pub token: PairingToken,
    pub peer: IpAddr,
    pub beyond_loopback: bool,
    pub confirmation: Option<StepUpConfirmation>,
    pub consent: bool,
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
    /// Held by the pairing on its way, so a second waits for it and then
    /// finds the hub it pinned before anything is sent: two at once would
    /// both pass the pin check, and the second hub would get the token and
    /// hold a machine that pins another.
    one_at_a_time: futures::lock::Mutex<()>,
    /// Told what the hub said of the machine at each pairing.
    heard: Arc<HeardFromHub>,
    /// Where what pairing changes on this machine is read from; without
    /// it, the page can't tell.
    summary_from: Option<(Arc<dyn ConfigStore>, Arc<MaintenanceLeases>)>,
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
            one_at_a_time: futures::lock::Mutex::new(()),
            heard: Arc::default(),
            summary_from: None,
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

    /// The same, telling `heard` what the hub said of the machine at each
    /// pairing, which the machine's reports tell too.
    #[must_use]
    pub fn hearing(self, heard: Arc<HeardFromHub>) -> Self {
        Self { heard, ..self }
    }

    /// The same, saying what pairing changes on this machine before it
    /// pairs, by `config` and what `leases` keeps (#2219).
    #[must_use]
    pub fn with_summary(
        self,
        config: Arc<dyn ConfigStore>,
        leases: Arc<MaintenanceLeases>,
    ) -> Self {
        Self {
            summary_from: Some((config, leases)),
            ..self
        }
    }

    /// What the machine's hub last said of it.
    pub(super) fn heard(&self) -> &HeardFromHub {
        &self.heard
    }

    /// What the page shows of `token` before anything is sent: the hub it
    /// names, its address and how its certificate is checked, once this
    /// machine would pair with it, or why it wouldn't, as `pair` says it;
    /// and what pairing changes on this machine, none when it can't tell
    /// (#2219); and the default answer offered to the consent question
    /// (decision 260; #2221): `allow-hub-commands` when the config reads, on
    /// when there's none to read, and no consent when the config can't be read.
    pub async fn read(&self, token: &PairingToken) -> Result<api::PairingTokenReadDto, Unpaired> {
        self.pair
            .check(token)
            .await
            .map_err(|failure| failure.said(token.address().as_str()))?;
        let summary = match &self.summary_from {
            Some((config, leases)) => summary_now(config.as_ref(), leases).await,
            None => None,
        };
        let consent_default = match &self.summary_from {
            Some((config, _)) => config.load().await.ok().is_some_and(|config| {
                config.agent().hub_commands == domain::planning::HubCommands::On
            }),
            None => true,
        };
        Ok(api::PairingTokenReadDto {
            hub: hub_shown(token.address(), token.tls(), token.hub_key()),
            summary: summary.as_ref().map(pairing_summary_dto),
            consent_default,
        })
    }

    /// Pairs this machine with the hub `ask`'s token names, once its
    /// step-up holds, and tells the reports to the hub. Nothing is read of
    /// the machine before the step-up holds, and one pairing goes at a
    /// time.
    pub async fn pair(&self, ask: PageAsk) -> Result<PairedHub, PageRefused> {
        if needs_sign_in(self.access.is_some(), ask.beyond_loopback) {
            return Err(PageRefused::NeedsSignIn);
        }
        // Nothing typed is no confirmation: refused as a wrong one, in no
        // sign-in wait.
        let Some(confirmation) = ask.confirmation else {
            return Err(PageRefused::StepUpFailed);
        };
        let fingerprint = Fingerprint::of_key(ask.token.hub_key());
        confirm_step_up(
            self.access.as_deref(),
            ask.peer,
            &confirmation,
            StepUpFor::HubKey(&fingerprint),
        )
        .await
        .map_err(|refused| match refused {
            StepUpRefused::Failed => PageRefused::StepUpFailed,
            StepUpRefused::Wait { seconds } => PageRefused::StepUpWait { seconds },
            StepUpRefused::Unavailable(text) => PageRefused::StepUpUnavailable(text),
        })?;
        let _one = self.one_at_a_time.lock().await;
        let agent_id = (self.machine.agent_id)().map_err(PageRefused::NoMachineId)?;
        let hostname = (self.machine.hostname)().map_err(PageRefused::NotAHostname)?;
        let address = ask.token.address().as_str().to_owned();
        let paired = self
            .pair
            .pair_with_commands_consent(
                ask.token,
                agent_id,
                hostname,
                self.machine.zone.clone(),
                ask.consent,
            )
            .await
            .map_err(|failure| PageRefused::Unpaired(failure.said(&address)))?;
        self.heard.paired(&paired);
        (self.paired)();
        Ok(paired)
    }
}

/// What the page shows of `paired`: whether the hub holds this machine
/// approved already, this machine's key fingerprint in full, the hostname
/// the hub holds it under when that isn't its own, the hub it pins, and
/// whether a consent to its commands wasn't kept.
#[must_use]
pub fn paired_shown(paired: &PairedHub) -> api::MachinePairedDto {
    api::MachinePairedDto {
        approved: paired.approved,
        fingerprint: Fingerprint::of_key(&paired.agent_key).to_string(),
        held_as: paired.held_as.as_ref().map(|name| name.as_str().to_owned()),
        hub: hub_shown(&paired.pin.address, paired.pin.tls, &paired.pin.hub_key),
        consent_not_kept: paired.consent_not_kept,
    }
}

#[cfg(test)]
mod tests;

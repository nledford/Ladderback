//! Whether this machine is paired with a hub, and with which (components
//! §4.6, `pairing_state`): read from its pin, which the machine writes only
//! once the hub has accepted its pairing. It never connects to the hub, so
//! asking it costs the hub nothing and moves no connection counter. A
//! machine that may pair from its own page holds that pairing here too
//! (§16, decision 193).

use std::sync::Arc;

use api::{MachineForkDto, MachinePairingDto, PairedHubDto, PairingDto, TokenCertificateDto};
use domain::fleet::{Fingerprint, ForkedHubs, HubAddress, HubPin, HubScheme, PublicKey, TokenTls};

use super::page::PairFromPage;
use crate::ports::{Identity, IdentityError};

/// What a machine knows of its pairing, as `GET /api/v1/pairing` and the
/// in-process MCP backend answer it, and its page's pairing, when it may
/// pair from its page.
pub struct PairingState {
    identity: Arc<dyn Identity>,
    page: Option<Arc<PairFromPage>>,
}

impl PairingState {
    pub fn new(identity: Arc<dyn Identity>) -> Self {
        Self {
            identity,
            page: None,
        }
    }

    /// The same, pairing from the machine's page through `page`.
    #[must_use]
    pub fn with_page(self, page: Arc<PairFromPage>) -> Self {
        Self {
            page: Some(page),
            ..self
        }
    }

    /// The machine's page's pairing, none where the page can't pair, as on
    /// a daemon serving as a hub.
    pub fn page(&self) -> Option<&Arc<PairFromPage>> {
        self.page.as_ref()
    }

    /// How the machine's pairing stands, as its own page shows it: the hub
    /// it pins and what that hub last said of it. None where the page can't
    /// pair, as on a daemon serving as a hub.
    pub async fn machine(&self) -> Result<Option<MachinePairingDto>, IdentityError> {
        let Some(page) = &self.page else {
            return Ok(None);
        };
        let pin = self.identity.pin().await?;
        Ok(Some(MachinePairingDto {
            heard: pin.as_ref().and_then(|pin| page.heard().of(&pin.hub_key)),
            fork: pin.as_ref().and_then(HubPin::forked_hubs).map(fork_shown),
            refused: pin
                .as_ref()
                .and_then(|pin| page.heard().refusal(&pin.hub_key)),
            hub: pin.map(|pin| hub_shown(&pin.address, pin.tls, &pin.hub_key)),
        }))
    }

    /// Paired, and with which hub, when the machine holds a pin; not paired
    /// otherwise. A pin that can't be read is the port's error.
    pub async fn read(&self) -> Result<PairingDto, IdentityError> {
        let Some(pin) = self.identity.pin().await? else {
            return Ok(PairingDto {
                paired: false,
                hub: None,
            });
        };
        Ok(PairingDto {
            paired: true,
            hub: Some(hub_shown(&pin.address, pin.tls, &pin.hub_key)),
        })
    }
}

/// A hub as a page shows it, at `address` with `tls`, its key `hub_key`.
/// Only what is public is named: the address, the hub key's fingerprint
/// and how the certificate is checked, none at a plain `http://` address,
/// which isn't encrypted and shows no certificate, whatever the token's
/// TLS said (#1343; I4).
pub(super) fn hub_shown(address: &HubAddress, tls: TokenTls, hub_key: &PublicKey) -> PairedHubDto {
    let certificate = match (address.scheme(), tls) {
        (HubScheme::Http, _) => None,
        (HubScheme::Https, TokenTls::Ca) => Some(TokenCertificateDto::Ca),
        (HubScheme::Https, TokenTls::Pinned(_)) => Some(TokenCertificateDto::Pinned),
    };
    PairedHubDto {
        address: address.as_str().to_owned(),
        fingerprint: Fingerprint::of_key(hub_key).to_string(),
        certificate,
        summary: None,
    }
}

/// Two hubs recovered from one Recovery Kit as the page shows them: each
/// key by its fingerprint, with its recovery's number, and when the
/// machine first saw them, in RFC 3339 (decision 212).
fn fork_shown(hubs: ForkedHubs) -> MachineForkDto {
    MachineForkDto {
        hub: Fingerprint::of_key(&hubs.hub).to_string(),
        number: hubs.number,
        other: Fingerprint::of_key(&hubs.other).to_string(),
        other_number: hubs.other_number,
        seen_at: hubs.seen_at.to_string(),
        follows_neither: hubs.follows_neither,
    }
}

#[cfg(test)]
mod tests;

//! What Settings' "Pair with a hub" tab decides, on a machine that pairs
//! from its own page (§16, decision 193; #1665), host-tested: what it says
//! of how the machine's pairing stands. `settings/pair_with_hub.rs` is its
//! glue.

use std::time::Duration;

use api::{MachinePairingDto, TokenCertificateDto};
use l10n::{MessageId, msg};

/// How often the tab reads how the pairing stands while the machine waits
/// for the hub's approval: as often as a waiting machine asks its hub
/// (`app::sync::PENDING_EVERY`).
pub(crate) const WAITING_READ_EVERY: Duration = Duration::from_secs(5);

/// Whether the machine is paired and not yet known to be approved, so the
/// tab reads again: waiting, or with nothing heard from its hub since the
/// daemon started.
pub(crate) fn still_waiting(pairing: &MachinePairingDto) -> bool {
    pairing.hub.is_some() && pairing.heard.as_ref().is_none_or(|heard| !heard.approved)
}

/// What the tab says of how the machine's pairing stands, none before it
/// paired: approved or waiting, under another hostname or its own, or that
/// the hub hasn't said anything since the daemon started.
pub(crate) fn pairing_said(pairing: &MachinePairingDto) -> Option<MessageId> {
    pairing.hub.as_ref()?;
    Some(match &pairing.heard {
        None => msg::UI_PAIR_WITH_HUB_UNHEARD,
        Some(heard) => match (heard.approved, heard.held_as.is_some()) {
            (false, false) => msg::UI_PAIR_WITH_HUB_WAITING,
            (true, false) => msg::UI_PAIR_WITH_HUB_APPROVED,
            (false, true) => msg::UI_PAIR_WITH_HUB_WAITING_HELD,
            (true, true) => msg::UI_PAIR_WITH_HUB_APPROVED_HELD,
        },
    })
}

/// The words for how a hub's certificate is checked, none at a plain
/// `http://` address.
pub(crate) const fn certificate_said(certificate: Option<TokenCertificateDto>) -> MessageId {
    match certificate {
        Some(TokenCertificateDto::Pinned) => msg::UI_PAIRING_CERTIFICATE_PINNED,
        Some(TokenCertificateDto::Ca) => msg::UI_PAIRING_CERTIFICATE_CA,
        None => msg::UI_PAIR_WITH_HUB_CERTIFICATE_NONE,
    }
}

/// What a refused step-up says, `on` when sign-in is on: the admin password
/// was wrong, or, with sign-in off, the hub key fingerprint the review
/// confirmed with.
pub(crate) const fn step_up_failed_said(on: bool) -> MessageId {
    if on {
        msg::UI_PAIR_WITH_HUB_STEP_UP_FAILED
    } else {
        msg::UI_PAIR_WITH_HUB_CONFIRMATION_FAILED
    }
}

#[cfg(test)]
mod tests;

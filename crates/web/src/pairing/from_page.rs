//! What Settings' "Pair with a hub" tab decides, on a machine that pairs
//! from its own page (§16, decision 193; #1665), host-tested: what it says
//! of how the machine's pairing stands. `settings/pair_with_hub.rs` is its
//! glue.

use api::MachinePairingDto;
use l10n::MessageId;

/// What the tab says of how the machine's pairing stands, none before it
/// paired: approved or waiting, under another hostname or its own, or that
/// the hub hasn't said anything since the daemon started.
pub(crate) fn pairing_said(pairing: &MachinePairingDto) -> Option<MessageId> {
    let _ = pairing;
    todo!()
}

#[cfg(test)]
mod tests;

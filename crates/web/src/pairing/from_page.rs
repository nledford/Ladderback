//! What Settings' "Pair with a hub" tab decides, on a machine that pairs
//! from its own page (§16, decision 193; #1665), host-tested: what it says
//! of how the machine's pairing stands, and of two hubs recovered from one
//! Recovery Kit (decision 212). `settings/pair_with_hub.rs` is its glue.

use std::time::Duration;

use api::{IanaZone, MachinePairingDto, MsgArg, TokenCertificateDto};
use l10n::{MessageId, msg};

/// How often the tab reads how the pairing stands while the machine waits
/// for the hub's approval: as often as a waiting machine asks its hub
/// (`app::sync::PENDING_EVERY`).
pub(crate) const WAITING_READ_EVERY: Duration = Duration::from_secs(5);

/// Whether the machine is paired and not yet known to be approved, so the
/// tab reads again: waiting, or with nothing heard from its hub since the
/// daemon started. It reads again while the hub refuses the machine's
/// build too, so the refusal goes once a connection passes.
pub(crate) fn still_waiting(pairing: &MachinePairingDto) -> bool {
    pairing.hub.is_some()
        && (pairing.refused.is_some() || pairing.heard.as_ref().is_none_or(|heard| !heard.approved))
}

/// Whether to read again after a read: a successful read replaces the
/// previous standing, while a failed read leaves it unchanged.
pub(crate) fn read_again(
    read: Option<&MachinePairingDto>,
    previous: Option<&MachinePairingDto>,
) -> bool {
    read.or(previous).is_some_and(still_waiting)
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

/// What the tab says of two hubs recovered from one Recovery Kit, none
/// while the machine keeps none: whether it follows one of them or
/// neither, and every argument the words and the fingerprints' names take,
/// when the machine first saw them read in the viewer's `zone`.
pub(crate) fn fork_said(
    pairing: &MachinePairingDto,
    zone: Option<&IanaZone>,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    let fork = pairing.fork.as_ref()?;
    let id = if fork.follows_neither {
        msg::UI_PAIR_WITH_HUB_FORKED_NEITHER
    } else {
        msg::UI_PAIR_WITH_HUB_FORKED
    };
    let seen = fork.seen_at.parse::<jiff::Timestamp>().ok();
    let yes_or_no = |yes: bool| MsgArg::Text(if yes { "yes" } else { "no" }.to_owned());
    let mut args = vec![
        ("number", MsgArg::Count(u64::from(fork.number))),
        ("other_number", MsgArg::Count(u64::from(fork.other_number))),
        ("neither", yes_or_no(fork.follows_neither)),
        ("dated", yes_or_no(seen.is_some())),
    ];
    if let Some(seen) = seen {
        args.push((
            "seen",
            MsgArg::Timestamp {
                utc_ms: seen.as_millisecond(),
                zone: zone.cloned(),
            },
        ));
    }
    Some((id, args))
}

/// What the tab says of the pinned hub refusing this machine's build:
/// `hub-version-mismatch`'s words, which name the older side and both
/// builds, the hub's when it named one (#2031). None while it isn't
/// refused.
pub(crate) fn refused_said(
    pairing: &MachinePairingDto,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    let refused = pairing.refused.as_ref()?;
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let mut args = vec![("older", text(refused.older.as_str()))];
    if let Some(hub) = &refused.hub {
        args.push(("hub", text(hub)));
    }
    args.push(("machine", text(&refused.machine)));
    Some((msg::ERROR_HUB_VERSION_MISMATCH, args))
}

/// Whether the tab tells the screen reader of one part of what it shows,
/// known by `now`, after it last showed the part known by `before`: `now`
/// when it is new or changed, none on a reread that shows the same, or when
/// the part is gone. A part is known by what it is, not by its words: two
/// hubs recovered from one Recovery Kit by the fork itself, whose words
/// leave its fingerprints out.
pub(crate) fn news<'a, K: PartialEq + ?Sized>(
    before: Option<&K>,
    now: Option<&'a K>,
) -> Option<&'a K> {
    now.filter(|now| before != Some(*now))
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

//! What Settings' "Pair with a hub" tab decides, on a machine that pairs
//! from its own page (§16, decision 193; #1665), host-tested: what it says
//! of how the machine's pairing stands, and of two hubs recovered from one
//! Recovery Kit (decision 212), and what "Pause live updates" holds and
//! says (A3, decision 65; #2285). `settings/pair_with_hub.rs` is its glue.

use std::time::Duration;

use api::{IanaZone, MachinePairingDto, MsgArg, TokenCertificateDto};
use l10n::{MessageId, msg};
use leptos::prelude::*;

use crate::wording::Words;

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

/// How the machine's pairing stands as the tab last read it, none before a
/// read answered, and the copy the tab shows while the reader has paused
/// it (A3, #2285). The reads go on while it is paused; reading what the tab
/// shows then reads only the copy, so a read reaches nothing on the tab,
/// and the announcer hears of nothing the tab doesn't show.
#[derive(Clone, Copy)]
pub(crate) struct Standing {}

impl Standing {
    pub(crate) fn new() -> Self {
        todo!()
    }

    /// The pairing as the tab last read it, paused or not: what the reads
    /// write and decide on.
    pub(crate) fn live(self) -> RwSignal<Option<MachinePairingDto>> {
        todo!()
    }

    /// What the tab shows: the copy while paused, the last read otherwise.
    pub(crate) fn shown(self) -> Option<MachinePairingDto> {
        todo!()
    }

    /// Holds what the tab shows now. A tab already paused keeps the copy
    /// it took then.
    pub(crate) fn pause(self) {
        todo!()
    }

    /// Whether the reader has paused the tab.
    pub(crate) fn paused(self) -> bool {
        todo!()
    }

    /// How many parts of the tab will read otherwise on the resume: the
    /// hub refusing this machine's build, two hubs recovered from one
    /// Recovery Kit, how the pairing stands. None when it isn't paused.
    pub(crate) fn pending(self) -> usize {
        todo!()
    }

    /// What the tab tells the screen reader of what it shows by itself, in
    /// order, each part when new or changed (`news`): none while paused,
    /// whose resume says it.
    pub(crate) fn news(self, zone: Option<&IanaZone>) -> Vec<Words> {
        let _ = zone;
        todo!()
    }

    /// Shows the last read again, and what is said of it: how many parts
    /// changed meanwhile, then each part new or changed since the tab last
    /// told it, once. Nothing when the tab isn't paused.
    pub(crate) fn resume(self, zone: Option<&IanaZone>) -> Vec<Words> {
        let _ = zone;
        todo!()
    }

    /// Shows the pairing the reader's own Pair came to, paused or not, as
    /// the answer to the press, and what is said of it as a reply while
    /// paused; unpaused, `news` says it.
    pub(crate) fn paired(self, pairing: MachinePairingDto, zone: Option<&IanaZone>) -> Vec<Words> {
        let _ = (pairing, zone);
        todo!()
    }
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

impl Standing {
    /// Awaits the next read as the answer to the reader's Pair, whose own
    /// answer was lost.
    pub(crate) fn await_answer(self) {
        todo!()
    }

    /// Lands a read: in the last read, and in the copy too while paused
    /// when it answers the reader's Pair, with what is then said of it as a
    /// reply. None once the tab is gone.
    pub(crate) fn land(
        self,
        read: MachinePairingDto,
        zone: Option<&IanaZone>,
    ) -> Option<Vec<Words>> {
        let _ = (read, zone);
        todo!()
    }
}

#[cfg(test)]
mod tests;

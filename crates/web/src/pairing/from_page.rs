//! What Settings' "Pair with a hub" tab decides, on a machine that pairs
//! from its own page (§16, decision 193; #1665), host-tested: what it says
//! of how the machine's pairing stands, and of two hubs recovered from one
//! Recovery Kit (decision 212), and what "Pause live updates" holds and
//! says (A3, decision 65; #2285). `settings/pair_with_hub.rs` is its glue.

use std::time::Duration;

use api::{
    IanaZone, MachineForkDto, MachinePairedDto, MachinePairingDto, MsgArg, PairingSummaryDto,
    TokenCertificateDto,
};
use l10n::{MessageId, msg};
use leptos::prelude::*;

use crate::machines_list::{ListMessages, SummaryMessages};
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

/// One thing the tab says, with every argument its words take.
type Said = (MessageId, Vec<(&'static str, MsgArg)>);

/// The sentences of `summary` the machine's own pairing review says under
/// "What pairing changes on this machine": everything the config summary
/// says except its commands sentence, since the review asks the person's
/// answer with the shared Checkbox and a sentence from the config would
/// contradict it (decision 260; #2221). The hub's approval review still
/// says that sentence for what the machine reported.
pub(crate) fn review_summary_words(summary: Option<&PairingSummaryDto>) -> Vec<Words> {
    summary_said(summary)
        .into_iter()
        .filter(|words| {
            !matches!(
                words.id,
                msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_ON
                    | msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_OFF
            )
        })
        .collect()
}

/// What the tab says of how the machine's `pairing` stands, with the
/// hostname the hub holds it under, none while it isn't paired.
pub(crate) fn standing_said(pairing: &MachinePairingDto) -> Option<Said> {
    let id = pairing_said(pairing)?;
    let held = pairing
        .heard
        .as_ref()
        .and_then(|heard| heard.held_as.clone());
    Some((id, vec![("held", MsgArg::Text(held.unwrap_or_default()))]))
}

/// The parts of a pairing the tab tells the screen reader of, each known by
/// what it is: the hub refusing this machine's build and how the pairing
/// stands by their words, two hubs recovered from one Recovery Kit by the
/// fork itself, whose words leave its fingerprints out.
#[derive(Clone, Debug, Default, PartialEq)]
struct Parts {
    refused: Option<Said>,
    fork: Option<MachineForkDto>,
    standing: Option<Said>,
}

impl Parts {
    fn of(pairing: Option<&MachinePairingDto>) -> Self {
        pairing.map_or_else(Self::default, |pairing| Self {
            refused: refused_said(pairing),
            fork: pairing.fork.clone(),
            standing: standing_said(pairing),
        })
    }

    /// How many parts read otherwise than `before`.
    fn changes_since(&self, before: &Self) -> usize {
        usize::from(self.refused != before.refused)
            .saturating_add(usize::from(self.fork != before.fork))
            .saturating_add(usize::from(self.standing != before.standing))
    }

    /// What the tab says of `pairing`, these parts, after it last told
    /// `before`, in order: the refusal above all, the fork, then how the
    /// pairing stands, each when new or changed (`news`).
    fn told_after(
        &self,
        before: &Self,
        pairing: Option<&MachinePairingDto>,
        zone: Option<&IanaZone>,
    ) -> Vec<Words> {
        let fork = news(before.fork.as_ref(), self.fork.as_ref())
            .and(pairing)
            .and_then(|pairing| fork_said(pairing, zone));
        [
            news(before.refused.as_ref(), self.refused.as_ref()).cloned(),
            fork,
            news(before.standing.as_ref(), self.standing.as_ref()).cloned(),
        ]
        .into_iter()
        .flatten()
        .map(|(id, args)| Words { id, args })
        .collect()
    }
}

/// How the machine's pairing stands as the tab last read it, none before a
/// read answered, and the copy the tab shows while the reader has paused
/// it (A3, #2285). The reads go on while it is paused; reading what the tab
/// shows then reads only the copy, so a read reaches nothing on the tab,
/// and the announcer hears of nothing the tab doesn't show.
#[derive(Clone, Copy)]
pub(crate) struct Standing {
    live: RwSignal<Option<MachinePairingDto>>,
    held: RwSignal<Option<Option<MachinePairingDto>>>,
    /// The parts the tab last told the screen reader of.
    told: StoredValue<Parts>,
    /// Whether the next read answers the reader's Pair, whose own answer
    /// was lost: the daemon may have paired all the same.
    awaited: StoredValue<bool>,
}

impl Standing {
    pub(crate) fn new() -> Self {
        Self {
            live: RwSignal::new(None),
            held: RwSignal::new(None),
            told: StoredValue::new(Parts::default()),
            awaited: StoredValue::new(false),
        }
    }

    /// The pairing as the tab last read it, paused or not: what the reads
    /// write and decide on.
    pub(crate) const fn live(self) -> RwSignal<Option<MachinePairingDto>> {
        self.live
    }

    /// What the tab shows: the copy while paused, the last read otherwise.
    pub(crate) fn shown(self) -> Option<MachinePairingDto> {
        self.held.with(|held| match held {
            Some(held) => held.clone(),
            None => self.live.get(),
        })
    }

    /// Holds what the tab shows now. A tab already paused keeps the copy
    /// it took then.
    pub(crate) fn pause(self) {
        if self.held.with_untracked(Option::is_some) {
            return;
        }
        self.held.set(Some(self.live.get_untracked()));
    }

    /// Whether the reader has paused the tab.
    pub(crate) fn paused(self) -> bool {
        self.held.with(Option::is_some)
    }

    /// How many parts of the tab will read otherwise on the resume: the
    /// hub refusing this machine's build, two hubs recovered from one
    /// Recovery Kit, how the pairing stands. None when it isn't paused.
    pub(crate) fn pending(self) -> usize {
        self.held.with(|held| {
            held.as_ref().map_or(0, |held| {
                self.live
                    .with(|live| Parts::of(live.as_ref()).changes_since(&Parts::of(held.as_ref())))
            })
        })
    }

    /// What the tab tells the screen reader of what it shows by itself, in
    /// order, each part when new or changed (`news`): none while paused,
    /// whose resume says it.
    pub(crate) fn news(self, zone: Option<&IanaZone>) -> Vec<Words> {
        self.held.with(|held| {
            if held.is_some() {
                return Vec::new();
            }
            self.live.with(|live| self.tell(live.as_ref(), zone))
        })
    }

    /// Shows the last read again, and what is said of it: how many parts
    /// changed meanwhile, then each part new or changed since the tab last
    /// told it, once. Nothing when the tab isn't paused.
    pub(crate) fn resume(self, zone: Option<&IanaZone>) -> Vec<Words> {
        let Some(held) = self.held.get_untracked() else {
            return Vec::new();
        };
        let (count, said) = self.live.with_untracked(|live| {
            let count = Parts::of(live.as_ref()).changes_since(&Parts::of(held.as_ref()));
            (count, self.tell(live.as_ref(), zone))
        });
        self.held.set(None);
        let mut words = vec![Words {
            id: msg::UI_PAIR_WITH_HUB_RESUMED,
            args: vec![(
                "count",
                MsgArg::Count(u64::try_from(count).unwrap_or(u64::MAX)),
            )],
        }];
        words.extend(said);
        words
    }

    /// Shows the pairing the reader's own Pair came to (`answer`): the
    /// answer to the press, so no read after it is awaited as one.
    pub(crate) fn paired(self, pairing: MachinePairingDto, zone: Option<&IanaZone>) -> Vec<Words> {
        self.awaited.set_value(false);
        self.answer(pairing, zone)
    }

    /// Awaits the next read as the answer to the reader's Pair, whose own
    /// answer was lost, so it lands as `paired` does.
    pub(crate) fn await_answer(self) {
        self.awaited.set_value(true);
    }

    /// Lands a read: in the last read, and while paused in the copy too
    /// when it answers the reader's Pair, with what is then said of it as a
    /// reply (`paired`). Only the first read after `await_answer` answers
    /// it. None once the tab is gone, so the reads stop.
    pub(crate) fn land(
        self,
        read: MachinePairingDto,
        zone: Option<&IanaZone>,
    ) -> Option<Vec<Words>> {
        if self.awaited.try_get_value()? {
            self.awaited.set_value(false);
            return Some(self.answer(read, zone));
        }
        self.live.try_set(Some(read)).is_none().then(Vec::new)
    }

    /// Shows `pairing` as the answer to the reader's press, paused or not,
    /// and what is said of it as a reply while paused; unpaused, `news`
    /// says it.
    fn answer(self, pairing: MachinePairingDto, zone: Option<&IanaZone>) -> Vec<Words> {
        if self.held.with_untracked(Option::is_none) {
            self.live.set(Some(pairing));
            return Vec::new();
        }
        let said = self.tell(Some(&pairing), zone);
        self.held.set(Some(Some(pairing.clone())));
        self.live.set(Some(pairing));
        said
    }

    /// What the tab says of `pairing` after what it last told, which it
    /// then has told.
    fn tell(self, pairing: Option<&MachinePairingDto>, zone: Option<&IanaZone>) -> Vec<Words> {
        let now = Parts::of(pairing);
        let said = self
            .told
            .with_value(|told| now.told_after(told, pairing, zone));
        self.told.set_value(now);
        said
    }
}

/// Whether the tab tells the screen reader of one part of what it shows,
/// known by `now`, after it last showed the part known by `before`: `now`
/// when it is new or changed, none on a reread that shows the same, or when
/// the part is gone. A part is known by what it is, not by its words: two
/// hubs recovered from one Recovery Kit by the fork itself, whose words
/// leave its fingerprints out.
fn news<'a, K: PartialEq + ?Sized>(before: Option<&K>, now: Option<&'a K>) -> Option<&'a K> {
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

/// What the machine's own page says pairing changes on it.
const OF_THIS_MACHINE: SummaryMessages = SummaryMessages {
    unknown: msg::UI_PAIR_WITH_HUB_SUMMARY_UNKNOWN,
    pauses: ListMessages {
        none: msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES_NONE,
        all: msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES,
        first: msg::UI_PAIR_WITH_HUB_SUMMARY_PAUSES_MORE,
    },
    commands_on: msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_ON,
    commands_off: msg::UI_PAIR_WITH_HUB_SUMMARY_COMMANDS_OFF,
    commands_ask: None,
    left_out: ListMessages {
        none: msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT_NONE,
        all: msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT,
        first: msg::UI_PAIR_WITH_HUB_SUMMARY_LEFT_OUT_MORE,
    },
};

/// The sentences the review says of what pairing changes on this machine
/// (#2219), or that it can't tell, as when its configuration can't be read.
pub(crate) fn summary_said(summary: Option<&PairingSummaryDto>) -> Vec<Words> {
    OF_THIS_MACHINE.say(summary)
}

/// Whether confirming the review lets the hub run commands on this
/// machine: only as it said so ([`summary_said`]), so a configuration that
/// changed since changes nothing the person confirmed (decision 260).
pub(crate) fn consent_shown(summary: Option<&PairingSummaryDto>) -> bool {
    summary.is_some_and(|summary| summary.hub_commands)
}

/// What the tab says of a pairing that came to `done` when the machine had
/// no room to keep that the hub may run commands on it.
pub(crate) fn consent_not_kept_said(done: &MachinePairedDto) -> Option<MessageId> {
    done.consent_not_kept
        .then_some(msg::UI_PAIR_WITH_HUB_CONSENT_NOT_KEPT)
}

/// Whether the machine is known to be paired with no hub, as `pairing` was
/// last read: what the tab said of its last pairing then holds no longer.
pub(crate) fn left_its_hub(pairing: Option<&MachinePairingDto>) -> bool {
    pairing.is_some_and(|pairing| pairing.hub.is_none())
}

/// Why the review can't be confirmed: the machine can't tell what pairing
/// changes on it, and nobody confirms what they weren't told (#2219).
pub(crate) fn held_said(summary: Option<&PairingSummaryDto>) -> Option<MessageId> {
    summary.is_none().then_some(msg::UI_PAIR_WITH_HUB_HELD)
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

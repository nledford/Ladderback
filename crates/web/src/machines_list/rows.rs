//! The Machines tab's row wording on a hub (§16, decisions 121 and 65):
//! what each row's controls, notes and warnings say, and what the review of
//! approving or rejecting a machine says. Decided here, on the host;
//! `settings/machines.rs` draws it.

use api::{AgentStatusDto, HubAgentDto, IanaZone, MsgArg, PairingSummaryDto};
use l10n::{MessageId, msg};

use super::shown_ms;
use crate::components::fingerprint;
use crate::wording::Words;

/// What the review of approving `row` says first. A machine waiting after
/// a recovery (decision 185) wasn't paired here and never ran
/// `ladderback pair`, so its review names what it does show: its Pair with
/// a hub tab and `ladderback hub-status`.
pub(crate) fn review_body(row: &HubAgentDto) -> l10n::MessageId {
    if row.recovered {
        msg::UI_MACHINES_REVIEW_BODY_RECOVERED
    } else {
        msg::UI_MACHINES_REVIEW_BODY
    }
}

/// What the review of rejecting `row` while it waits says first. A machine
/// waiting after a recovery leaves no record when rejected, so it may wait
/// again while the recovery hold runs (decision 185).
pub(crate) fn reject_body(row: &HubAgentDto) -> l10n::MessageId {
    if row.recovered {
        msg::UI_MACHINES_REJECT_BODY_RECOVERED
    } else {
        msg::UI_MACHINES_REJECT_BODY
    }
}

/// The id of `row`'s button that does `action`, where focus returns when
/// its review is dismissed. Two machines may wait under one machine ID with
/// two keys, so the id takes both: each review returns to its own row's
/// button, and no id repeats on the page.
pub(crate) fn row_control_id(action: &str, row: &HubAgentDto) -> String {
    format!("machines-{action}-{}-{}", row.machine_id, row.key)
}

/// What a row's control does, which its name says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAction {
    Approve,
    Reject,
    Remove,
    /// A box of the list that approves several machines in one step.
    Choose,
}

/// The name of `row`'s button that does `action`, which its review's button
/// shares, beside the other `rows` of its table. A machine whose name or
/// machine ID another waiting machine shares is told apart by its key
/// fingerprint's first groups, as its Key cell shows them: as few as make
/// its name differ from every other row's of its hostname, at least one, so
/// no two controls in the Tab order share a name. A fingerprint the page
/// can't read gives no group, and the name is the hostname's alone.
pub(crate) fn action_words(row: &HubAgentDto, action: RowAction, rows: &[HubAgentDto]) -> Words {
    let hostname = ("hostname", MsgArg::Text(row.hostname.clone()));
    let (plain, keyed) = match action {
        RowAction::Approve => (
            msg::UI_MACHINES_APPROVE,
            Some((
                msg::UI_MACHINES_APPROVE_KEYED,
                msg::UI_MACHINES_APPROVE_KEYED_ID,
            )),
        ),
        RowAction::Reject => (
            msg::UI_MACHINES_REJECT,
            Some((
                msg::UI_MACHINES_REJECT_KEYED,
                msg::UI_MACHINES_REJECT_KEYED_ID,
            )),
        ),
        RowAction::Choose => (
            msg::UI_MACHINES_CHOOSE,
            Some((
                msg::UI_MACHINES_CHOOSE_KEYED,
                msg::UI_MACHINES_CHOOSE_KEYED_ID,
            )),
        ),
        // An approved row shares nothing: its approval dropped the others.
        RowAction::Remove => (msg::UI_MACHINES_REMOVE, None),
    };
    let keyed = keyed
        .filter(|_| row.shares_name || row.shares_id)
        .and_then(|ids| told_apart(row, rows).map(|told| (ids, told)));
    match keyed {
        Some((
            (id, _),
            ToldApart {
                key,
                id_groups: None,
            },
        )) => Words {
            id,
            args: vec![hostname, ("key", MsgArg::Text(key))],
        },
        Some((
            (_, with_id),
            ToldApart {
                key,
                id_groups: Some(groups),
            },
        )) => Words {
            id: with_id,
            args: vec![
                hostname,
                ("key", MsgArg::Text(key)),
                ("id", MsgArg::Text(groups)),
            ],
        },
        None => Words {
            id: plain,
            args: vec![hostname],
        },
    }
}

/// What tells a flagged row's buttons apart from every other row's of its
/// name, by the hub's name key: the first groups of its key fingerprint,
/// and, when another row
/// has the very fingerprint, as a copy under another machine ID has, the
/// first groups of its machine ID too.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ToldApart {
    key: String,
    id_groups: Option<String>,
}

/// The fewest first groups of `row`'s fingerprint, at least one, that no
/// other of `rows` under its name key begins with, joined as the
/// fingerprint writes them. Two rows that take as many groups each differ
/// in them, and two that take a different number differ in length, so no
/// two keyed names of one hostname are the same. Rows under one fingerprint
/// take it whole, and as few first groups of the machine ID as differ. None
/// when the fingerprint gives no group.
pub(super) fn told_apart(row: &HubAgentDto, rows: &[HubAgentDto]) -> Option<ToldApart> {
    let groups = fingerprint::rules::groups(&row.fingerprint);
    if groups.is_empty() {
        return None;
    }
    let others: Vec<(&HubAgentDto, Vec<String>)> = rows
        .iter()
        .filter(|other| other.name_key == row.name_key)
        .filter(|other| !(other.machine_id == row.machine_id && other.key == row.key))
        .map(|other| (other, fingerprint::rules::groups(&other.fingerprint)))
        .collect();
    let (key, twins) = match fewest_apart(&groups, others.iter().map(|(_, theirs)| theirs)) {
        Some(key) => (key, None),
        None => {
            let twins = others
                .iter()
                .filter(|(_, theirs)| *theirs == groups)
                .map(|(other, _)| split_id(&other.machine_id));
            (groups.join("-"), Some(twins.collect::<Vec<_>>()))
        }
    };
    let id_groups = twins.map(|twins| {
        let own = split_id(&row.machine_id);
        fewest_apart(&own, twins.iter()).unwrap_or_else(|| own.join("-"))
    });
    Some(ToldApart { key, id_groups })
}

/// The groups of a machine ID, as its hyphens part them.
pub(super) fn split_id(machine_id: &str) -> Vec<String> {
    machine_id.split('-').map(str::to_owned).collect()
}

/// The fewest first of `own` groups, at least one, that none of `others`
/// begins with, joined by hyphens; none when every group of `own` is
/// another's too.
pub(super) fn fewest_apart<'a>(
    own: &[String],
    others: impl Iterator<Item = &'a Vec<String>> + Clone,
) -> Option<String> {
    (1..=own.len())
        .find(|n| {
            others
                .clone()
                .all(|theirs| theirs.get(..*n) != own.get(..*n))
        })
        .and_then(|n| own.get(..n))
        .map(|taken| taken.join("-"))
}

/// The notes in `row`'s Note column, in order: that it came back after the
/// recovery, that it shares its machine ID or its name, the machine its
/// hostname looks like, the second computer the hub refused under its ID
/// (decision 150), and the builds that don't read each other's messages
/// (#2031).
pub(crate) fn row_notes(row: &HubAgentDto) -> Vec<Words> {
    [
        row.recovered.then(|| bare(msg::UI_MACHINES_RECOVERED)),
        row.shares_id.then(|| bare(msg::UI_MACHINES_SHARES_ID)),
        row.shares_name.then(|| bare(msg::UI_MACHINES_SHARES_NAME)),
        row.looks_like.as_ref().map(|like| Words {
            id: msg::UI_MACHINES_LOOKS_LIKE,
            args: vec![("hostname", MsgArg::Text(like.hostname.clone()))],
        }),
        second_computer(row),
        row.refused_connection
            .as_ref()
            .map(|refused| crate::dashboard::refused_connection_words(&row.hostname, refused)),
        (row.status == AgentStatusDto::Pending && row.summary.is_none())
            .then(|| bare(msg::UI_MACHINES_SUMMARY_UNKNOWN_NOTE)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The words of `id`, which takes no arguments.
fn bare(id: MessageId) -> Words {
    Words { id, args: vec![] }
}

/// What `rows` say pairing changes on `machine` now, which its open review
/// follows (#2218): none when they no longer list it, and then the review
/// keeps what it last showed.
pub(crate) fn summary_now(
    machine: &HubAgentDto,
    rows: &[HubAgentDto],
) -> Option<Option<PairingSummaryDto>> {
    rows.iter()
        .find(|row| row.machine_id == machine.machine_id && row.key == machine.key)
        .map(|row| row.summary.clone())
}

/// What an open review shows of what pairing changes on its machine
/// (#2218): what the machine last said, and how many times that changed
/// since the review opened, so each change is seen and told, not only the
/// first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReviewedSummary {
    pub(crate) said: Option<PairingSummaryDto>,
    pub(crate) changes: u64,
}

impl ReviewedSummary {
    /// What a review opens on: what the row of `machine` says.
    pub(crate) fn opened(machine: &HubAgentDto) -> Self {
        Self {
            said: machine.summary.clone(),
            changes: 0,
        }
    }

    /// What the review shows once the list reads `rows`: as it was while
    /// they say the same of `machine`, or no longer list it.
    pub(crate) fn followed(&self, machine: &HubAgentDto, rows: &[HubAgentDto]) -> Self {
        match summary_now(machine, rows) {
            Some(said) if said != self.said => Self {
                said,
                changes: self.changes.saturating_add(1),
            },
            _ => self.clone(),
        }
    }

    /// Whether the reader is told of a change since the review showed
    /// `before` changes, none before it was first drawn.
    pub(crate) fn tells(&self, before: Option<u64>) -> bool {
        self.changes > before.unwrap_or(0)
    }

    /// What the review says above the words of how often they changed: none
    /// while they are as it opened.
    pub(crate) fn changed(&self) -> Option<Words> {
        (self.changes > 0).then(|| Words {
            id: msg::UI_MACHINES_SUMMARY_CHANGES,
            args: vec![("count", MsgArg::Count(self.changes))],
        })
    }
}

/// The messages that say a pairing summary to one reader: the person at the
/// hub (#2218), or at the machine that pairs (#2219).
pub(crate) struct SummaryMessages {
    /// Said when there is no summary to say.
    pub(crate) unknown: MessageId,
    pub(crate) pauses: ListMessages,
    pub(crate) commands_on: MessageId,
    pub(crate) commands_off: MessageId,
    /// Said of a machine that asks first (#2220), which only the hub says
    /// of another: none in a machine's own words, which say the answer that
    /// pairing keeps.
    pub(crate) commands_ask: Option<MessageId>,
    pub(crate) left_out: ListMessages,
}

/// The messages that say a list with none of it, all of it, or the first of
/// it and how many more.
pub(crate) struct ListMessages {
    pub(crate) none: MessageId,
    pub(crate) all: MessageId,
    pub(crate) first: MessageId,
}

impl ListMessages {
    fn say(&self, names: &[String], more: u64) -> Words {
        let joined = MsgArg::Text(names.join(", "));
        match (names.is_empty(), more) {
            (true, _) => bare(self.none),
            (false, 0) => Words {
                id: self.all,
                args: vec![("names", joined)],
            },
            (false, more) => Words {
                id: self.first,
                args: vec![("names", joined), ("more", MsgArg::Count(more))],
            },
        }
    }
}

impl SummaryMessages {
    /// The sentences of `summary`, in order: what waits for the hub's
    /// grant, whether the machine takes the hub's commands or asks first,
    /// and what its report leaves out.
    pub(crate) fn say(&self, summary: Option<&PairingSummaryDto>) -> Vec<Words> {
        let Some(summary) = summary else {
            return vec![bare(self.unknown)];
        };
        vec![
            self.pauses.say(&summary.pausing, summary.pausing_more),
            bare(match self.commands_ask.filter(|_| summary.consent) {
                Some(ask) => ask,
                None if summary.hub_commands => self.commands_on,
                None => self.commands_off,
            }),
            self.left_out.say(&summary.left_out, summary.left_out_more),
        ]
    }
}

/// What the hub's page says of a waiting machine.
const OF_A_WAITING_MACHINE: SummaryMessages = SummaryMessages {
    unknown: msg::UI_MACHINES_SUMMARY_UNKNOWN,
    pauses: ListMessages {
        none: msg::UI_MACHINES_SUMMARY_PAUSES_NONE,
        all: msg::UI_MACHINES_SUMMARY_PAUSES,
        first: msg::UI_MACHINES_SUMMARY_PAUSES_MORE,
    },
    commands_on: msg::UI_MACHINES_SUMMARY_COMMANDS_ON,
    commands_off: msg::UI_MACHINES_SUMMARY_COMMANDS_OFF,
    commands_ask: Some(msg::UI_MACHINES_SUMMARY_COMMANDS_ASK),
    left_out: ListMessages {
        none: msg::UI_MACHINES_SUMMARY_LEFT_OUT_NONE,
        all: msg::UI_MACHINES_SUMMARY_LEFT_OUT,
        first: msg::UI_MACHINES_SUMMARY_LEFT_OUT_MORE,
    },
};

/// The sentences an approval review says of what pairing changes on a
/// machine (#2218), or that the machine hasn't said.
pub(crate) fn summary_paragraphs(summary: Option<&PairingSummaryDto>) -> Vec<Words> {
    OF_A_WAITING_MACHINE.say(summary)
}

/// The name of `row`'s checkbox in the review of approving several machines
/// in one list (decision 185), told apart beside the waiting `rows` as its
/// Approve button is, so no two boxes, and no box and its row's button,
/// differ in how they tell a machine apart.
pub(crate) fn choice_words(row: &HubAgentDto, rows: &[HubAgentDto]) -> Words {
    action_words(row, RowAction::Choose, rows)
}

/// What `row`'s checkbox in that review says under its name, whole
/// sentences in order: its machine ID, then each warning the single review
/// gives ([`review_warnings`]). Every box is of a machine back after the
/// recovery, so none notes it.
pub(crate) fn choice_description(row: &HubAgentDto) -> Vec<Words> {
    let id = Words {
        id: msg::UI_MACHINES_CHOOSE_ID,
        args: vec![("id", MsgArg::Text(row.machine_id.clone()))],
    };
    std::iter::once(id).chain(review_warnings(row)).collect()
}

/// The warnings the review of approving `row` shows after its fingerprint,
/// in order: that another machine waits under its machine ID, that another
/// has its name, and the machine its hostname looks like.
pub(crate) fn review_warnings(row: &HubAgentDto) -> Vec<Words> {
    [
        row.shares_id.then(|| Words {
            id: msg::UI_MACHINES_REVIEW_SHARES_ID,
            args: vec![("hostname", MsgArg::Text(row.hostname.clone()))],
        }),
        row.shares_name.then(|| Words {
            id: msg::UI_MACHINES_REVIEW_SHARES_NAME,
            args: vec![],
        }),
        // A machine back after the recovery was never paired here, so its
        // warning doesn't say to check the pairing.
        row.looks_like.as_ref().map(|like| Words {
            id: if row.recovered {
                msg::UI_MACHINES_REVIEW_LOOKALIKE_RECOVERED
            } else {
                msg::UI_MACHINES_REVIEW_LOOKALIKE
            },
            args: vec![("hostname", MsgArg::Text(like.hostname.clone()))],
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the row's note says of the second computer the hub last refused
/// under its machine ID (decision 150): that the hub refused it, how long
/// ago, and that the ways back are in the warning about the machine above
/// the tables. `None` when the hub refused none. A time the page can't read
/// still flags the machine, without how long ago: the flag is what the
/// person mustn't miss.
pub(crate) fn second_computer(row: &HubAgentDto) -> Option<Words> {
    let at = row.second_machine_at.as_deref()?;
    let hostname = ("hostname", MsgArg::Text(row.hostname.clone()));
    Some(match refused_seconds_ago(row, at) {
        Some(seconds) => Words {
            id: msg::UI_MACHINES_SECOND_COMPUTER,
            args: vec![
                hostname,
                ("duration", MsgArg::DurationMs(shown_ms(seconds))),
            ],
        },
        None => Words {
            id: msg::UI_MACHINES_SECOND_COMPUTER_UNTIMED,
            args: vec![hostname],
        },
    })
}

/// The arguments of a refusal the hub sent of a machine on the tab, each
/// instant the hub sent without a zone read in the `viewer`'s zone, as the
/// tab writes its other times: the hub can't know the zone of the browser
/// that asked. An approval refused `waiting-name-taken` names when the
/// machine holding the name was last seen.
pub(crate) fn in_viewer_zone(
    args: Vec<(String, MsgArg)>,
    viewer: Option<&IanaZone>,
) -> Vec<(String, MsgArg)> {
    args.into_iter()
        .map(|(name, arg)| match arg {
            MsgArg::Timestamp { utc_ms, zone: None } => (
                name,
                MsgArg::Timestamp {
                    utc_ms,
                    zone: viewer.cloned(),
                },
            ),
            arg => (name, arg),
        })
        .collect()
}

/// What the row's note says of the hub its machine left, while the hub
/// shows it (#2078): that the machine's person said that hub, named by its
/// fingerprint when the machine could say it, is gone for good and that no
/// other machine still maintains under its leases, when they said so and
/// when the hold it ended would have run out, both by the machine's clock,
/// in the `viewer`'s zone. A hold whose end the page can't read reads as one
/// that couldn't be read. `None` when the machine said nothing, or the hub's
/// time of the statement can't be read, which no hub sends.
pub(crate) fn old_hub_gone(row: &HubAgentDto, viewer: Option<&IanaZone>) -> Option<Words> {
    let said = row.old_hub_gone.as_ref()?;
    let instant = |at: &str| {
        let utc_ms = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
        Some(MsgArg::Timestamp {
            utc_ms,
            zone: viewer.cloned(),
        })
    };
    let at = instant(&said.stated_at)?;
    let until = said.hold_until.as_deref().and_then(instant);
    let case = match (&said.fingerprint, &until) {
        (Some(_), Some(_)) => "named-ended",
        (Some(_), None) => "named",
        (None, Some(_)) => "ended",
        (None, None) => "neither",
    };
    let mut args = vec![
        ("hostname", MsgArg::Text(row.hostname.clone())),
        ("case", MsgArg::Text(case.to_owned())),
        ("at", at),
    ];
    if let Some(hub) = &said.fingerprint {
        args.push(("hub", MsgArg::Text(hub.clone())));
    }
    if let Some(until) = until {
        args.push(("until", until));
    }
    Some(Words {
        id: msg::UI_MACHINES_OLD_HUB_GONE,
        args,
    })
}

/// What the row's note says of the hold after leaving its machine told the
/// hub of, while it runs (#2078): that the machine left its previous hub
/// and is held until when, by the hub's clock in the `viewer`'s zone, and
/// what the hub doesn't maintain until then. `None` when no hold runs, or
/// its end can't be read, which no hub sends.
pub(crate) fn held_after_leaving(row: &HubAgentDto, viewer: Option<&IanaZone>) -> Option<Words> {
    let held = row.held_after_leaving.as_ref()?;
    let utc_ms = held.until.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    Some(Words {
        id: msg::UI_MACHINES_HELD_AFTER_LEAVING,
        args: vec![
            ("hostname", MsgArg::Text(row.hostname.clone())),
            (
                "until",
                MsgArg::Timestamp {
                    utc_ms,
                    zone: viewer.cloned(),
                },
            ),
        ],
    })
}

/// The warning above the tables for one machine the hub refused a second
/// computer for: its words, which name the machine and end where the
/// command is to be typed, and that command's words, each kept whole on a
/// line (decision 150).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaysBack {
    pub(crate) words: Words,
    pub(crate) command: Vec<String>,
}

/// The warnings for the machines of `rows` the hub refused a second
/// computer for, in their order: the page gives the waiting machines', then
/// the approved ones', as its tables stand.
pub(crate) fn ways_back<'a>(rows: impl IntoIterator<Item = &'a HubAgentDto>) -> Vec<WaysBack> {
    rows.into_iter()
        .filter(|row| row.second_machine_at.is_some())
        .map(|row| WaysBack {
            words: Words {
                id: msg::UI_MACHINES_SECOND_COMPUTER_WAYS_BACK,
                args: vec![("hostname", MsgArg::Text(row.hostname.clone()))],
            },
            command: forget_command(&row.hostname),
        })
        .collect()
}

/// The command that forgets the computer the hub took as `hostname`, word
/// by word, as a POSIX shell reads it: a hostname of anything but ASCII
/// letters, digits, dots, hyphens and underscores (a Mac's "Demo's MacBook
/// Pro") is quoted, and one that starts with a hyphen is joined to the
/// option, so it isn't read as an option itself. Quoted here rather than
/// by `shell_words`, as the daemon quotes, since the web UI doesn't depend
/// on it for one rule.
pub(super) fn forget_command(hostname: &str) -> Vec<String> {
    let plain = hostname
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let quoted = if plain {
        hostname.to_owned()
    } else {
        format!("'{}'", hostname.replace('\'', r"'\''"))
    };
    let mut command = vec!["ladderback".to_owned(), "pairing-token".to_owned()];
    if hostname.starts_with('-') {
        command.push(format!("--forget-computer={quoted}"));
    } else {
        command.extend(["--forget-computer".to_owned(), quoted]);
    }
    command
}

/// How many whole seconds before the hub's latest read of `row` the hub
/// refused a second computer, `at` (RFC 3339), by the hub's clock, as the
/// row's other times: its now is when the row's status began and
/// `seconds_ago` after, so a browser whose clock is wrong reads it right. A
/// refusal after that now, by a clock set back, was none ago. `None` when
/// either time can't be read or the hub's now is out of range.
pub(super) fn refused_seconds_ago(row: &HubAgentDto, at: &str) -> Option<u64> {
    let at = at.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let since = row.since.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let now = i64::try_from(row.seconds_ago)
        .ok()?
        .checked_mul(1000)?
        .checked_add(since)?;
    Some(u64::try_from(now.saturating_sub(at) / 1000).unwrap_or(0))
}

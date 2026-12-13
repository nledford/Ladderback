//! The Machines tab's list of the machines waiting after the hub's recovery
//! (§16, decision 185): when "Approve several machines" shows, which rows
//! its review lists, which boxes it sends and what keeps it from sending
//! them, and what it says once the hub approved them. Decided here, on the
//! host; `settings/machines/several.rs` draws it.

use api::{AgentStatusDto, ErrorCode, HubAgentDto, MsgArg};
use l10n::msg;

use crate::wording::Words;

/// How the line above the waiting machines' table holds the button that
/// opens the list's review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeveralShown {
    /// No machine back after the recovery is shown: nothing is drawn.
    Hidden,
    /// One is: the line keeps its room, the button undrawn and out of reach,
    /// so the table doesn't move when a second one comes.
    KeptRoom,
    /// Two or more are: the button shows.
    Offered,
}

impl SeveralShown {
    /// Whether the line is drawn, and if so whether its button can be
    /// reached: `None` draws nothing, `Some(false)` keeps the room.
    pub(crate) fn reachable(self) -> Option<bool> {
        match self {
            Self::Hidden => None,
            Self::KeptRoom => Some(false),
            Self::Offered => Some(true),
        }
    }
}

/// How the line shows beside the waiting `rows` the page shows.
pub(crate) fn several_shown(rows: &[HubAgentDto]) -> SeveralShown {
    match rows.iter().filter(|row| row.recovered).take(2).count() {
        0 => SeveralShown::Hidden,
        1 => SeveralShown::KeptRoom,
        _ => SeveralShown::Offered,
    }
}

/// The rows the list's review holds: the machines back after the recovery
/// among the waiting `rows`, in their order.
pub(crate) fn choosable(rows: &[HubAgentDto]) -> Vec<HubAgentDto> {
    rows.iter().filter(|row| row.recovered).cloned().collect()
}

/// What the page says once the hub approved `count` machines of the list.
pub(crate) fn approved_many(count: usize) -> Words {
    Words {
        id: msg::UI_MACHINES_SEVERAL_APPROVED,
        args: vec![(
            "count",
            MsgArg::Count(u64::try_from(count).unwrap_or(u64::MAX)),
        )],
    }
}

/// The machines of the review's boxes, each beside whether it is ticked,
/// that are ticked, in the review's order: only those are sent, since each
/// tick is the person's word that they compared that fingerprint.
pub(crate) fn ticked<'a>(
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
) -> Vec<HubAgentDto> {
    choices
        .into_iter()
        .filter(|(_, ticked)| *ticked)
        .map(|(row, _)| row.clone())
        .collect()
}

/// What a press of the review's button leaves on a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Its error, if any, is cleared: what keeps the list from being sent
    /// is decided again.
    Cleared,
    /// Its machine no longer waits: it says so, kept while the review is
    /// open.
    Gone,
}

/// What a press of the review's button decides: each box's mark, in the
/// review's order, and what keeps the list from being sent, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pressed {
    pub(crate) marks: Vec<Mark>,
    pub(crate) problem: Option<ChoiceProblem>,
}

/// What a press decides of the review's boxes, each its machine beside
/// whether it is ticked and whether it is already marked gone, against the
/// `live` rows, read on the press whether the lists are paused or not: a
/// box marked gone stays gone, a box whose machine `live` no longer lists
/// waiting becomes gone, and every other box's error is cleared, so a
/// problem the reader since fixed isn't said again.
pub(crate) fn pressed<'a>(
    boxes: impl IntoIterator<Item = (&'a HubAgentDto, bool, bool)>,
    live: &[HubAgentDto],
) -> Pressed {
    let boxes: Vec<(&HubAgentDto, bool, bool)> = boxes.into_iter().collect();
    let marks: Vec<Mark> = boxes
        .iter()
        .map(|(row, _, gone)| {
            if *gone || !still_waits(row, live) {
                Mark::Gone
            } else {
                Mark::Cleared
            }
        })
        .collect();
    let gone: Vec<usize> = marks
        .iter()
        .enumerate()
        .filter(|(_, mark)| **mark == Mark::Gone)
        .map(|(index, _)| index)
        .collect();
    let problem = choice_problem(boxes.iter().map(|(row, ticked, _)| (*row, *ticked)), &gone);
    Pressed { marks, problem }
}

/// The places of the `snapshot` rows to mark gone, while the review is
/// `open`, as the `live` rows the page shows change: none while the
/// approval is `busy` on its way or once the review closed, since the hub's
/// own approval takes the machines out of the list.
pub(crate) fn marked_live(
    snapshot: &[HubAgentDto],
    live: &[HubAgentDto],
    open: bool,
    busy: bool,
) -> Vec<usize> {
    if !open || busy {
        return Vec::new();
    }
    gone_choices(snapshot, live)
}

/// What keeps the review from sending the boxes as they are ticked, before
/// the hub is asked and the step-up spent. The hub refuses each anyway, but
/// only once the step-up is spent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceProblem {
    /// No box is ticked.
    Empty,
    /// The box at `first`, the first ticked one whose machine no longer
    /// waits, can't be approved.
    Gone { first: usize },
    /// The box at `later`, of the machine `hostname`, is ticked under the
    /// machine ID of an earlier ticked box: at most one machine is ever
    /// approved under a machine ID.
    SharedId { later: usize, hostname: String },
    /// The box at `later`, of the machine `hostname`, is ticked under the
    /// name of an earlier ticked box: at most one machine is ever approved
    /// under a name.
    SharedName { later: usize, hostname: String },
}

impl ChoiceProblem {
    /// The box focus goes to, by its place in the review: the first box,
    /// the first gone one, or the later of the two under one machine ID or
    /// name.
    pub(crate) fn focused(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Gone { first } => *first,
            Self::SharedId { later, .. } | Self::SharedName { later, .. } => *later,
        }
    }

    /// What the group of boxes says of it: nothing of a gone box, which
    /// says it on its own.
    pub(crate) fn words(&self) -> Option<Words> {
        match self {
            Self::Empty => Some(Words {
                id: msg::UI_MACHINES_CHOOSE_NONE,
                args: Vec::new(),
            }),
            Self::Gone { .. } => None,
            Self::SharedId { hostname, .. } => Some(Words {
                id: msg::UI_MACHINES_CHOOSE_SHARED_ID,
                args: vec![("hostname", MsgArg::Text(hostname.clone()))],
            }),
            Self::SharedName { hostname, .. } => Some(Words {
                id: msg::UI_MACHINES_CHOOSE_SHARED_NAME,
                args: vec![("hostname", MsgArg::Text(hostname.clone()))],
            }),
        }
    }

    /// What the focused box says of it: nothing of an empty list, whose
    /// group says it.
    pub(crate) fn box_words(&self) -> Option<Words> {
        match self {
            Self::Empty => None,
            Self::Gone { .. } => Some(gone_mark()),
            Self::SharedId { .. } | Self::SharedName { .. } => self.words(),
        }
    }
}

/// What a box whose machine no longer waits says.
pub(crate) fn gone_mark() -> Words {
    Words {
        id: msg::UI_MACHINES_CHOOSE_GONE,
        args: Vec::new(),
    }
}

/// The places in the review of the `snapshot` rows whose machine, by machine
/// ID and key, the `live` rows no longer list as waiting: it was approved,
/// rejected or removed, or it lapsed.
pub(crate) fn gone_choices(snapshot: &[HubAgentDto], live: &[HubAgentDto]) -> Vec<usize> {
    snapshot
        .iter()
        .enumerate()
        .filter(|(_, row)| !still_waits(row, live))
        .map(|(index, _)| index)
        .collect()
}

/// Whether the `live` rows list `row`'s machine, by machine ID and key, as
/// waiting.
fn still_waits(row: &HubAgentDto, live: &[HubAgentDto]) -> bool {
    live.iter().any(|other| {
        other.status == AgentStatusDto::Pending
            && other.machine_id == row.machine_id
            && other.key == row.key
    })
}

/// What keeps the review's boxes, each beside whether it is ticked, from
/// being sent, the boxes at the places `gone` no longer waiting: none
/// ticked, a ticked box gone, or two ticked under one machine ID or name,
/// the first such pair in the review's order. `None` when they can be sent.
pub(crate) fn choice_problem<'a>(
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
    gone: &[usize],
) -> Option<ChoiceProblem> {
    let ticked: Vec<(usize, &HubAgentDto)> = choices
        .into_iter()
        .enumerate()
        .filter(|(_, (_, ticked))| *ticked)
        .map(|(index, (row, _))| (index, row))
        .collect();
    if ticked.is_empty() {
        return Some(ChoiceProblem::Empty);
    }
    if let Some((first, _)) = ticked.iter().find(|(index, _)| gone.contains(index)) {
        return Some(ChoiceProblem::Gone { first: *first });
    }
    let mut seen: Vec<&HubAgentDto> = Vec::new();
    for (index, row) in ticked {
        let (later, hostname) = (index, row.hostname.clone());
        if seen.iter().any(|other| other.machine_id == row.machine_id) {
            return Some(ChoiceProblem::SharedId { later, hostname });
        }
        if seen.iter().any(|other| other.name_key == row.name_key) {
            return Some(ChoiceProblem::SharedName { later, hostname });
        }
        seen.push(row);
    }
    None
}

/// The box a refusal of the hub concerns, by its place in the review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RefusedChoice {
    /// The machine of the box at `at` no longer waits.
    Gone { at: usize },
    /// The name of the machine of the box at `at` is held by the registered
    /// machine `holder`.
    NameTaken { at: usize, holder: String },
}

impl RefusedChoice {
    /// The box focus goes to, by its place in the review.
    pub(crate) fn focused(&self) -> usize {
        match self {
            Self::Gone { at } | Self::NameTaken { at, .. } => *at,
        }
    }

    /// Whether the box stays marked for the rest of the review: its
    /// machine no longer waits, which no later press changes.
    pub(crate) fn sticks(&self) -> bool {
        matches!(self, Self::Gone { .. })
    }

    /// What the box says of it.
    pub(crate) fn words(&self) -> Words {
        match self {
            Self::Gone { .. } => gone_mark(),
            Self::NameTaken { holder, .. } => Words {
                id: msg::UI_MACHINES_CHOOSE_NAME_TAKEN,
                args: vec![("holder", MsgArg::Text(holder.clone()))],
            },
        }
    }
}

/// The box of the review's boxes, each beside whether it is ticked, that
/// the hub's refusal `code` with its `args` concerns: a ticked machine that
/// no longer waits, or whose name a registered machine holds, found by its
/// machine ID. `None` for any other refusal, for one that names no ticked
/// box or leaves out the name's holder, which a correct hub never sends:
/// the review's alert says those alone.
pub(crate) fn refused_choice<'a>(
    code: ErrorCode,
    args: &[(String, MsgArg)],
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
) -> Option<RefusedChoice> {
    let text = |name: &str| {
        args.iter().find_map(|(arg, value)| match value {
            MsgArg::Text(text) if arg == name => Some(text.as_str()),
            _ => None,
        })
    };
    let holder = match code {
        ErrorCode::ApprovalNotWaiting => None,
        ErrorCode::ApprovalNameTaken => Some(text("holder")?.to_owned()),
        _ => return None,
    };
    let machine_id = text("machine_id")?;
    let at = choices
        .into_iter()
        .position(|(row, ticked)| ticked && row.machine_id == machine_id)?;
    Some(match holder {
        Some(holder) => RefusedChoice::NameTaken { at, holder },
        None => RefusedChoice::Gone { at },
    })
}

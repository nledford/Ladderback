//! The Machines tab's list of the machines waiting after the hub's recovery
//! (§16, decision 185): when "Approve several machines" shows, which rows
//! its review lists, which boxes it sends and what keeps it from sending
//! them, and what it says once the hub approved them. Decided here, on the
//! host; `settings/machines/several.rs` draws it.

use api::{HubAgentDto, MsgArg};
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

/// What keeps the review from sending the boxes as they are ticked, before
/// the hub is asked and the step-up spent. The hub refuses both anyway, but
/// only as a body it can't take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChoiceProblem {
    /// No box is ticked.
    Empty,
    /// The box at `later`, of the machine `hostname`, is ticked under the
    /// machine ID of an earlier ticked box: at most one machine is ever
    /// approved under a machine ID.
    SharedId { later: usize, hostname: String },
}

impl ChoiceProblem {
    /// The box focus goes to, by its place in the review: the first box,
    /// or the later of the two under one machine ID.
    pub(crate) fn focused(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::SharedId { later, .. } => *later,
        }
    }

    /// What the group of boxes says of it.
    pub(crate) fn words(&self) -> Words {
        match self {
            Self::Empty => Words {
                id: msg::UI_MACHINES_CHOOSE_NONE,
                args: Vec::new(),
            },
            Self::SharedId { hostname, .. } => Words {
                id: msg::UI_MACHINES_CHOOSE_SHARED_ID,
                args: vec![("hostname", MsgArg::Text(hostname.clone()))],
            },
        }
    }
}

/// What keeps the review's boxes, each beside whether it is ticked, from
/// being sent: none ticked, or two ticked under one machine ID, the first
/// such pair in the review's order. `None` when they can be sent.
pub(crate) fn choice_problem<'a>(
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
) -> Option<ChoiceProblem> {
    let mut seen: Vec<&str> = Vec::new();
    for (index, (row, ticked)) in choices.into_iter().enumerate() {
        if !ticked {
            continue;
        }
        if seen.contains(&row.machine_id.as_str()) {
            return Some(ChoiceProblem::SharedId {
                later: index,
                hostname: row.hostname.clone(),
            });
        }
        seen.push(&row.machine_id);
    }
    seen.is_empty().then_some(ChoiceProblem::Empty)
}

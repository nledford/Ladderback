//! The Machines tab's list of the machines waiting after the hub's recovery
//! (§16, decision 185): when "Approve several machines" shows, which rows
//! its review lists, which boxes it sends and what keeps it from sending
//! them, and what it says once the hub approved them. Decided here, on the
//! host; `settings/machines/several.rs` draws it.

use api::HubAgentDto;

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
        todo!("{self:?}")
}
}

/// How the line shows beside the waiting `rows` the page shows.
pub(crate) fn several_shown(rows: &[HubAgentDto]) -> SeveralShown {
    todo!("{rows:?}")
}

/// The rows the list's review holds: the machines back after the recovery
/// among the waiting `rows`, in their order.
pub(crate) fn choosable(rows: &[HubAgentDto]) -> Vec<HubAgentDto> {
    todo!("{rows:?}")
}

/// What the page says once the hub approved `count` machines of the list.
pub(crate) fn approved_many(count: usize) -> Words {
    todo!("{count}")
}

/// The machines of the review's boxes, each beside whether it is ticked,
/// that are ticked, in the review's order: only those are sent, since each
/// tick is the person's word that they compared that fingerprint.
pub(crate) fn ticked<'a>(
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
) -> Vec<HubAgentDto> {
    todo!("{:?}", choices.into_iter().count())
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
        todo!("{self:?}")
}

    /// What the group of boxes says of it.
    pub(crate) fn words(&self) -> Words {
        todo!("{self:?}")
}
}

/// What keeps the review's boxes, each beside whether it is ticked, from
/// being sent: none ticked, or two ticked under one machine ID, the first
/// such pair in the review's order. `None` when they can be sent.
pub(crate) fn choice_problem<'a>(
    choices: impl IntoIterator<Item = (&'a HubAgentDto, bool)>,
) -> Option<ChoiceProblem> {
    todo!("{:?}", choices.into_iter().count())
}

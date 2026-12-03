//! What the hub's own card says of a backup its Back up menu starts
//! (decision 175; #1953, #1954), decided on the host: the line beside the
//! Back up button while the start is on its way and once the hub answered,
//! the sentence in the card when the hub didn't confirm the start within
//! its patience or refused it, and when each goes, which is when the card
//! shows that plan's run or at the next press. `dashboard_page.rs` draws
//! them.

use api::{HubMachineDto, MachinePlanRunDto, MsgArg};
use l10n::msg;

use crate::components::alert::rules::AlertTone;
use crate::repositories::Sentence;
use crate::wording::Words;

/// How a start from the Back up menu stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The request is on its way to the hub.
    Starting,
    /// The hub answered that it queued the backup.
    Started,
    /// The hub didn't answer within the start's patience, or the request
    /// failed: the hub may have queued it all the same, so it isn't said
    /// as not started.
    Unconfirmed,
    /// The hub refused the start, for the reason its sentence says.
    Refused(Sentence),
}

/// The latest start from the Back up menu: the press it came from, its
/// plan, that plan's last run as the card showed it at the press, so a run
/// since is told apart, and how it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Start {
    press: u64,
    plan: String,
    before: Option<MachinePlanRunDto>,
    standing: Standing,
}

/// What the card's alert says of a start: its tone, its words, and the
/// hub's own sentence of a refusal after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartAlert {
    pub(crate) tone: AlertTone,
    pub(crate) words: Words,
    pub(crate) refusal: Option<Sentence>,
}

/// Each line the button's row can show of `plan`, starting and started:
/// the line keeps the room of the longest of them all, so it moves
/// nothing as it comes, changes and goes.
pub(crate) fn lines_of(_plan: &str) -> [Words; 2] {
    todo!("#1953")
}

impl Start {
    /// The press numbered `press` of the row of `plan`, on a card that
    /// shows `machine`: on its way to the hub.
    pub(crate) fn pressed(_press: u64, _plan: &str, _machine: Option<&HubMachineDto>) -> Self {
        todo!("#1953")
    }

    /// Lands the hub's answer to the press numbered `press` as `standing`,
    /// on that press's start only. Whether it landed.
    pub(crate) fn answered(_start: &mut Option<Self>, _press: u64, _standing: Standing) -> bool {
        todo!("#1953")
    }

    /// Whether the start's request is still on its way.
    pub(crate) fn on_its_way(&self) -> bool {
        todo!("#1953")
    }

    /// The line beside the Back up button, naming the plan.
    pub(crate) fn line(&self) -> Option<Words> {
        todo!("#1953")
    }

    /// The alert in the card, naming the plan.
    pub(crate) fn alert(&self, _patience_s: u64) -> Option<StartAlert> {
        todo!("#1954")
    }

    /// Whether what the card says of this start goes, as the card of
    /// `machine` shows the plan's run.
    pub(crate) fn goes(&self, _machine: &HubMachineDto) -> bool {
        todo!("#1954")
    }
}

#[cfg(test)]
mod tests;

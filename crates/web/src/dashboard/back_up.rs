//! What the hub's own card says of a backup its Back up menu starts
//! (decision 175; #1953, #1954), decided on the host: the line beside the
//! Back up button while the start is on its way and once the hub answered,
//! the sentence in the card when the hub didn't confirm the start within
//! its patience or refused it, and when each goes, which is when the card
//! shows that plan's run or at the next press. `dashboard_page.rs` draws
//! them.

use api::{HubMachineDto, MachinePlanRunDto, MsgArg};
use l10n::msg;

use super::{ended, millis};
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
/// plan, that plan's last run as the hub's live machine had it at the
/// press, even while a pause holds the card, so a run since is told apart,
/// and how it stands.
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

/// The last run the card of `machine` shows of `plan`.
fn last_run<'a>(machine: &'a HubMachineDto, plan: &str) -> Option<&'a MachinePlanRunDto> {
    machine
        .plans
        .as_ref()?
        .plans
        .iter()
        .find(|listed| listed.plan == plan)?
        .last_run
        .as_ref()
}

/// The words that name `plan`.
fn naming(plan: &str) -> Vec<(&'static str, MsgArg)> {
    vec![("plan", MsgArg::Text(plan.to_owned()))]
}

/// Each line the button's row can show of `plan`, starting and started:
/// the line keeps the room of the longest of them all, so it moves
/// nothing as it comes, changes and goes.
pub(crate) fn lines_of(plan: &str) -> [Words; 2] {
    [
        Words {
            id: msg::UI_DASHBOARD_BACKUP_STARTING,
            args: naming(plan),
        },
        Words {
            id: msg::UI_BACKUP_STARTED,
            args: naming(plan),
        },
    ]
}

impl Start {
    /// The press numbered `press` of the row of `plan`, the hub's own
    /// machine live as `machine`: on its way to the hub.
    pub(crate) fn pressed(press: u64, plan: &str, machine: Option<&HubMachineDto>) -> Self {
        Self {
            press,
            plan: plan.to_owned(),
            before: machine.and_then(|machine| last_run(machine, plan)).cloned(),
            standing: Standing::Starting,
        }
    }

    /// Lands the hub's answer to the press numbered `press` as `standing`,
    /// on that press's start only: a later press's start keeps its own,
    /// and a start gone stays gone. Whether it landed.
    pub(crate) fn answered(start: &mut Option<Self>, press: u64, standing: Standing) -> bool {
        match start {
            Some(start) if start.press == press => {
                start.standing = standing;
                true
            }
            _ => false,
        }
    }

    /// Whether the start's request is still on its way: the Back up button
    /// is busy meanwhile.
    pub(crate) fn on_its_way(&self) -> bool {
        self.standing == Standing::Starting
    }

    /// The line beside the Back up button, naming the plan: starting while
    /// the request is on its way, started once the hub answered. None once
    /// the hub didn't confirm it or refused it, which the alert says.
    pub(crate) fn line(&self) -> Option<Words> {
        let [starting, started] = lines_of(&self.plan);
        match self.standing {
            Standing::Starting => Some(starting),
            Standing::Started => Some(started),
            Standing::Unconfirmed | Standing::Refused(_) => None,
        }
    }

    /// The alert in the card, naming the plan: a warning when the hub
    /// didn't confirm the start within `patience_s` seconds, as it may
    /// still start; an error when it refused it, its own reason after.
    pub(crate) fn alert(&self, patience_s: u64) -> Option<StartAlert> {
        match &self.standing {
            Standing::Starting | Standing::Started => None,
            Standing::Unconfirmed => {
                let mut args = naming(&self.plan);
                args.push(("seconds", MsgArg::Count(patience_s)));
                Some(StartAlert {
                    tone: AlertTone::Warning,
                    words: Words {
                        id: msg::UI_DASHBOARD_BACKUP_UNCONFIRMED,
                        args,
                    },
                    refusal: None,
                })
            }
            Standing::Refused(sentence) => Some(StartAlert {
                tone: AlertTone::Error,
                words: Words {
                    id: msg::UI_DASHBOARD_BACKUP_REFUSED,
                    args: naming(&self.plan),
                },
                refusal: Some(sentence.clone()),
            }),
        }
    }

    /// Whether what the card says of this start goes, as the card of
    /// `machine` shows the plan's run since the press: a last run other
    /// than the one the live machine had then, and no older, so a card
    /// held by a pause shows none. A run running goes it, or one ended,
    /// since a queued run the card doesn't show; but while a run was queued
    /// or running at the press, only a later run running does, never that
    /// run's own end, which isn't this press's. Never while the request is
    /// on its way: its answer is said first.
    pub(crate) fn goes(&self, machine: &HubMachineDto) -> bool {
        if self.standing == Standing::Starting {
            return false;
        }
        let Some(run) = last_run(machine, &self.plan) else {
            return false;
        };
        let Some(before) = &self.before else {
            return run.status == "running" || ended(&run.status);
        };
        run != before
            && millis(&run.at) >= millis(&before.at)
            && (run.status == "running" || (ended(&before.status) && ended(&run.status)))
    }
}

#[cfg(test)]
mod tests;

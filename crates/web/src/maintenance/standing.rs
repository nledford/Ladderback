//! The repository as the status summary tells it, while this agent
//! maintains it (technical design §4.4; decision 184).

use api::{
    MaintainedRepositoryDto, MaintenanceStandingDto, RepositoryAttentionDto,
    RepositoryConditionDto, RepositoryMaintenanceDto,
};
use l10n::{MessageId, msg};

/// A repository to pick: its alias, whether this agent maintains it, where
/// this paired machine stands on maintaining it, and who its entry asks to
/// maintain it.
pub(crate) type Pickable = (
    String,
    bool,
    Option<MaintenanceStandingDto>,
    RepositoryMaintenanceDto,
);

/// What a refusal does to the list already shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListRefusal {
    Show,
    Keep,
}

/// Only an initial refusal replaces the absent list with an error.
pub(crate) fn list_refusal(first: bool) -> ListRefusal {
    if first {
        ListRefusal::Show
    } else {
        ListRefusal::Keep
    }
}

/// Remember the switch immediately, without disturbing the last standing.
pub(crate) fn remember(rows: &mut Option<Vec<Pickable>>, alias: &str, maintained: bool) {
    for row in rows.iter_mut().flatten() {
        if row.0 == alias {
            row.1 = maintained;
            row.3 = if maintained {
                RepositoryMaintenanceDto::Local
            } else {
                RepositoryMaintenanceDto::None
            };
        }
    }
}

/// The introduction reflects who maintains the repository.
pub(crate) fn intro(maintained: bool) -> MessageId {
    if maintained {
        msg::UI_MAINTENANCE_BODY
    } else {
        msg::UI_MAINTENANCE_ELSEWHERE
    }
}

/// Maintenance details are visible only while this agent maintains it.
pub(crate) fn visible<T>(maintained: bool, value: Option<T>) -> Option<T> {
    if maintained { value } else { None }
}

/// The repository as the status summary read last tells it, while this
/// agent maintains it: its last check and its scheduled runs skipped at
/// least three times in a row (decision 184, points 6 and 7). Each read is
/// numbered when it is sent, and only the newest one's answer is shown, so
/// an older answer that arrives last never replaces a newer one, as the
/// stats' looks do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Standing {
    /// `None` until read, and for a repository the summary doesn't show.
    pub(crate) shown: Option<MaintainedRepositoryDto>,
    /// What the repository needs attention for, maintained here or not
    /// (§16, decision 231), one entry each: empty until read, and while it
    /// needs none.
    pub(crate) conditions: Vec<RepositoryConditionDto>,
    /// Whether restic's locks on it can't be read, while it needs attention
    /// for restic writing to it (§16, decision 255).
    pub(crate) restic_locks_unseen: bool,
    /// How many reads were sent.
    looks: u64,
}

impl Standing {
    /// A read of the status summary is sent: its number, which its answer
    /// comes back with.
    pub(crate) fn look(&mut self) -> u64 {
        self.looks = self.looks.saturating_add(1);
        self.looks
    }

    /// The read numbered `look` was answered with the repositories this
    /// agent `maintains` and those that need `attention`: `alias`'s are
    /// shown, unless a newer read was sent since, whose own answer then
    /// tells.
    pub(crate) fn looked(
        &mut self,
        look: u64,
        alias: &str,
        maintains: Vec<MaintainedRepositoryDto>,
        attention: Vec<RepositoryAttentionDto>,
    ) {
        if look != self.looks {
            return;
        }
        self.shown = maintains
            .into_iter()
            .find(|maintained| maintained.repository == alias);
        self.restic_locks_unseen = false;
        self.conditions = attention
            .into_iter()
            .filter(|attention| attention.repository == alias)
            .map(|attention| {
                self.restic_locks_unseen |= attention.restic_locks_unseen;
                attention.condition
            })
            .collect();
    }
}

/// The conditions of `now` that `before` didn't hold: the ones the page
/// says aloud, so a condition already said isn't said again when another
/// comes or goes.
pub(crate) fn newly_needed(
    before: &[RepositoryConditionDto],
    now: &[RepositoryConditionDto],
) -> Vec<RepositoryConditionDto> {
    now.iter()
        .filter(|condition| !before.contains(condition))
        .copied()
        .collect()
}

/// What a repository's alert says of its condition (§16, decisions 223 and
/// 231; I11): what is wrong, then what to do, whether it offers the check
/// that ends it, and whether it links the guide's section on damage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConditionAlert {
    pub(crate) said: MessageId,
    pub(crate) next: Option<MessageId>,
    pub(crate) check: bool,
    pub(crate) guide: bool,
}

/// Whether the repository's page offers the check that ends its
/// `conditions`: once, whatever how many of them a check here ends
/// (decision 231), so no two buttons share its id.
pub(crate) fn offers_check(conditions: &[RepositoryConditionDto], maintained: bool) -> bool {
    conditions
        .iter()
        .any(|condition| condition_alert(*condition, maintained, false).check)
}

/// The alert of a repository in `condition`, which this agent `maintained`
/// or not: only a check here ends an incomplete index, so a repository
/// maintained elsewhere says to maintain it here first. Missing packs
/// alike: only a check here counts them all again. Restic writing to it is
/// no damage and no check ends it, so it offers neither the check nor the
/// guide; `restic_locks_unseen` picks its words (decision 255, point 12).
pub(crate) fn condition_alert(
    condition: RepositoryConditionDto,
    maintained: bool,
    restic_locks_unseen: bool,
) -> ConditionAlert {
    match condition {
        RepositoryConditionDto::IndexIncomplete => ConditionAlert {
            said: msg::UI_INDEX_INCOMPLETE,
            next: Some(if maintained {
                msg::UI_INDEX_INCOMPLETE_CHECK
            } else {
                msg::UI_INDEX_INCOMPLETE_MAINTAIN
            }),
            check: maintained,
            guide: true,
        },
        RepositoryConditionDto::PacksMissing => ConditionAlert {
            said: msg::UI_PACKS_MISSING,
            next: Some(if maintained {
                msg::UI_PACKS_MISSING_CHECK
            } else {
                msg::UI_PACKS_MISSING_MAINTAIN
            }),
            check: maintained,
            guide: true,
        },
        RepositoryConditionDto::ResticWriting => {
            let (said, next) = if restic_locks_unseen {
                (
                    msg::UI_RESTIC_LOCKS_UNSEEN,
                    msg::UI_RESTIC_LOCKS_UNSEEN_NEXT,
                )
            } else {
                (msg::UI_RESTIC_WRITING, msg::UI_RESTIC_WRITING_NEXT)
            };
            ConditionAlert {
                said,
                next: Some(next),
                check: false,
                guide: false,
            }
        }
        RepositoryConditionDto::Unknown => ConditionAlert {
            said: msg::UI_REPOSITORY_UNKNOWN_CONDITION,
            next: None,
            check: false,
            guide: false,
        },
    }
}

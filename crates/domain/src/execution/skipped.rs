//! A scheduled run that didn't run, and why (technical design §5; decision
//! 184, points 5 and 6): a skipped run is recorded apart from operations,
//! which stay what ran. A scheduled prune, or a check that reads data, that
//! backups hold waits for them, looking again every [`WAIT_LOOK_EVERY`],
//! and is skipped once its next occurrence comes first; so is a scheduled
//! run that waits for another maintenance run of its repository. Three
//! scheduled runs of one repository of one kind that didn't run, with no
//! run of that kind between them, make the repository need attention:
//! each skipped or, for a prune, refused before it ran, at least one
//! skipped ([`skipped_in_a_row`]; decision 184, point 3).

use crate::planning::ScheduledMaintenance;
use crate::{PlanId, RepositoryAlias, SignedDuration, Timestamp};

/// How often a scheduled run held by backups, or by another maintenance
/// run of its repository, looks again whether it may start: as often as a
/// machine hears its hub's answer to a heartbeat (decision 166), so the run
/// starts within that of the hold's end.
pub const WAIT_LOOK_EVERY: SignedDuration = SignedDuration::from_secs(30);

/// The most skipped runs kept of one scheduled thing: the newest. Enough to
/// tell three skips in a row (decision 184, point 6), and a bound on what a
/// schedule held for months writes.
pub const MAX_SKIPPED_KEPT: usize = 10;

/// What was scheduled: a plan's backup, or a repository's maintenance run
/// of one kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduledRun {
    Plan(PlanId),
    Maintenance {
        repository: RepositoryAlias,
        kind: ScheduledMaintenance,
    },
}

/// Why a scheduled run was skipped, as a code (§8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The hub held it, or one of this machine's own backups to the
    /// repository ran, until its next occurrence came.
    HeldByBackups,
    /// Another maintenance run of the same repository went on until its
    /// next occurrence came.
    RunGoing,
    /// Its schedule asks for AC power, and the machine ran on battery.
    OnBattery,
    /// A stop or a restart of the daemon cut it off while it waited.
    Restart,
}

impl SkipReason {
    /// Every reason, in the order the store's check lists their codes.
    pub const ALL: [Self; 4] = [
        Self::HeldByBackups,
        Self::RunGoing,
        Self::OnBattery,
        Self::Restart,
    ];

    /// The code the store keeps and a page reads.
    pub fn code(self) -> &'static str {
        match self {
            Self::HeldByBackups => "held-by-backups",
            Self::RunGoing => "run-going",
            Self::OnBattery => "on-battery",
            Self::Restart => "restart",
        }
    }

    /// Reads [`code`](Self::code) back; `None` for any other text.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.code() == code)
    }
}

/// A scheduled run that didn't run: what was scheduled, when it was due,
/// when it was skipped, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedRun {
    pub run: ScheduledRun,
    pub due: Timestamp,
    pub skipped_at: Timestamp,
    pub reason: SkipReason,
}

/// Whether a run held since it came due is skipped at `now`: its next
/// occurrence, `until`, has come. A schedule with no run after this one
/// bounds nothing, and its run waits until nothing holds it.
pub fn skipped_at(now: Timestamp, until: Option<Timestamp>) -> bool {
    until.is_some_and(|until| now >= until)
}

/// When a held run looks again whether it may start: [`WAIT_LOOK_EVERY`]
/// after `now`, or at its next occurrence, `until`, when that comes first.
pub fn next_look(now: Timestamp, until: Option<Timestamp>) -> Timestamp {
    let look = now.checked_add(WAIT_LOOK_EVERY).unwrap_or(Timestamp::MAX);
    until.map_or(look, |until| look.min(until))
}

/// How many skips in a row of one repository's scheduled runs of one kind
/// make the repository need attention (decision 184, point 6).
pub const SKIPS_FOR_ATTENTION: usize = 3;

/// A repository whose scheduled runs of one kind didn't run at least
/// [`SKIPS_FOR_ATTENTION`] times with no run of that kind between them,
/// each skipped or, for a prune, refused before it ran, at least one
/// skipped: it needs attention, for why the newest of its skips was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedInARow {
    pub repository: RepositoryAlias,
    pub kind: ScheduledMaintenance,
    /// Why the newest skip among them was skipped.
    pub reason: SkipReason,
    /// When the newest skip among them was skipped.
    pub skipped_at: Timestamp,
}

/// Whether the skipped runs of one repository's scheduled runs of one
/// kind, `skipped`, the newest first, make it need attention: they and
/// `refused`, how many scheduled runs of that kind were refused before
/// they ran since `last_run` and the oldest skip kept, come to at least
/// [`SKIPS_FOR_ATTENTION`], with at least one skip among them. `last_run` is when the newest run of that
/// kind on the repository that wasn't refused before it ran was queued,
/// whoever started it. A refusal neither starts the count again nor needs
/// attention alone: refusals while restic writes will be a repository
/// condition of their own (decision 255, #2446). A skip at the very time
/// a run was queued doesn't count: the run came between. A plan's skips
/// name no repository, and make none need it.
pub fn skipped_in_a_row(
    skipped: &[SkippedRun],
    refused: usize,
    last_run: Option<Timestamp>,
) -> Option<SkippedInARow> {
    let newest = skipped.first()?;
    let ScheduledRun::Maintenance { repository, kind } = &newest.run else {
        return None;
    };
    let since_run = skipped
        .iter()
        .take_while(|skip| last_run.is_none_or(|run| skip.skipped_at > run))
        .count();
    (since_run > 0 && since_run.saturating_add(refused) >= SKIPS_FOR_ATTENTION).then(|| {
        SkippedInARow {
            repository: repository.clone(),
            kind: *kind,
            reason: newest.reason,
            skipped_at: newest.skipped_at,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    #[test]
    fn a_reason_is_kept_as_its_code_and_read_back() {
        let codes: Vec<&str> = SkipReason::ALL.iter().map(|reason| reason.code()).collect();
        assert_eq!(
            codes,
            ["held-by-backups", "run-going", "on-battery", "restart"]
        );
        for reason in SkipReason::ALL {
            assert_eq!(SkipReason::parse(reason.code()), Some(reason));
        }
        for other in ["", "held", "Held-By-Backups", "on battery"] {
            assert_eq!(SkipReason::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_held_run_is_skipped_once_its_next_occurrence_has_come() {
        assert!(!skipped_at(at(0), Some(at(1))));
        assert!(skipped_at(at(1), Some(at(1))));
        assert!(skipped_at(at(2), Some(at(1))));
    }

    #[test]
    fn a_held_run_with_no_next_occurrence_is_never_skipped() {
        assert!(!skipped_at(at(0), None));
        assert!(!skipped_at(Timestamp::MAX, None));
    }

    #[test]
    fn a_held_run_looks_again_every_30_seconds_and_at_its_next_occurrence() {
        assert_eq!(next_look(at(0), None), at(30));
        assert_eq!(next_look(at(0), Some(at(3_600))), at(30));
        assert_eq!(next_look(at(0), Some(at(30))), at(30));
        assert_eq!(next_look(at(0), Some(at(10))), at(10));
        assert_eq!(next_look(Timestamp::MAX, None), Timestamp::MAX);
    }

    fn skip(kind: ScheduledMaintenance, skipped: i64, reason: SkipReason) -> SkippedRun {
        SkippedRun {
            run: ScheduledRun::Maintenance {
                repository: RepositoryAlias::parse("nas").unwrap(),
                kind,
            },
            due: at(skipped - 60),
            skipped_at: at(skipped),
            reason,
        }
    }

    /// Three prunes skipped at 300, 200 and 100, the newest first: the
    /// newest because a run went on, the others for backups.
    fn three() -> Vec<SkippedRun> {
        vec![
            skip(ScheduledMaintenance::Prune, 300, SkipReason::RunGoing),
            skip(ScheduledMaintenance::Prune, 200, SkipReason::HeldByBackups),
            skip(ScheduledMaintenance::Prune, 100, SkipReason::HeldByBackups),
        ]
    }

    #[test]
    fn three_skips_with_no_run_between_them_need_attention_for_the_newest_reason() {
        let expected = Some(SkippedInARow {
            repository: RepositoryAlias::parse("nas").unwrap(),
            kind: ScheduledMaintenance::Prune,
            reason: SkipReason::RunGoing,
            skipped_at: at(300),
        });
        assert_eq!(skipped_in_a_row(&three(), 0, None), expected);
        assert_eq!(skipped_in_a_row(&three(), 0, Some(at(99))), expected);
    }

    #[test]
    fn two_skips_in_a_row_need_no_attention() {
        assert_eq!(skipped_in_a_row(&three()[..2], 0, None), None);
        assert_eq!(skipped_in_a_row(&[], 0, None), None);
    }

    #[test]
    fn a_run_between_the_skips_starts_the_count_again() {
        assert_eq!(skipped_in_a_row(&three(), 0, Some(at(150))), None);
        assert_eq!(skipped_in_a_row(&three(), 0, Some(at(250))), None);
        let mut four = three();
        four.push(skip(ScheduledMaintenance::Prune, 50, SkipReason::OnBattery));
        assert_eq!(
            skipped_in_a_row(&four, 0, Some(at(75))).map(|row| row.skipped_at),
            Some(at(300))
        );
    }

    #[test]
    fn a_skip_at_the_time_a_run_was_queued_comes_before_it() {
        assert_eq!(skipped_in_a_row(&three(), 0, Some(at(100))), None);
    }

    // #2447: a run refused before it ran is neither a run nor nothing.
    #[test]
    fn runs_refused_before_they_ran_count_toward_the_skips_in_a_row() {
        let expected = Some(SkippedInARow {
            repository: RepositoryAlias::parse("nas").unwrap(),
            kind: ScheduledMaintenance::Prune,
            reason: SkipReason::RunGoing,
            skipped_at: at(300),
        });
        assert_eq!(skipped_in_a_row(&three()[..1], 2, Some(at(250))), expected);
        assert_eq!(skipped_in_a_row(&three()[..2], 1, None), expected);
        assert_eq!(skipped_in_a_row(&three()[..1], 1, Some(at(250))), None);
    }

    #[test]
    fn refusals_need_a_skip_since_the_last_run_to_need_attention() {
        assert_eq!(skipped_in_a_row(&three(), 3, Some(at(300))), None);
        assert_eq!(skipped_in_a_row(&[], 3, None), None);
    }

    #[test]
    fn a_plans_skips_make_no_repository_need_attention() {
        let plan = |second| SkippedRun {
            run: ScheduledRun::Plan(PlanId::parse("home").unwrap()),
            due: at(second - 60),
            skipped_at: at(second),
            reason: SkipReason::OnBattery,
        };
        assert_eq!(
            skipped_in_a_row(&[plan(300), plan(200), plan(100)], 0, None),
            None
        );
    }
}

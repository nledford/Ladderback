//! Tests of the repository as the status summary tells it (technical design
//! §4.4; decision 184).

use api::{MaintainedRepositoryDto, RepositoryAttentionDto, RepositoryConditionDto};
use l10n::msg;

use super::*;

fn maintained(alias: &str) -> MaintainedRepositoryDto {
    MaintainedRepositoryDto {
        repository: alias.to_owned(),
        last_check: None,
        skipped_in_a_row: Vec::new(),
        next_runs: Vec::new(),
    }
}

#[test]
fn the_newest_reads_answer_shows_the_repository_it_tells_of() {
    let mut standing = Standing::default();
    let look = standing.look();
    standing.looked(
        look,
        "nas",
        vec![maintained("usb"), maintained("nas")],
        Vec::new(),
    );
    assert_eq!(standing.shown, Some(maintained("nas")));
}

fn attention(alias: &str, condition: RepositoryConditionDto) -> RepositoryAttentionDto {
    RepositoryAttentionDto {
        repository: alias.to_owned(),
        repository_id: None,
        condition,
        clears_here: false,
        restic_locks_unseen: false,
    }
}

// I11: a repository maintained elsewhere still tells its condition.
#[test]
fn the_condition_of_the_repository_shown_is_read_maintained_here_or_not() {
    let mut standing = Standing::default();
    let look = standing.look();
    standing.looked(
        look,
        "nas",
        Vec::new(),
        vec![
            attention("usb", RepositoryConditionDto::Unknown),
            attention("nas", RepositoryConditionDto::IndexIncomplete),
        ],
    );
    assert_eq!(
        standing.conditions,
        vec![RepositoryConditionDto::IndexIncomplete]
    );
}

// A second condition, such as one of a later release, isn't dropped for
// the first (#2183): each gets an alert of its own.
#[test]
fn every_condition_of_the_repository_shown_is_kept() {
    let mut standing = Standing::default();
    let look = standing.look();
    standing.looked(
        look,
        "nas",
        Vec::new(),
        vec![
            attention("nas", RepositoryConditionDto::IndexIncomplete),
            attention("usb", RepositoryConditionDto::IndexIncomplete),
            attention("nas", RepositoryConditionDto::Unknown),
        ],
    );
    assert_eq!(
        standing.conditions,
        vec![
            RepositoryConditionDto::IndexIncomplete,
            RepositoryConditionDto::Unknown
        ]
    );
}

// Each condition is said aloud once, when it comes, not again when another
// comes or goes beside it.
#[test]
fn only_the_conditions_that_come_are_said_aloud() {
    use RepositoryConditionDto::{IndexIncomplete, Unknown};
    assert_eq!(
        newly_needed(&[], &[IndexIncomplete, Unknown]),
        vec![IndexIncomplete, Unknown]
    );
    assert_eq!(
        newly_needed(&[IndexIncomplete], &[IndexIncomplete, Unknown]),
        vec![Unknown]
    );
    assert_eq!(
        newly_needed(&[IndexIncomplete, Unknown], &[IndexIncomplete]),
        Vec::new()
    );
}

#[test]
fn a_condition_the_summary_no_longer_says_is_shown_no_more() {
    let mut standing = Standing::default();
    let first = standing.look();
    standing.looked(
        first,
        "nas",
        Vec::new(),
        vec![attention("nas", RepositoryConditionDto::IndexIncomplete)],
    );
    assert!(!standing.conditions.is_empty());
    let second = standing.look();
    standing.looked(
        second,
        "nas",
        Vec::new(),
        vec![attention("usb", RepositoryConditionDto::IndexIncomplete)],
    );
    assert_eq!(standing.conditions, Vec::new());
}

#[test]
fn an_older_answer_never_clears_a_condition_a_newer_one_said() {
    let mut standing = Standing::default();
    let older = standing.look();
    let newer = standing.look();
    standing.looked(
        newer,
        "nas",
        Vec::new(),
        vec![attention("nas", RepositoryConditionDto::IndexIncomplete)],
    );
    standing.looked(older, "nas", Vec::new(), Vec::new());
    assert_eq!(
        standing.conditions,
        vec![RepositoryConditionDto::IndexIncomplete]
    );
}

// Decision 231: only a check on a machine that maintains the repository
// ends an incomplete index, so the alert offers one only there, and says to
// maintain it here first otherwise.
#[test]
fn an_incomplete_index_maintained_here_offers_the_check_and_the_guide() {
    assert_eq!(
        condition_alert(RepositoryConditionDto::IndexIncomplete, true, false),
        ConditionAlert {
            said: msg::UI_INDEX_INCOMPLETE,
            next: Some(msg::UI_INDEX_INCOMPLETE_CHECK),
            check: true,
            guide: true,
        }
    );
}

#[test]
fn an_incomplete_index_maintained_elsewhere_says_to_maintain_it_here_first() {
    assert_eq!(
        condition_alert(RepositoryConditionDto::IndexIncomplete, false, false),
        ConditionAlert {
            said: msg::UI_INDEX_INCOMPLETE,
            next: Some(msg::UI_INDEX_INCOMPLETE_MAINTAIN),
            check: false,
            guide: true,
        }
    );
}

/// #2234: missing packs say what is wrong and what to do in their own
/// words, and offer the check only where it ends them.
#[test]
fn missing_packs_say_their_own_words_and_offer_the_check_only_here() {
    assert_eq!(
        condition_alert(RepositoryConditionDto::PacksMissing, true, false),
        ConditionAlert {
            said: msg::UI_PACKS_MISSING,
            next: Some(msg::UI_PACKS_MISSING_CHECK),
            check: true,
            guide: true,
        }
    );
    assert_eq!(
        condition_alert(RepositoryConditionDto::PacksMissing, false, false),
        ConditionAlert {
            said: msg::UI_PACKS_MISSING,
            next: Some(msg::UI_PACKS_MISSING_MAINTAIN),
            check: false,
            guide: true,
        }
    );
}

/// Decision 231: the check is offered when any condition a check here ends
/// stands, and never when none does or this machine doesn't maintain it.
#[test]
fn the_check_is_offered_once_for_any_condition_a_check_here_ends() {
    use RepositoryConditionDto::{IndexIncomplete, PacksMissing, Unknown};
    assert!(offers_check(&[IndexIncomplete, PacksMissing], true));
    assert!(offers_check(&[Unknown, PacksMissing], true));
    assert!(!offers_check(&[Unknown], true));
    assert!(!offers_check(&[], true));
    assert!(!offers_check(&[IndexIncomplete, PacksMissing], false));
}

/// #2446: a scheduled prune ends it, never a check, and it is no damage, so
/// its alert offers neither the check nor the guide's section on damage.
#[test]
fn restic_writing_says_its_own_words_and_offers_no_check() {
    for (locks_unseen, said, next) in [
        (false, msg::UI_RESTIC_WRITING, msg::UI_RESTIC_WRITING_NEXT),
        (
            true,
            msg::UI_RESTIC_LOCKS_UNSEEN,
            msg::UI_RESTIC_LOCKS_UNSEEN_NEXT,
        ),
    ] {
        assert_eq!(
            condition_alert(RepositoryConditionDto::ResticWriting, true, locks_unseen),
            ConditionAlert {
                said,
                next: Some(next),
                check: false,
                guide: false,
            }
        );
    }
    assert!(!offers_check(
        &[RepositoryConditionDto::ResticWriting],
        true
    ));
}

/// #2446: the page tells that restic's locks went unseen of the repository
/// it shows alone, and only while the summary says so.
#[test]
fn whether_restics_locks_went_unseen_is_read_of_the_repository_shown() {
    let writing = |alias, restic_locks_unseen| RepositoryAttentionDto {
        restic_locks_unseen,
        ..attention(alias, RepositoryConditionDto::ResticWriting)
    };
    let mut standing = Standing::default();
    let mut read = |attention| {
        let look = standing.look();
        standing.looked(look, "nas", Vec::new(), attention);
        standing.restic_locks_unseen
    };
    assert!(read(vec![writing("usb", false), writing("nas", true)]));
    assert!(!read(vec![writing("usb", true), writing("nas", false)]));
}

// I11: a condition a later daemon names is still never shown as healthy.
#[test]
fn a_condition_this_page_cannot_name_says_to_reload_and_offers_nothing_else() {
    for maintained in [true, false] {
        assert_eq!(
            condition_alert(RepositoryConditionDto::Unknown, maintained, false),
            ConditionAlert {
                said: msg::UI_REPOSITORY_UNKNOWN_CONDITION,
                next: None,
                check: false,
                guide: false,
            }
        );
    }
}

#[test]
fn a_repository_the_summary_no_longer_shows_is_shown_no_more() {
    let mut standing = Standing::default();
    let first = standing.look();
    standing.looked(first, "nas", vec![maintained("nas")], Vec::new());
    let second = standing.look();
    standing.looked(second, "nas", vec![maintained("usb")], Vec::new());
    assert_eq!(standing.shown, None);
}

#[test]
fn an_older_answer_arriving_last_is_dropped() {
    let mut standing = Standing::default();
    let older = standing.look();
    let newer = standing.look();
    standing.looked(newer, "nas", vec![maintained("nas")], Vec::new());
    standing.looked(older, "nas", Vec::new(), Vec::new());
    assert_eq!(standing.shown, Some(maintained("nas")));
}

#[test]
fn an_older_answer_arriving_first_is_dropped_too() {
    let mut standing = Standing::default();
    let older = standing.look();
    let newer = standing.look();
    standing.looked(older, "nas", vec![maintained("nas")], Vec::new());
    assert_eq!(standing.shown, None);
    standing.looked(newer, "nas", vec![maintained("nas")], Vec::new());
    assert_eq!(standing.shown, Some(maintained("nas")));
}

#[test]
fn a_refused_first_list_shows_an_error_but_a_later_refusal_keeps_the_list() {
    assert_eq!(list_refusal(true), ListRefusal::Show);
    assert_eq!(list_refusal(false), ListRefusal::Keep);
}

#[test]
fn remembering_a_switch_changes_only_that_repository_and_keeps_its_standing() {
    use api::{MaintenanceStandingDto as StandingDto, RepositoryMaintenanceDto as Owner};

    let mut rows = Some(vec![
        (
            "nas".to_owned(),
            false,
            Some(StandingDto::NotOurs { left_out: false }),
            Owner::Hub,
        ),
        ("usb".to_owned(), true, None, Owner::Local),
    ]);
    remember(&mut rows, "nas", true);
    assert_eq!(
        rows.as_ref().unwrap()[0],
        (
            "nas".to_owned(),
            true,
            Some(StandingDto::NotOurs { left_out: false }),
            Owner::Local
        )
    );
    assert_eq!(
        rows.as_ref().unwrap()[1],
        ("usb".to_owned(), true, None, Owner::Local)
    );
    remember(&mut rows, "nas", false);
    assert_eq!(
        rows.as_ref().unwrap()[0],
        (
            "nas".to_owned(),
            false,
            Some(StandingDto::NotOurs { left_out: false }),
            Owner::None
        )
    );
    remember(&mut rows, "missing", true);
    assert_eq!(
        rows.as_ref().unwrap()[1],
        ("usb".to_owned(), true, None, Owner::Local)
    );
    let mut absent = None;
    remember(&mut absent, "nas", true);
    assert!(absent.is_none());
}

#[test]
fn maintenance_details_and_introduction_follow_the_current_owner() {
    assert_eq!(intro(true), msg::UI_MAINTENANCE_BODY);
    assert_eq!(intro(false), msg::UI_MAINTENANCE_ELSEWHERE);
    assert_eq!(visible(true, Some("last check")), Some("last check"));
    assert_eq!(visible(false, Some("last check")), None);
    assert_eq!(visible(true, None::<&str>), None);
}

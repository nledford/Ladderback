//! Tests of what the page holds, tells and does next while a request is out
//! or a run goes on (technical design §4.4).

use api::{ErrorCode, WarningCode};

use super::*;
use crate::announcer::Politeness;

fn refusal(code: ErrorCode) -> Refusal {
    Refusal {
        code,
        args: Vec::new(),
        detail: None,
    }
}

fn operation() -> String {
    "01a1c74a-2d40-7288-86c8-04ba8db8aa1a".to_owned()
}

#[test]
fn nothing_is_asked_while_a_request_is_out() {
    let mut panel = Panel::default();
    assert!(panel.asks(Step::Preparing).is_some());
    let before = panel.clone();
    assert_eq!(panel.asks(Step::Preparing), None);
    assert_eq!(panel.asks(Step::Starting(Kind::Forget)), None);
    assert_eq!(panel, before);
}

#[test]
fn asking_for_a_review_says_so_and_drops_what_was_told_of_the_last_run() {
    let mut panel = Panel {
        ended: Some(Told::Ended(End::of(Kind::Forget, "succeeded"))),
        refusal: Some(refusal(ErrorCode::MaintenanceBusy)),
        ..Panel::default()
    };
    assert_eq!(
        panel.asks(Step::Preparing),
        Some(vec![Effect::Say(Told::Preparing)])
    );
    assert_eq!(panel.step, Some(Step::Preparing));
    assert_eq!(panel.ended, None);
    assert_eq!(panel.refusal, None);
}

#[test]
fn confirming_a_review_says_nothing_aloud_since_its_dialog_says_it() {
    let mut panel = Panel {
        ended: Some(Told::Ended(End::of(Kind::Prune, "succeeded"))),
        ..Panel::default()
    };
    assert_eq!(panel.asks(Step::Starting(Kind::Prune)), Some(Vec::new()));
    assert_eq!(panel.step, Some(Step::Starting(Kind::Prune)));
    assert_eq!(panel.ended, None);
}

#[test]
fn only_the_start_of_a_run_that_is_out_makes_a_review_hold_still() {
    let mut panel = Panel::default();
    assert!(!panel.starting());
    panel.asks(Step::Preparing);
    assert!(!panel.starting());
    panel.previewed();
    panel.asks(Step::Starting(Kind::Prune));
    assert!(panel.starting());
    panel.started(Kind::Prune, operation(), false);
    assert!(!panel.starting());
}

#[test]
fn a_preview_that_came_back_opens_its_review() {
    let mut panel = Panel::default();
    panel.asks(Step::Preparing);
    assert_eq!(panel.previewed(), vec![Effect::OpenReview]);
    assert_eq!(panel.step, None);
}

#[test]
fn a_refusal_ends_the_request_closes_the_review_and_drops_the_old_end() {
    let mut panel = Panel {
        step: Some(Step::Starting(Kind::Forget)),
        ended: Some(Told::Ended(End::of(Kind::Forget, "succeeded"))),
        ..Panel::default()
    };
    let refused = refusal(ErrorCode::OperationFailed);
    assert_eq!(
        panel.refused(refused.clone()),
        vec![Effect::CloseReview, Effect::RecoverFocus]
    );
    assert_eq!(panel.step, None);
    assert_eq!(panel.ended, None);
    assert_eq!(panel.refusal, Some(refused));
}

#[test]
fn a_refusal_that_says_the_page_is_out_of_date_reads_the_history_again() {
    for code in [
        ErrorCode::MaintenanceBusy,
        ErrorCode::MaintenanceSelectionChanged,
    ] {
        let mut panel = Panel::default();
        assert_eq!(
            panel.refused(refusal(code)),
            vec![Effect::CloseReview, Effect::Reload],
            "{code:?}"
        );
    }
}

#[test]
fn a_request_nobody_answered_ends_and_closes_its_review() {
    let mut panel = Panel::default();
    panel.asks(Step::Starting(Kind::Forget));
    assert_eq!(panel.silent(), vec![Effect::CloseReview]);
    assert_eq!(panel.step, None);
}

#[test]
fn a_refusal_to_read_or_to_cancel_is_shown_and_changes_nothing_else() {
    let mut panel = Panel::default();
    panel.asks(Step::Starting(Kind::Check));
    let before = panel.clone();
    panel.reports(refusal(ErrorCode::RepositoryReadTimedOut));
    assert_eq!(
        panel,
        Panel {
            refusal: Some(refusal(ErrorCode::RepositoryReadTimedOut)),
            ..before
        }
    );
}

#[test]
fn a_run_that_started_closes_its_review_is_told_as_its_start_answered_and_is_watched() {
    for (waiting, told, state) in [
        (false, Told::Running(Kind::Forget), RunState::Running),
        (true, Told::Waiting(Kind::Forget), RunState::Waiting),
    ] {
        let mut panel = Panel::default();
        panel.asks(Step::Starting(Kind::Forget));
        assert_eq!(
            panel.started(Kind::Forget, operation(), waiting),
            vec![Effect::CloseReview, Effect::Say(told), Effect::Watch],
            "waiting: {waiting}"
        );
        assert_eq!(panel.step, None);
        assert_eq!(
            panel.run,
            Some(Run {
                kind: Kind::Forget,
                operation: operation(),
                state,
            })
        );
    }
}

#[test]
fn a_run_read_as_its_start_answered_is_not_told_again() {
    let mut panel = Panel::default();
    panel.started(Kind::Prune, operation(), false);
    assert_eq!(panel.seen(false), Vec::new());
    assert_eq!(panel.run.map(|run| run.state), Some(RunState::Running));
}

#[test]
fn a_run_that_waited_is_told_running_once_when_its_turn_comes() {
    let mut panel = Panel::default();
    panel.started(Kind::Check, operation(), true);
    assert_eq!(panel.seen(true), Vec::new(), "the wait is told again");
    assert_eq!(
        panel.seen(false),
        vec![Effect::Say(Told::Running(Kind::Check))]
    );
    assert_eq!(panel.seen(false), Vec::new());
    assert_eq!(panel.run.map(|run| run.state), Some(RunState::Running));
}

#[test]
fn a_run_shows_that_it_waits_until_it_is_read_running() {
    let mut panel = Panel::default();
    panel.started(Kind::Prune, operation(), true);
    let shown = |panel: &Panel| panel.run.as_ref().map(Run::told);
    assert_eq!(shown(&panel), Some(Told::Waiting(Kind::Prune)));
    panel.seen(false);
    assert_eq!(shown(&panel), Some(Told::Running(Kind::Prune)));
}

#[test]
fn a_read_with_no_run_going_says_nothing() {
    let mut panel = Panel::default();
    assert_eq!(panel.seen(true), Vec::new());
    assert_eq!(panel, Panel::default());
}

#[test]
fn a_run_that_ended_is_told_and_the_history_it_changed_is_read_again() {
    let mut panel = Panel::default();
    panel.started(Kind::Check, operation(), false);
    let end = End::of(Kind::Check, "failed");
    assert_eq!(
        panel.watched(Watched::Ended(end, Findings::default())),
        vec![
            Effect::Say(Told::Ended(end)),
            Effect::RecoverFocus,
            Effect::Reload
        ]
    );
    assert_eq!(panel.run, None);
    assert_eq!(panel.ended, Some(Told::Ended(end)));
}

/// What a check found and a note of how many more.
fn some_findings() -> Findings {
    Findings {
        listed: vec![Finding {
            code: WarningCode::CheckWarning,
            args: Vec::new(),
            detail: Some("pack 5ca1ab1e: No time is set!".to_owned()),
        }],
        more: 3,
    }
}

#[test]
fn a_check_that_ended_keeps_what_it_found_to_show() {
    let mut panel = Panel::default();
    panel.started(Kind::Check, operation(), false);
    let end = End::of(Kind::Check, "succeeded-with-warnings");
    panel.watched(Watched::Ended(end, some_findings()));
    assert_eq!(panel.findings, some_findings());
}

#[test]
fn what_the_last_check_found_is_stale_once_anything_new_is_asked_or_refused() {
    let shown = || Panel {
        findings: some_findings(),
        ..Panel::default()
    };
    let mut asked = shown();
    asked.asks(Step::Preparing);
    assert_eq!(asked.findings, Findings::default());
    let mut confirmed = shown();
    confirmed.asks(Step::Starting(Kind::Check));
    assert_eq!(confirmed.findings, Findings::default());
    let mut refused = shown();
    refused.refused(refusal(ErrorCode::MaintenanceBusy));
    assert_eq!(refused.findings, Findings::default());
    let mut started = shown();
    started.started(Kind::Check, operation(), false);
    assert_eq!(started.findings, Findings::default());
}

#[test]
fn a_run_the_page_stopped_watching_is_told_to_go_on_without_it() {
    let mut panel = Panel::default();
    panel.started(Kind::Prune, operation(), false);
    assert_eq!(
        panel.watched(Watched::GaveUp),
        vec![
            Effect::Say(Told::Unwatched(Kind::Prune)),
            Effect::RecoverFocus
        ]
    );
    assert_eq!(panel.run, None);
    assert_eq!(panel.ended, Some(Told::Unwatched(Kind::Prune)));
}

#[test]
fn a_page_that_is_gone_changes_nothing() {
    let mut panel = Panel::default();
    panel.started(Kind::Check, operation(), false);
    let before = panel.clone();
    assert_eq!(panel.watched(Watched::Gone), Vec::new());
    assert_eq!(panel, before);
}

#[test]
fn a_wait_that_ends_with_no_run_to_end_changes_nothing() {
    let mut panel = Panel::default();
    assert_eq!(
        panel.watched(Watched::Ended(
            End::of(Kind::Check, "succeeded"),
            Findings::default()
        )),
        Vec::new()
    );
    assert_eq!(panel.watched(Watched::GaveUp), Vec::new());
    assert_eq!(panel, Panel::default());
}

#[test]
fn only_a_failure_is_told_assertively() {
    for told in [
        Told::Preparing,
        Told::Starting(Kind::Forget),
        Told::Waiting(Kind::Forget),
        Told::Running(Kind::Forget),
        Told::Unwatched(Kind::Forget),
        Told::Ended(End::of(Kind::Forget, "succeeded")),
        Told::Ended(End::of(Kind::Forget, "cancelled")),
    ] {
        assert_eq!(told.politeness(), Politeness::Polite, "{told:?}");
    }
    assert_eq!(
        Told::Ended(End::of(Kind::Forget, "failed")).politeness(),
        Politeness::Assertive
    );
}

#[test]
fn a_step_is_told_as_the_wait_it_is() {
    assert_eq!(Told::from(Step::Preparing), Told::Preparing);
    assert_eq!(
        Told::from(Step::Starting(Kind::Adopt)),
        Told::Starting(Kind::Adopt)
    );
}

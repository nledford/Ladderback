//! Tests of the requests, their routes and what an answer or a refusal says
//! (technical design §4.4).

use api::{AdoptionFromDto, ErrorCode, MaintenanceRequestDto};

use super::*;

#[test]
fn each_kind_names_its_wire_text() {
    assert_eq!(Kind::Forget.wire(), "forget");
    assert_eq!(Kind::Prune.wire(), "prune");
    assert_eq!(Kind::Check.wire(), "check");
    assert_eq!(Kind::Adopt.wire(), "adopt");
}

#[test]
fn each_kind_round_trips_through_its_wire_text() {
    for kind in [Kind::Forget, Kind::Prune, Kind::Check, Kind::Adopt] {
        assert_eq!(Kind::of(kind.wire()), Some(kind));
    }
}

#[test]
fn a_text_that_is_not_exactly_a_kind_names_none() {
    for text in ["Forget", " forget", "forget ", "", "restore"] {
        assert_eq!(Kind::of(text), None, "{text:?}");
    }
}

#[test]
fn a_plain_request_carries_only_its_kind() {
    let request = request(Kind::Prune);
    assert_eq!(
        request,
        MaintenanceRequestDto {
            kind: "prune".to_owned(),
            into: None,
            from: None,
            selection: None,
        }
    );
}

#[test]
fn an_adoption_request_names_its_plan_and_group() {
    let from = AdoptionFromDto::Orphaned {
        machine: "ladderback-machine:other".to_owned(),
        plan: "ladderback-plan:old".to_owned(),
    };
    assert_eq!(
        adoption("home", from.clone()),
        MaintenanceRequestDto {
            kind: "adopt".to_owned(),
            into: Some("home".to_owned()),
            from: Some(from),
            selection: None,
        }
    );
}

#[test]
fn the_repository_routes_are_under_the_repository() {
    assert_eq!(groups_path("main"), "/api/v1/repositories/main/groups");
    assert_eq!(
        preview_path("main"),
        "/api/v1/repositories/main/maintenance/preview"
    );
    assert_eq!(start_path("main"), "/api/v1/repositories/main/maintenance");
    assert_eq!(
        maintainer_path("main"),
        "/api/v1/repositories/main/maintainer"
    );
}

#[test]
fn a_run_is_read_and_canceled_through_its_own_routes() {
    assert_eq!(operation_path("0a1b"), "/api/v1/operations/0a1b");
    assert_eq!(cancel_path("0a1b"), "/api/v1/operations/0a1b/cancel");
}

#[test]
fn a_starts_answer_names_its_run_and_whether_it_waits_for_its_turn() {
    assert_eq!(
        started_run(r#"{"operation":"0a1b","status":"queued"}"#),
        Some(("0a1b".to_owned(), true))
    );
    assert_eq!(
        started_run(r#"{"operation":"0a1b","status":"running"}"#),
        Some(("0a1b".to_owned(), false))
    );
    assert_eq!(started_run(r#"{"operation":"0a1b"}"#), None);
}

#[test]
fn a_refusal_that_says_the_page_is_out_of_date_rereads_the_history() {
    assert!(rereads(ErrorCode::MaintenanceBusy));
    assert!(rereads(ErrorCode::MaintenanceSelectionChanged));
}

#[test]
fn a_refusal_about_the_request_itself_leaves_the_history_as_it_is() {
    for code in [
        ErrorCode::RetentionKeepsNothing,
        ErrorCode::AdoptionNoMatch,
        ErrorCode::AdoptionAmbiguous,
        ErrorCode::OperationFailed,
        ErrorCode::RepositoryReadTimedOut,
    ] {
        assert!(!rereads(code), "{code:?}");
    }
}

#[test]
fn any_answer_even_a_refusal_says_the_daemon_is_reachable_and_silence_says_not() {
    assert!(!unreachable_after(true));
    assert!(unreachable_after(false));
}

#[test]
fn switching_asks_for_the_opposite_of_the_state_when_the_dialog_opened() {
    assert!(!switch_request(true).maintain_here);
    assert!(switch_request(false).maintain_here);
}

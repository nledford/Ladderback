//! Tests of the repository as the status summary tells it (technical design
//! §4.4; decision 184).

use api::MaintainedRepositoryDto;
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
    standing.looked(look, "nas", vec![maintained("usb"), maintained("nas")]);
    assert_eq!(standing.shown, Some(maintained("nas")));
}

#[test]
fn a_repository_the_summary_no_longer_shows_is_shown_no_more() {
    let mut standing = Standing::default();
    let first = standing.look();
    standing.looked(first, "nas", vec![maintained("nas")]);
    let second = standing.look();
    standing.looked(second, "nas", vec![maintained("usb")]);
    assert_eq!(standing.shown, None);
}

#[test]
fn an_older_answer_arriving_last_is_dropped() {
    let mut standing = Standing::default();
    let older = standing.look();
    let newer = standing.look();
    standing.looked(newer, "nas", vec![maintained("nas")]);
    standing.looked(older, "nas", Vec::new());
    assert_eq!(standing.shown, Some(maintained("nas")));
}

#[test]
fn an_older_answer_arriving_first_is_dropped_too() {
    let mut standing = Standing::default();
    let older = standing.look();
    let newer = standing.look();
    standing.looked(older, "nas", vec![maintained("nas")]);
    assert_eq!(standing.shown, None);
    standing.looked(newer, "nas", vec![maintained("nas")]);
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

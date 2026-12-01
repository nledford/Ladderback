//! Tests of the repository as the status summary tells it (technical design
//! §4.4; decision 184).

use api::MaintainedRepositoryDto;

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

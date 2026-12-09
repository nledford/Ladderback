use super::*;
use crate::fleet::KEY_BYTES;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn hub() -> PublicKey {
    PublicKey::from_bytes([0x11; KEY_BYTES]).unwrap()
}

#[test]
fn the_hold_runs_seven_days_and_an_hour_from_leaving() {
    let hold = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    assert_eq!(
        hold,
        HoldAfterLeaving {
            left_at: at(0),
            until: at(7 * 24 * 3600 + 3600),
            hub: Some(hub()),
        }
    );
    assert_eq!(HOLD_AFTER_LEAVING, SignedDuration::from_hours(7 * 24 + 1));
}

#[test]
fn a_hold_runs_until_its_end_and_not_at_it() {
    let hold = HoldAfterLeaving::on_leaving(None, at(0));
    let until = hold.until;
    assert_eq!(hold.holds(at(0)), Some(until));
    assert_eq!(
        hold.holds(until - SignedDuration::from_millis(1)),
        Some(until)
    );
    assert_eq!(hold.holds(until), None);
    assert_eq!(hold.holds(until + SignedDuration::from_hours(1)), None);
}

#[test]
fn a_hold_left_at_the_end_of_time_runs_to_it() {
    let hold = HoldAfterLeaving::on_leaving(None, Timestamp::MAX);
    assert_eq!(hold.until, Timestamp::MAX);
    assert_eq!(hold.left_at, Timestamp::MAX);
}

fn statement(hold_until: Option<Timestamp>) -> OldHubGone {
    OldHubGone {
        hub: Some(hub()),
        stated_at: at(60),
        hold_until,
    }
}

#[test]
fn a_statement_stands_until_the_hold_it_ended_would_have_run_out_and_not_at_it() {
    let until = at(3600);
    let stated = statement(Some(until));
    assert_eq!(stated.end(), until);
    assert!(stated.stands(at(60)));
    assert!(stated.stands(until - SignedDuration::from_millis(1)));
    assert!(!stated.stands(until));
    assert!(!stated.stands(until + SignedDuration::from_hours(1)));
}

#[test]
fn a_statement_with_no_end_of_hold_stands_seven_days_and_an_hour_from_when_it_was_made() {
    let stated = statement(None);
    let end = at(60 + 7 * 24 * 3600 + 3600);
    assert_eq!(stated.end(), end);
    assert!(stated.stands(end - SignedDuration::from_millis(1)));
    assert!(!stated.stands(end));
}

#[test]
fn a_statement_made_at_the_end_of_time_with_no_end_of_hold_ends_there_without_panicking() {
    let stated = OldHubGone {
        stated_at: Timestamp::MAX,
        ..statement(None)
    };
    assert_eq!(stated.end(), Timestamp::MAX);
    assert!(!stated.stands(Timestamp::MAX));
    let near = Timestamp::MAX - SignedDuration::from_hours(1);
    let stated = OldHubGone {
        stated_at: near,
        ..statement(None)
    };
    assert_eq!(stated.end(), Timestamp::MAX);
    assert!(stated.stands(near));
}

#[test]
fn a_statement_names_the_hub_and_the_end_of_the_hold_it_ended() {
    let named = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    assert_eq!(
        OldHubGone::stated(&HoldEnding::Kept(named), at(60)),
        OldHubGone {
            hub: Some(hub()),
            stated_at: at(60),
            hold_until: Some(named.until),
        }
    );
    let unnamed = HoldAfterLeaving::on_leaving(None, at(0));
    assert_eq!(
        OldHubGone::stated(&HoldEnding::Kept(unnamed), at(120)),
        OldHubGone {
            hub: None,
            stated_at: at(120),
            hold_until: Some(unnamed.until),
        }
    );
}

#[test]
fn a_statement_ending_a_hold_that_cant_be_read_names_no_hub_and_no_end() {
    assert_eq!(
        OldHubGone::stated(&HoldEnding::Unreadable, at(60)),
        OldHubGone {
            hub: None,
            stated_at: at(60),
            hold_until: None,
        }
    );
}

fn other_hub() -> PublicKey {
    PublicKey::from_bytes([0x22; KEY_BYTES]).unwrap()
}

#[test]
fn i1_leaving_another_hub_while_held_covers_both_naming_none() {
    let earlier = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    let again = HoldAfterLeaving::on_leaving(Some(other_hub()), at(86_400));
    assert_eq!(
        again.after(Some(earlier)),
        HoldAfterLeaving {
            left_at: earlier.left_at,
            until: again.until,
            hub: None,
        }
    );
}

#[test]
fn i1_leaving_while_held_by_a_hold_naming_none_names_none() {
    let earlier = HoldAfterLeaving::on_leaving(None, at(0));
    let again = HoldAfterLeaving::on_leaving(Some(hub()), at(60));
    assert_eq!(again.after(Some(earlier)).hub, None);
    let named = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    let unnamed = HoldAfterLeaving::on_leaving(None, at(60));
    assert_eq!(unnamed.after(Some(named)).hub, None);
}

#[test]
fn leaving_the_same_hub_again_while_held_names_it_from_the_first_leave() {
    let earlier = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    let again = HoldAfterLeaving::on_leaving(Some(hub()), at(60));
    assert_eq!(
        again.after(Some(earlier)),
        HoldAfterLeaving {
            left_at: earlier.left_at,
            until: again.until,
            hub: Some(hub()),
        }
    );
}

/// A clock set back: the hold kept ends later than the new one, and
/// leaving again never shortens it.
#[test]
fn i1_leaving_again_on_a_clock_set_back_keeps_the_later_end() {
    let earlier = HoldAfterLeaving::on_leaving(Some(hub()), at(3_600));
    let again = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    assert_eq!(
        again.after(Some(earlier)),
        HoldAfterLeaving {
            left_at: again.left_at,
            until: earlier.until,
            hub: Some(hub()),
        }
    );
}

#[test]
fn leaving_once_the_hold_ran_out_keeps_the_new_hold_whole() {
    let earlier = HoldAfterLeaving::on_leaving(None, at(0));
    let again = HoldAfterLeaving::on_leaving(Some(hub()), earlier.until);
    assert_eq!(again.after(Some(earlier)), again);
    assert_eq!(again.after(None), again);
}

#[test]
fn leaving_over_a_hold_that_cant_be_read_names_no_hub() {
    let again = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    assert_eq!(
        again.over_unreadable(None),
        HoldAfterLeaving { hub: None, ..again }
    );
}

/// A hold whose key can't be read but whose times can is never shortened
/// by leaving again on a clock set back: it keeps its end and the earlier
/// start, naming no hub (I1, #2078).
#[test]
fn leaving_over_a_hold_whose_times_read_keeps_its_end() {
    let earlier = HoldAfterLeaving::on_leaving(None, at(3_600));
    let again = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    assert_eq!(
        again.over_unreadable(Some(earlier)),
        HoldAfterLeaving {
            left_at: again.left_at,
            until: earlier.until,
            hub: None,
        }
    );
    let later = HoldAfterLeaving::on_leaving(Some(hub()), earlier.until);
    assert_eq!(
        later.over_unreadable(Some(earlier)),
        HoldAfterLeaving { hub: None, ..later }
    );
}

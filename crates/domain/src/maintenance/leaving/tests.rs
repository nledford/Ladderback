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

fn ms(millis: i64) -> SignedDuration {
    SignedDuration::from_millis(millis)
}

/// A statement made `stated` seconds after the tests' moment, ending a
/// hold that would have run until `until`, naming the tests' hub.
fn said(stated: i64, until: Option<i64>) -> OldHubGone {
    OldHubGone {
        hub: Some(hub()),
        stated_at: at(stated),
        hold_until: until.map(at),
    }
}

/// How long the hold runs, in whole seconds.
fn hold_seconds() -> i64 {
    HOLD_AFTER_LEAVING.as_secs()
}

/// What a `Hello` says is taken as said, the hub it names or none, while
/// the hold ends from the moment it was said to the hold's length after
/// it, and nothing was said after the `Hello`'s own clock (#2078).
#[test]
fn a_statement_heard_within_its_bounds_is_taken_as_said() {
    for (hub, until) in [
        (Some(hub()), Some(at(0))),
        (None, Some(at(hold_seconds()))),
        (Some(hub()), None),
    ] {
        assert_eq!(
            OldHubGone::heard(hub, at(0), until, at(0)),
            Some(OldHubGone {
                hub,
                stated_at: at(0),
                hold_until: until,
            })
        );
    }
}

#[test]
fn a_hold_said_to_end_before_it_was_said_is_heard_as_none() {
    assert!(OldHubGone::heard(None, at(0), Some(at(0)), at(10)).is_some());
    assert_eq!(
        OldHubGone::heard(None, at(0), Some(at(0) - ms(1)), at(10)),
        None
    );
}

#[test]
fn a_hold_said_to_end_past_its_length_after_it_was_said_is_heard_as_none() {
    let longest = at(hold_seconds());
    assert!(OldHubGone::heard(Some(hub()), at(0), Some(longest), at(10)).is_some());
    assert_eq!(
        OldHubGone::heard(Some(hub()), at(0), Some(longest + ms(1)), at(10)),
        None
    );
}

#[test]
fn a_statement_said_after_its_hello_is_heard_as_none() {
    assert!(OldHubGone::heard(None, at(10), None, at(10)).is_some());
    assert_eq!(OldHubGone::heard(None, at(10) + ms(1), None, at(10)), None);
}

/// A statement said at the end of time, whose hold's length after it runs
/// past it, is heard as said, and never panics (#2078).
#[test]
fn a_statement_at_the_end_of_time_never_panics() {
    let late = Timestamp::MAX - ms(1_000);
    assert!(OldHubGone::heard(None, late, Some(Timestamp::MAX), Timestamp::MAX).is_some());
    assert!(OldHubGone::heard(None, late, None, Timestamp::MAX).is_some());
    let first = Timestamp::MAX - HOLD_AFTER_LEAVING;
    assert!(OldHubGone::heard(None, first, Some(Timestamp::MAX), Timestamp::MAX).is_some());
}

/// The hub shows the statement for as long after it first heard it as it
/// still stood by the machine's clock as its `Hello` was sent, so how far
/// apart the two clocks are changes nothing (#2078).
#[test]
fn the_hub_shows_a_statement_as_long_as_it_still_stood_by_the_machines_clock() {
    let hub_now = Timestamp::from_second(1_900_000_000).unwrap();
    let statement = said(0, Some(3_600));
    assert_eq!(
        statement.shown_until(hub_now, at(600)),
        hub_now + SignedDuration::from_secs(3_000)
    );
    let unread = said(0, None);
    assert_eq!(
        unread.shown_until(hub_now, at(600)),
        hub_now + HOLD_AFTER_LEAVING - SignedDuration::from_secs(600)
    );
}

/// A statement whose hold already ran out by the machine's clock as its
/// `Hello` was sent is shown no longer than the moment it is heard.
#[test]
fn a_statement_past_its_end_by_the_machines_clock_is_shown_no_longer() {
    let hub_now = Timestamp::from_second(1_900_000_000).unwrap();
    assert_eq!(
        said(0, Some(3_600)).shown_until(hub_now, at(3_600)),
        hub_now
    );
    assert_eq!(
        said(0, Some(3_600)).shown_until(hub_now, at(7_200)),
        hub_now
    );
}

/// A machine whose clock runs a year ahead of the hub's, said at its
/// `Hello`'s clock, is shown no longer than the hold's length after the
/// hub heard it: never by a year (I1 accountability, #2078).
#[test]
fn a_machine_clock_a_year_ahead_stretches_nothing() {
    let hub_now = at(0);
    let year = 365 * 24 * 3_600;
    let ahead = said(year, Some(year + hold_seconds()));
    assert_eq!(
        ahead.shown_until(hub_now, at(year)),
        hub_now + HOLD_AFTER_LEAVING
    );
    let unread = said(year, None);
    assert_eq!(
        unread.shown_until(hub_now, at(year)),
        hub_now + HOLD_AFTER_LEAVING
    );
    let behind = said(0, Some(hold_seconds()));
    assert_eq!(
        behind.shown_until(hub_now, at(-year)),
        hub_now + HOLD_AFTER_LEAVING,
        "a Hello clock behind the statement stretches it no further"
    );
}

/// A hub whose clock is near the end of time shows the statement until
/// the end of time, and never panics.
#[test]
fn a_hub_clock_near_the_end_of_time_shows_it_until_then() {
    let statement = said(0, Some(3_600));
    assert_eq!(
        statement.shown_until(Timestamp::MAX - ms(1), at(0)),
        Timestamp::MAX
    );
}

/// The hub shows a statement it heard until the moment it said, and not at
/// it.
#[test]
fn a_heard_statement_is_shown_until_its_moment_and_not_at_it() {
    let heard = HeardOldHubGone {
        agent_id: AgentId::from_uuid(crate::Uuid::from_u128(1)),
        statement: said(0, Some(3_600)),
        shown_until: at(3_600),
    };
    assert!(heard.shown(at(0)));
    assert!(heard.shown(at(3_600) - ms(1)));
    assert!(!heard.shown(at(3_600)));
    assert!(!heard.shown(at(7_200)));
}

/// What is left of a hold, as a machine's `Hello` tells its next hub, is
/// counted in whole seconds rounded up, so the hub never holds a part of a
/// second less than the machine; a hold that has run out, or runs out at
/// that moment, is told as none (#2078).
#[test]
fn a_hold_is_reported_as_the_seconds_left_rounded_up_and_none_once_it_ran_out() {
    let hold = HoldAfterLeaving::on_leaving(Some(hub()), at(0));
    let whole = u64::try_from(HOLD_AFTER_LEAVING.as_secs()).unwrap();
    assert_eq!(
        hold.reported(at(0)),
        Some(ReportedHold {
            held_for_secs: whole,
            hub: Some(hub()),
        })
    );
    let a_bit_later = at(0) + SignedDuration::from_millis(1);
    assert_eq!(
        hold.reported(a_bit_later).map(|told| told.held_for_secs),
        Some(whole),
        "a part of a second counts as a whole one"
    );
    assert_eq!(
        hold.reported(hold.until - SignedDuration::from_millis(1))
            .map(|told| told.held_for_secs),
        Some(1),
        "a millisecond left is told as a second"
    );
    assert_eq!(
        hold.reported(hold.until - SignedDuration::from_nanos(1))
            .map(|told| told.held_for_secs),
        Some(1),
        "less than a millisecond left is told as a second, not as none"
    );
    assert_eq!(
        hold.reported(at(0) - SignedDuration::from_hours(24))
            .map(|told| told.held_for_secs),
        Some(whole),
        "a clock set back never tells more than the hold after leaving"
    );
    assert_eq!(hold.reported(hold.until), None);
    assert_eq!(
        hold.reported(hold.until + SignedDuration::from_hours(1)),
        None
    );
    let unnamed = HoldAfterLeaving::on_leaving(None, at(0));
    assert_eq!(unnamed.reported(at(0)).and_then(|told| told.hub), None);
}

/// A hold a `Hello` carries is read where it enters: 0 seconds is none,
/// and anything longer than the hold after leaving runs, the largest
/// number there is included, is cut to it, never refused (#2078).
#[test]
fn a_reported_hold_is_none_at_0_and_capped_to_the_hold_after_leaving() {
    let whole = u64::try_from(HOLD_AFTER_LEAVING.as_secs()).unwrap();
    assert_eq!(ReportedHold::heard(0, Some(hub())), None);
    assert_eq!(
        ReportedHold::heard(1, Some(hub())),
        Some(ReportedHold {
            held_for_secs: 1,
            hub: Some(hub()),
        })
    );
    assert_eq!(
        ReportedHold::heard(whole, None),
        Some(ReportedHold {
            held_for_secs: whole,
            hub: None,
        })
    );
    for longer in [whole + 1, 30 * 24 * 3600, u64::MAX] {
        assert_eq!(
            ReportedHold::heard(longer, Some(hub())),
            Some(ReportedHold {
                held_for_secs: whole,
                hub: Some(hub()),
            }),
            "{longer}"
        );
    }
}

/// What a `Hello` encodes of a hold is what was heard: the seconds left
/// and the hub it names, so the next hub keeps the right end and knows
/// which hub the machine left (#2078).
#[test]
fn a_reported_hold_tells_the_seconds_and_the_hub_it_was_heard_with() {
    let told = ReportedHold::heard(3_600, Some(other_hub())).unwrap();
    assert_eq!(told.held_for_secs(), 3_600);
    assert_eq!(told.hub(), Some(other_hub()));
    let unnamed = ReportedHold::heard(7, None).unwrap();
    assert_eq!(unnamed.held_for_secs(), 7);
    assert_eq!(unnamed.hub(), None);
}

/// A hub keeps a reported hold until that long after its own clock's now,
/// and at the end of time keeps it there, never panicking (#2078).
#[test]
fn a_reported_hold_ends_that_long_after_the_hubs_now_and_saturates_at_the_end_of_time() {
    let told = ReportedHold {
        held_for_secs: 3 * 24 * 3600,
        hub: None,
    };
    assert_eq!(told.until(at(10)), at(10 + 3 * 24 * 3600));
    assert_eq!(told.until(Timestamp::MAX), Timestamp::MAX);
    let near_the_end = Timestamp::MAX - SignedDuration::from_secs(5);
    assert_eq!(told.until(near_the_end), Timestamp::MAX);
}

fn machine(n: u128) -> AgentId {
    AgentId::from_uuid(crate::Uuid::from_u128(n))
}

fn kept(n: u128, until: Timestamp, awaited: bool) -> HeardHoldAfterLeaving {
    HeardHoldAfterLeaving {
        agent_id: machine(n),
        until,
        awaited,
    }
}

/// A hold the hub keeps runs until its end on the hub's clock, and not at
/// it (#2078).
#[test]
fn a_kept_hold_runs_until_its_end_and_not_at_it() {
    let hold = kept(1, at(100), false);
    assert!(hold.holds(at(0)));
    assert!(hold.holds(at(100) - SignedDuration::from_millis(1)));
    assert!(!hold.holds(at(100)));
}

/// Of the holds the hub keeps, the one that refuses a claim is the latest
/// that runs of a machine other than the claimant that reported the
/// repository, or that the hub still awaits a report from (#2078).
#[test]
fn the_hold_that_refuses_a_claim_is_the_latest_of_a_reporter_or_an_awaited_machine() {
    let claimant = machine(100);
    let reporters = BTreeSet::from([machine(1), machine(2), claimant]);
    let now = at(0);
    assert_eq!(latest_among(&[], &reporters, claimant, now), None);
    let first = kept(1, at(50), false);
    let later = kept(2, at(80), false);
    assert_eq!(
        latest_among(&[first, later], &reporters, claimant, now),
        Some(later)
    );
    assert_eq!(
        latest_among(&[later, first], &reporters, claimant, now),
        Some(later),
        "whatever their order"
    );
    assert_eq!(
        latest_among(&[first, later], &reporters, claimant, at(50)),
        Some(later)
    );
    assert_eq!(
        latest_among(&[first, later], &reporters, claimant, at(80)),
        None,
        "neither runs at its end"
    );
    let elsewhere = kept(3, at(90), false);
    assert_eq!(
        latest_among(&[first, elsewhere], &reporters, claimant, now),
        Some(first),
        "a machine that never reported the repository, and was heard since, holds nothing of it"
    );
    let awaited = kept(3, at(90), true);
    assert_eq!(
        latest_among(&[first, awaited], &reporters, claimant, now),
        Some(awaited),
        "a machine the hub awaits a report from holds every repository"
    );
    let own = kept(100, at(99), true);
    assert_eq!(
        latest_among(&[own], &reporters, claimant, now),
        None,
        "the claimant's own hold doesn't refuse it"
    );
}

/// Of the holds the hub keeps, what holds another machine's claim on a
/// repository: the latest that runs of a machine other than the claimant
/// that reported it; failing that, whether the hub awaits a held machine's
/// report (#2078).
#[test]
fn what_holds_another_machines_claim_is_a_reporters_latest_hold_or_an_awaited_machine() {
    let claimant = machine(100);
    let reporters = BTreeSet::from([machine(1), machine(2), claimant]);
    let now = at(0);
    let reported = |hold: HeardHoldAfterLeaving| {
        Some(HeldOver::Reported {
            machine: hold.agent_id,
            until: hold.until,
        })
    };
    assert_eq!(held_over(&[], &reporters, claimant, now), None);
    let first = kept(1, at(50), false);
    let later = kept(2, at(80), false);
    assert_eq!(
        held_over(&[first, later], &reporters, claimant, now),
        reported(later)
    );
    assert_eq!(
        held_over(&[later, first], &reporters, claimant, now),
        reported(later),
        "whatever their order"
    );
    assert_eq!(
        held_over(&[first, later], &reporters, claimant, at(50)),
        reported(later)
    );
    assert_eq!(
        held_over(&[first, later], &reporters, claimant, at(80)),
        None,
        "neither runs at its end"
    );
    let elsewhere = kept(3, at(90), false);
    assert_eq!(
        held_over(&[elsewhere], &reporters, claimant, now),
        None,
        "a machine that never reported the repository, and was heard since, holds nothing of it"
    );
    let awaited = kept(3, at(90), true);
    assert_eq!(
        held_over(&[awaited], &reporters, claimant, now),
        Some(HeldOver::Awaited)
    );
    assert_eq!(
        held_over(&[awaited], &reporters, claimant, at(90)),
        None,
        "an awaited hold that has run"
    );
    assert_eq!(
        held_over(&[awaited, first], &reporters, claimant, now),
        reported(first),
        "a reporter's hold comes first, even one ending sooner"
    );
    let awaited_reporter = kept(1, at(50), true);
    assert_eq!(
        held_over(&[awaited_reporter], &reporters, claimant, now),
        reported(awaited_reporter),
        "a reporter the hub awaits again"
    );
    let own = kept(100, at(99), true);
    assert_eq!(
        held_over(&[own], &reporters, claimant, now),
        None,
        "the claimant's own hold doesn't hold it"
    );
}

use super::*;

/// `minutes` minutes into the machine's day.
fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

/// The machine's clocks `wall` minutes into its day and `monotonic`
/// minutes into its run.
fn stepped(wall: i64, monotonic: i64) -> ClockSample {
    ClockSample {
        wall: at(wall),
        monotonic: SignedDuration::from_mins(monotonic),
    }
}

/// The machine's clocks `minutes` minutes in, both having run alike.
fn now(minutes: i64) -> ClockSample {
    stepped(minutes, minutes)
}

#[test]
fn a_hub_unreachable_for_15_minutes_is_due_with_its_last_answer_and_not_before() {
    let mut contact = HubContact::default();
    assert_eq!(contact.reached(now(0)), None);
    assert_eq!(contact.due(now(14)), None);
    assert_eq!(
        contact.until_due(now(14)),
        Some(SignedDuration::from_mins(1))
    );
    assert_eq!(contact.due(now(15)), Some(at(0)));
    assert_eq!(contact.until_due(now(15)), None);
}

#[test]
fn an_alert_sent_is_due_no_more_and_its_return_is_told_once() {
    let mut contact = HubContact::default();
    contact.reached(now(0));
    contact.alerted();
    assert_eq!(contact.due(now(60)), None);
    assert_eq!(contact.until_due(now(60)), None);
    assert_eq!(contact.reached(now(61)), Some(at(61)));
    assert_eq!(contact.reached(now(62)), None);
}

#[test]
fn an_alert_no_rule_sent_stays_due_and_tells_no_return() {
    let mut contact = HubContact::default();
    contact.reached(now(0));
    assert_eq!(contact.due(now(20)), Some(at(0)));
    assert_eq!(contact.due(now(30)), Some(at(0)));
    assert_eq!(contact.reached(now(31)), None);
}

#[test]
fn each_answer_starts_the_count_over() {
    let mut contact = HubContact::default();
    contact.reached(now(0));
    contact.reached(now(10));
    assert_eq!(contact.due(now(24)), None);
    assert_eq!(contact.due(now(25)), Some(at(10)));
    assert_eq!(
        contact.until_due(now(20)),
        Some(SignedDuration::from_mins(5))
    );
}

#[test]
fn a_machine_its_hub_never_answered_approved_counts_nothing() {
    let contact = HubContact::default();
    assert_eq!(contact.due(now(600)), None);
    assert_eq!(contact.until_due(now(600)), None);
}

#[test]
fn a_hub_that_holds_the_machine_pending_or_refuses_it_stops_the_count_and_its_alert() {
    let mut contact = HubContact::default();
    contact.reached(now(0));
    contact.alerted();
    contact.forget();
    assert_eq!(contact.due(now(60)), None);
    assert_eq!(contact.until_due(now(60)), None);
    assert_eq!(contact.reached(now(61)), None);
}

#[test]
fn the_count_is_on_the_monotonic_clock_and_names_no_time_in_the_future() {
    let mut contact = HubContact::default();
    contact.reached(now(0));
    // The wall clock set forward an hour hastens nothing.
    assert_eq!(contact.due(stepped(74, 14)), None);
    assert_eq!(contact.due(stepped(75, 15)), Some(at(0)));
    // Set back an hour, the alert names the time now less the 15 minutes.
    assert_eq!(contact.due(stepped(-45, 15)), Some(at(-60)));
}

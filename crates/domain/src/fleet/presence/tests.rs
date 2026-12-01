use super::*;
use crate::Uuid;

fn machine(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

/// `minutes` minutes into the hub's day.
fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

/// The hub's clocks `wall` minutes into its day and `monotonic` minutes
/// into its run.
fn stepped(wall: i64, monotonic: i64) -> ClockSample {
    ClockSample {
        wall: at(wall),
        monotonic: SignedDuration::from_mins(monotonic),
    }
}

/// The hub's clocks `minutes` minutes in, both having run alike.
fn now(minutes: i64) -> ClockSample {
    stepped(minutes, minutes)
}

#[test]
fn a_machine_offline_for_15_minutes_is_due_once_with_since_when() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    let approved = [(machine(1), false)];
    assert_eq!(alerts.due(&approved, now(14)), DueAlerts::default());
    let due = alerts.due(&approved, now(15));
    assert_eq!(due.offline, [(machine(1), at(0))]);
    assert_eq!(due.online, []);
    assert_eq!(alerts.due(&approved, now(60)), DueAlerts::default());
}

#[test]
fn an_offline_machine_the_alerts_dont_know_is_offline_since_the_watch() {
    let mut alerts = OfflineAlerts::default();
    let approved = [(machine(1), false), (machine(2), true)];
    assert_eq!(alerts.due(&approved, now(0)), DueAlerts::default());
    assert_eq!(alerts.due(&approved, now(14)), DueAlerts::default());
    assert_eq!(
        alerts.due(&approved, now(15)).offline,
        [(machine(1), at(0))]
    );
}

#[test]
fn a_machine_already_offline_stays_offline_since_when_it_went() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.went_offline(machine(1), now(10));
    let due = alerts.due(&[(machine(1), false)], now(15));
    assert_eq!(due.offline, [(machine(1), at(0))]);
}

#[test]
fn a_machine_back_after_its_alert_is_due_online_once() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.due(&[(machine(1), false)], now(15));
    alerts.came_online(machine(1), at(20));
    let due = alerts.due(&[(machine(1), true)], now(20));
    assert_eq!(due.offline, []);
    assert_eq!(due.online, [(machine(1), at(20))]);
    assert_eq!(
        alerts.due(&[(machine(1), true)], now(21)),
        DueAlerts::default()
    );
}

#[test]
fn a_machine_back_before_its_alert_is_never_due() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.came_online(machine(1), at(14));
    assert_eq!(
        alerts.due(&[(machine(1), true)], now(30)),
        DueAlerts::default()
    );
}

#[test]
fn a_machine_back_and_gone_again_tells_its_return_and_starts_a_new_wait() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.due(&[(machine(1), false)], now(15));
    alerts.came_online(machine(1), at(20));
    alerts.went_offline(machine(1), now(21));
    let due = alerts.due(&[(machine(1), false)], now(22));
    assert_eq!(due.online, [(machine(1), at(20))]);
    assert_eq!(due.offline, []);
    assert_eq!(
        alerts.due(&[(machine(1), false)], now(36)).offline,
        [(machine(1), at(21))]
    );
}

#[test]
fn a_removed_machine_is_never_due() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.removed(machine(1));
    // Removed before the watch read the approved machines.
    assert_eq!(
        alerts.due(&[(machine(1), false)], now(15)).offline,
        [],
        "a new wait from the watch"
    );
    let mut back = OfflineAlerts::default();
    back.went_offline(machine(1), now(0));
    back.due(&[(machine(1), false)], now(15));
    back.came_online(machine(1), at(20));
    back.removed(machine(1));
    assert_eq!(
        back.due(&[(machine(1), true)], now(20)),
        DueAlerts::default()
    );
}

#[test]
fn a_machine_no_longer_approved_is_forgotten() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.went_offline(machine(2), now(0));
    alerts.due(&[(machine(1), false), (machine(2), false)], now(15));
    alerts.came_online(machine(1), at(16));
    // Neither is approved any more.
    assert_eq!(alerts.due(&[], now(17)), DueAlerts::default());
    alerts.went_offline(machine(3), now(17));
    assert_eq!(alerts.due(&[], now(40)), DueAlerts::default());
}

#[test]
fn an_online_machine_is_never_due_offline() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    assert_eq!(
        alerts.due(&[(machine(1), true)], now(15)),
        DueAlerts::default()
    );
    assert_eq!(
        alerts.due(&[(machine(1), true)], now(30)),
        DueAlerts::default()
    );
}

#[test]
fn an_untold_alert_is_due_again_and_its_return_is_not_told() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.due(&[(machine(1), false)], now(15));
    alerts.untold(machine(1), at(0));
    assert_eq!(
        alerts.due(&[(machine(1), false)], now(16)).offline,
        [(machine(1), at(0))]
    );
    alerts.untold(machine(1), at(0));
    alerts.came_online(machine(1), at(17));
    assert_eq!(
        alerts.due(&[(machine(1), true)], now(17)),
        DueAlerts::default()
    );
}

#[test]
fn an_untold_alert_of_a_machine_that_came_back_meanwhile_tells_no_return() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.due(&[(machine(1), false)], now(15));
    // It came back while the alert was being told, and went again.
    alerts.came_online(machine(1), at(15));
    alerts.went_offline(machine(1), now(16));
    alerts.untold(machine(1), at(0));
    let due = alerts.due(&[(machine(1), false)], now(17));
    assert_eq!(due, DueAlerts::default());
    assert_eq!(
        alerts.due(&[(machine(1), false)], now(31)).offline,
        [(machine(1), at(16))]
    );
}

#[test]
fn an_untold_alert_leaves_a_later_one_alerted() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    alerts.due(&[(machine(1), false)], now(15));
    alerts.untold(machine(1), at(5));
    assert_eq!(
        alerts.due(&[(machine(1), false)], now(16)),
        DueAlerts::default()
    );
}

#[test]
fn several_machines_are_due_by_machine_id() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(2), now(0));
    alerts.went_offline(machine(1), now(1));
    let due = alerts.due(&[(machine(1), false), (machine(2), false)], now(16));
    assert_eq!(due.offline, [(machine(1), at(1)), (machine(2), at(0))]);
}

#[test]
fn a_wall_clock_set_forward_doesnt_hasten_the_alert() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), now(0));
    let approved = [(machine(1), false)];
    assert_eq!(alerts.due(&approved, stepped(61, 1)), DueAlerts::default());
    assert_eq!(alerts.due(&approved, stepped(74, 14)), DueAlerts::default());
    assert_eq!(
        alerts.due(&approved, stepped(75, 15)).offline,
        [(machine(1), at(0))]
    );
}

#[test]
fn a_wall_clock_set_back_doesnt_delay_the_alert() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), stepped(60, 0));
    let approved = [(machine(1), false)];
    assert_eq!(alerts.due(&approved, stepped(14, 14)), DueAlerts::default());
    assert_eq!(
        alerts.due(&approved, stepped(15, 15)).offline,
        [(machine(1), at(0))]
    );
}

#[test]
fn after_a_wall_clock_set_back_the_alert_names_no_future_time() {
    let mut alerts = OfflineAlerts::default();
    // The hub's clock runs 45 minutes fast; it is set back 5 minutes in.
    alerts.went_offline(machine(1), stepped(60, 0));
    let approved = [(machine(1), false)];
    assert_eq!(alerts.due(&approved, stepped(20, 5)), DueAlerts::default());
    assert_eq!(
        alerts.due(&approved, stepped(30, 15)).offline,
        [(machine(1), at(15))]
    );
}

#[test]
fn an_unsent_alert_after_a_wall_clock_set_back_is_due_again() {
    let mut alerts = OfflineAlerts::default();
    alerts.went_offline(machine(1), stepped(60, 0));
    let approved = [(machine(1), false)];
    let due = alerts.due(&approved, stepped(15, 15));
    let (machine_offline, named) = due.offline[0];
    alerts.untold(machine_offline, named);
    assert_eq!(
        alerts.due(&approved, stepped(16, 16)).offline,
        [(machine(1), at(0))]
    );
}

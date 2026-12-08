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

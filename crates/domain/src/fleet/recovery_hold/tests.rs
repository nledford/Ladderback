use super::*;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

#[test]
fn a_hold_is_written_and_read_back() {
    let hold = RecoveryHold::new(at(1_800_000_000)).ran(SignedDuration::from_secs(3_600));
    assert_eq!(
        hold.to_text(),
        "recovered-at = 1800000000\nheld-for = 3600\n"
    );
    assert_eq!(RecoveryHold::parse(&hold.to_text()), Ok(hold));
}

/// The lines may come in either order, with blank lines and a line break of
/// either kind.
#[test]
fn a_hold_is_read_in_any_order() {
    assert_eq!(
        RecoveryHold::parse("\nheld-for=7\r\nrecovered-at = 5\n\n"),
        Ok(RecoveryHold::new(at(5)).ran(SignedDuration::from_secs(7)))
    );
}

/// Anything but the two lines, each once, each a whole number of seconds,
/// isn't a hold: the file is damaged, and holds every grant.
#[test]
fn a_damaged_hold_is_refused() {
    let cases = [
        (
            "",
            HoldRefused::Missing {
                name: "recovered-at",
            },
        ),
        (
            "recovered-at = 5\n",
            HoldRefused::Missing { name: "held-for" },
        ),
        (
            "held-for = 5\n",
            HoldRefused::Missing {
                name: "recovered-at",
            },
        ),
        (
            "recovered-at = 5\nheld-for = -1\n",
            HoldRefused::Malformed { line: 2 },
        ),
        (
            "recovered-at = 5\nheld-for = 1.5\n",
            HoldRefused::Malformed { line: 2 },
        ),
        (
            "recovered-at = 5\nheld-for = \n",
            HoldRefused::Malformed { line: 2 },
        ),
        (
            "recovered-at = 5\nheld-for = +1\n",
            HoldRefused::Malformed { line: 2 },
        ),
        (
            "recovered-at = 5\nheld-for = 99999999999999999999\n",
            HoldRefused::Malformed { line: 2 },
        ),
        (
            "recovered-at = 5\nheld-for = 1\nheld-for = 2\n",
            HoldRefused::Malformed { line: 3 },
        ),
        (
            "recovered-at = 5\nheld-for = 1\nended = 1\n",
            HoldRefused::Malformed { line: 3 },
        ),
        (
            "recovered-at 5\nheld-for = 1\n",
            HoldRefused::Malformed { line: 1 },
        ),
        (
            "held-for = 1\nrecovered-at = 999999999999999\n",
            HoldRefused::Malformed { line: 2 },
        ),
    ];
    for (text, refused) in cases {
        assert_eq!(RecoveryHold::parse(text), Err(refused), "{text:?}");
    }
    let long = format!(
        "recovered-at = 5\nheld-for = 1\n{}",
        "\n".repeat(MAX_HOLD_BYTES)
    );
    assert_eq!(RecoveryHold::parse(&long), Err(HoldRefused::TooLong));
    let at_cap = format!(
        "recovered-at = 5\nheld-for = 1\n{}",
        "\n".repeat(MAX_HOLD_BYTES - 30)
    );
    assert_eq!(at_cap.len(), MAX_HOLD_BYTES);
    assert!(RecoveryHold::parse(&at_cap).is_ok());
}

/// The hold ends at `HOLD` run, not a second before.
#[test]
fn a_hold_ends_once_it_has_run_its_time() {
    let hold = RecoveryHold::new(at(0));
    assert!(!hold.has_ended());
    assert_eq!(hold.left(), HOLD);
    let almost = hold.ran(HOLD - SignedDuration::from_secs(1));
    assert!(!almost.has_ended());
    assert_eq!(almost.left(), SignedDuration::from_secs(1));
    let ended = almost.ran(SignedDuration::from_secs(1));
    assert!(ended.has_ended());
    assert_eq!(ended.left(), SignedDuration::ZERO);
    let past = ended.ran(SignedDuration::from_hours(5));
    assert!(past.has_ended());
    assert_eq!(past.left(), SignedDuration::ZERO);
}

/// Time run only adds: a negative or partial second adds nothing, and the
/// sum stops at the most a duration holds.
#[test]
fn time_run_adds_whole_seconds_and_saturates() {
    let hold = RecoveryHold::new(at(0)).ran(SignedDuration::from_secs(10));
    assert_eq!(hold.ran(SignedDuration::from_secs(-5)), hold);
    assert_eq!(hold.ran(SignedDuration::from_millis(999)), hold);
    assert_eq!(
        hold.ran(SignedDuration::from_millis(2_500)).held_for(),
        SignedDuration::from_secs(12)
    );
    assert_eq!(hold.recovered_at(), at(0));
    let full = hold.ran(SignedDuration::MAX).ran(SignedDuration::MAX);
    assert_eq!(full.held_for(), SignedDuration::from_secs(i64::MAX));
    assert_eq!(full.left(), SignedDuration::ZERO);
    assert_eq!(RecoveryHold::parse(&full.to_text()), Ok(full));
}

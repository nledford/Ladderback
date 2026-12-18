use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

const SERVICE: ProcessId = ProcessId(4100);
const OTHER: ProcessId = ProcessId(4242);

fn held(process: Option<ProcessId>, since: Option<&str>) -> LockHolder {
    LockHolder::Held {
        process,
        since: since.map(at),
    }
}

#[test]
fn a_free_data_folder_is_ladderback_stopped() {
    let now = at("2027-01-15T12:00:00Z");
    assert_eq!(CantRead::of(LockHolder::Free, None, now), CantRead::Stopped);
    assert_eq!(
        CantRead::of(LockHolder::Free, Some(SERVICE), now),
        CantRead::Stopped
    );
}

#[test]
fn a_lock_that_cant_be_read_says_so() {
    let now = at("2027-01-15T12:00:00Z");
    assert_eq!(
        CantRead::of(LockHolder::Unreadable, Some(SERVICE), now),
        CantRead::LockUnreadable
    );
}

#[test]
fn the_service_holding_the_lock_under_a_minute_is_starting() {
    let now = at("2027-01-15T12:00:00Z");
    assert_eq!(
        CantRead::of(
            held(Some(SERVICE), Some("2027-01-15T11:59:00.001Z")),
            Some(SERVICE),
            now
        ),
        CantRead::Starting {
            since: at("2027-01-15T11:59:00.001Z")
        }
    );
    assert_eq!(
        CantRead::of(
            held(Some(SERVICE), Some("2027-01-15T12:00:05Z")),
            Some(SERVICE),
            now
        ),
        CantRead::Starting {
            since: at("2027-01-15T12:00:05Z")
        },
        "a lock time up to five seconds ahead of the clock is still a start"
    );
}

#[test]
fn a_lock_time_more_than_five_seconds_ahead_runs_but_doesnt_answer() {
    let now = at("2027-01-15T12:00:00Z");
    for since in ["2027-01-15T12:00:05.001Z", "2027-01-15T13:00:00Z"] {
        assert_eq!(
            CantRead::of(held(Some(SERVICE), Some(since)), Some(SERVICE), now),
            CantRead::RunningButNotAnswering {
                since: Some(at(since))
            },
            "{since}"
        );
    }
}

#[test]
fn the_service_holding_the_lock_a_minute_or_more_runs_but_doesnt_answer() {
    let now = at("2027-01-15T12:00:00Z");
    for since in ["2027-01-15T11:59:00Z", "2027-01-15T11:00:00Z"] {
        assert_eq!(
            CantRead::of(held(Some(SERVICE), Some(since)), Some(SERVICE), now),
            CantRead::RunningButNotAnswering {
                since: Some(at(since))
            }
        );
    }
    assert_eq!(
        CantRead::of(held(Some(SERVICE), None), Some(SERVICE), now),
        CantRead::RunningButNotAnswering { since: None },
        "with no time to read, a start can't be told"
    );
}

#[test]
fn any_other_holder_is_another_program() {
    let now = at("2027-01-15T12:00:00Z");
    let since = Some("2027-01-15T11:59:30Z");
    assert_eq!(
        CantRead::of(held(Some(OTHER), since), Some(SERVICE), now),
        CantRead::HeldByAnotherProgram {
            process: Some(OTHER),
            since: since.map(at)
        }
    );
    assert_eq!(
        CantRead::of(held(Some(OTHER), since), None, now),
        CantRead::HeldByAnotherProgram {
            process: Some(OTHER),
            since: since.map(at)
        },
        "no service runs"
    );
    assert_eq!(
        CantRead::of(held(None, None), Some(SERVICE), now),
        CantRead::HeldByAnotherProgram {
            process: None,
            since: None
        },
        "a lock file that names no process is never the service's"
    );
}

#[test]
fn a_start_is_reviewed_when_it_reads_as_running_but_not_answering() {
    assert_eq!(
        CantRead::Starting {
            since: at("2027-01-15T11:59:30Z")
        }
        .review_at(),
        Some(at("2027-01-15T12:00:30Z"))
    );
    for settled in [
        CantRead::Stopped,
        CantRead::RunningButNotAnswering {
            since: Some(at("2027-01-15T11:59:30Z")),
        },
        CantRead::HeldByAnotherProgram {
            process: Some(OTHER),
            since: Some(at("2027-01-15T11:59:30Z")),
        },
        CantRead::LockUnreadable,
        CantRead::AnswerUnreadable,
        CantRead::NoAccess,
        CantRead::DifferentBuild {
            older: Older::Daemon,
        },
    ] {
        assert_eq!(settled.review_at(), None, "{settled:?}");
    }
}

#[test]
fn reconnecting_waits_a_second_then_twice_as_long_up_to_thirty() {
    let mut waits = Vec::new();
    let mut previous = None;
    for _ in 0..8 {
        let wait = reconnect_after(previous);
        waits.push(wait.as_secs());
        previous = Some(wait);
    }
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    assert_eq!(
        reconnect_after(Some(SignedDuration::MAX)),
        LONGEST_RECONNECT
    );
}

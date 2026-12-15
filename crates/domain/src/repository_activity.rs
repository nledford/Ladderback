//! Repository activity from another backup program.

use crate::Timestamp;

/// Whether a repository still shows activity from restic after Ladderback's
/// first use of it.
#[must_use]
pub fn restic_is_active(
    snapshots: impl IntoIterator<Item = (Timestamp, String, Vec<String>)>,
    first_use: Option<Timestamp>,
    lock_present: bool,
) -> bool {
    if lock_present {
        return true;
    }
    snapshots.into_iter().any(|(time, program, _tags)| {
        program.starts_with("restic ")
            && match first_use {
                Some(first_use) => time > first_use,
                None => true,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).expect("a test timestamp")
    }

    #[test]
    fn a_restic_snapshot_after_ladderbacks_first_use_is_active() {
        assert!(restic_is_active(
            [(at(20), "restic 0.19.1".to_owned(), Vec::new())],
            Some(at(10)),
            false,
        ));
    }

    #[test]
    fn an_old_restic_snapshot_is_not_active_without_a_lock() {
        assert!(!restic_is_active(
            [(at(10), "restic 0.19.1".to_owned(), Vec::new())],
            Some(at(10)),
            false,
        ));
    }

    #[test]
    fn a_lock_is_active_even_without_a_restic_snapshot() {
        assert!(restic_is_active([], None, true));
    }
}

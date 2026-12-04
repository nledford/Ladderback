use super::FirstRead;

/// The stream opened while the read was out: that opening found the read
/// still out and asked nothing, so the read's failure asks once more.
#[test]
fn a_first_read_that_failed_after_the_stream_opened_is_sent_again() {
    assert!(FirstRead::sent(0).again(1));
    assert!(FirstRead::sent(3).again(5));
}

/// With no opening while it was out, the daemon is still away: the read
/// waits for the stream's next opening rather than asking in a loop.
#[test]
fn a_first_read_that_failed_with_no_opening_meanwhile_waits_for_the_next() {
    assert!(!FirstRead::sent(0).again(0));
    assert!(!FirstRead::sent(4).again(4));
}

/// The page counts openings with a wrapping add: one past the count's end
/// is still an opening.
#[test]
fn an_opening_that_wraps_the_count_still_counts() {
    assert!(FirstRead::sent(u64::MAX).again(0));
}

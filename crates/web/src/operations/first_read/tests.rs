use super::{FirstRead, reopen_log, retry_log};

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

#[test]
fn only_an_unanswered_first_log_page_retries_an_opening_during_the_read() {
    let sent = FirstRead::sent(2);
    assert!(retry_log(sent, None, false, || 3));
    assert!(!retry_log(sent, None, false, || 2));
    // Both a page and a refusal are answers, even if the stream opened.
    assert!(!retry_log(sent, None, true, || 3));
    assert!(!retry_log(sent, Some(42), false, || 3));
    assert!(!retry_log(sent, Some(42), true, || 3));
}

#[test]
fn only_a_failed_first_log_read_is_retried_on_a_later_opening() {
    assert!(reopen_log(true, || false, || true));
    assert!(!reopen_log(false, || false, || true));
    assert!(!reopen_log(true, || true, || true));
    assert!(!reopen_log(true, || false, || false));
    assert!(!reopen_log(true, || true, || false));
}

#[test]
fn openings_before_and_after_a_failed_first_read_each_cause_one_retry() {
    let first = FirstRead::sent(0);
    // An opening during the read sees no failure yet.
    assert!(!reopen_log(true, || false, || false));
    assert!(retry_log(first, None, false, || 1));
    // The retry has seen that opening already and waits if it fails too.
    let retry = FirstRead::sent(1);
    assert!(!retry_log(retry, None, false, || 1));
    assert!(reopen_log(true, || false, || true));
    // A successful first page makes a later failure the button's to retry.
    assert!(!reopen_log(true, || true, || true));
}

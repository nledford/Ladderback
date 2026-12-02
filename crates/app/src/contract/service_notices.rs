//! The `ServiceNotices` contract (§16, decision 201): what the daemon tells
//! its service manager is heard in order, the watchdog is the manager's, and
//! a manager that can't be reached is an error that a later notice outlives.

use std::sync::Arc;

use domain::SignedDuration;

use crate::ports::{Notice, ServiceNotices};

/// A service manager listening for the daemon's notices: a fake that keeps
/// them, or a socket the real adapter sends to.
pub trait ServiceNoticesHarness {
    /// What tells the manager, which keeps `watchdog`, or none.
    fn notices(&self, watchdog: Option<SignedDuration>) -> Arc<dyn ServiceNotices>;
    /// What the manager heard of the latest [`Self::notices`], in order,
    /// and not yet read here.
    fn heard(&self) -> Vec<Notice>;
    /// The manager can't be reached from now on.
    fn go_away(&self);
    /// The manager can be reached again.
    fn come_back(&self);
}

pub fn run(harness: &dyn ServiceNoticesHarness) {
    each_notice_is_heard_in_the_order_it_was_told(harness);
    the_watchdog_is_the_one_the_manager_keeps(harness);
    a_manager_that_cannot_be_reached_hears_nothing_and_a_later_notice_is_tried_afresh(harness);
}

fn each_notice_is_heard_in_the_order_it_was_told(harness: &dyn ServiceNoticesHarness) {
    let notices = harness.notices(None);
    for notice in [Notice::Ready, Notice::Alive, Notice::Alive] {
        assert_eq!(notices.tell(notice), Ok(()), "{notice:?}");
    }
    assert_eq!(
        harness.heard(),
        [Notice::Ready, Notice::Alive, Notice::Alive]
    );
}

fn the_watchdog_is_the_one_the_manager_keeps(harness: &dyn ServiceNoticesHarness) {
    let ninety = SignedDuration::from_secs(90);
    assert_eq!(harness.notices(Some(ninety)).watchdog(), Some(ninety));
    assert_eq!(harness.notices(None).watchdog(), None);
}

fn a_manager_that_cannot_be_reached_hears_nothing_and_a_later_notice_is_tried_afresh(
    harness: &dyn ServiceNoticesHarness,
) {
    let notices = harness.notices(None);
    harness.go_away();
    let told = notices.tell(Notice::Ready);
    assert!(told.is_err(), "a manager that is away heard {told:?}");
    assert!(
        told.is_err_and(|unheard| !unheard.detail.is_empty()),
        "the error says why"
    );
    harness.come_back();
    assert_eq!(notices.tell(Notice::Ready), Ok(()));
    assert_eq!(harness.heard(), [Notice::Ready]);
}

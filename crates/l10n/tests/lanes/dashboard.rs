//! The hub dashboard's summary sentence (decision 175): one machine is named
//! as "this machine", every other count as "N of M machines".

use api::MsgArg;
use l10n::MessageId;

use crate::support::english;

fn summary(count: u64, attention: u64) -> String {
    let shown = english().message(
        MessageId::new("ui-dashboard-summary"),
        &[
            ("count", MsgArg::Count(count)),
            ("attention", MsgArg::Count(attention)),
        ],
    );
    assert!(shown.problems().is_empty(), "{:?}", shown.problems());
    shown.text().to_owned()
}

#[test]
fn the_summary_of_one_machine_says_this_machine() {
    assert_eq!(summary(1, 0), "This machine needs no attention.");
    assert_eq!(summary(1, 1), "This machine needs attention:");
}

#[test]
fn the_summary_of_more_machines_counts_them() {
    assert_eq!(summary(3, 0), "None of 3 machines needs attention.");
    assert_eq!(summary(3, 1), "1 of 3 machines needs attention:");
    assert_eq!(summary(4, 3), "3 of 4 machines need attention:");
}

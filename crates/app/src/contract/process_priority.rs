use domain::planning::{BackgroundWork, DiskPriority, Lowering, Nice, Priority};

use crate::ports::{LoweredStart, ProcessPriority};

/// Sets up a process priority port and the processes it is tried on: a
/// fake told which process is gone, or the real adapter with a child the
/// harness started and one that has exited.
pub trait ProcessPriorityHarness: Send + Sync {
    fn port(&self) -> &dyn ProcessPriority;
    /// A process that runs until the harness is dropped, at the priority it
    /// started with; a new one at each call.
    fn live(&self) -> u32;
    /// A process that has exited and been reaped.
    fn gone(&self) -> u32;
    /// The nice the processes start at, which a user can't go below: the
    /// test run's own, as `nice just test` makes it.
    fn starting_nice(&self) -> u8;
}

pub fn run(harness: &dyn ProcessPriorityHarness) {
    a_live_process_goes_to_the_background_without_a_refusal(harness);
    a_live_process_takes_a_nice_without_a_refusal(harness);
    a_nice_of_zero_asks_for_nothing(harness);
    a_nice_at_or_below_the_current_one_is_no_refusal(harness);
    a_process_that_is_gone_is_refused(harness);
    a_start_at_a_nice_of_zero_has_nothing_before_the_command(harness);
    a_start_lowered_is_refused_nothing(harness);
}

/// The nice values of `values`, every one in its range.
fn nices<const N: usize>(values: [i64; N]) -> Vec<Nice> {
    let nices: Vec<Nice> = values
        .into_iter()
        .filter_map(|value| Nice::new(value).ok())
        .collect();
    assert_eq!(nices.len(), N, "{values:?} are nice values");
    nices
}

/// A nice of its own, the disk as it started.
fn at(nice: Nice) -> Lowering {
    Priority::Nice(nice).lowering(BackgroundWork::Backup)
}

fn a_live_process_goes_to_the_background_without_a_refusal(harness: &dyn ProcessPriorityHarness) {
    for work in [BackgroundWork::Backup, BackgroundWork::Maintenance] {
        let lowering = Priority::Background.lowering(work);
        let refused = harness.port().lower(harness.live(), lowering);
        assert!(refused.is_empty(), "{work:?}: {refused:?}");
    }
}

/// From the nice the processes start at, which an unprivileged user can't
/// go below, up to the politest.
fn a_live_process_takes_a_nice_without_a_refusal(harness: &dyn ProcessPriorityHarness) {
    let start = i64::from(harness.starting_nice());
    for nice in nices([1, 7, 19]) {
        if i64::from(nice.get()) <= start {
            continue;
        }
        let refused = harness.port().lower(harness.live(), at(nice));
        assert!(refused.is_empty(), "{nice:?}: {refused:?}");
    }
}

/// Nothing is asked, so a process that is gone isn't refused either.
fn a_nice_of_zero_asks_for_nothing(harness: &dyn ProcessPriorityHarness) {
    for zero in nices([0]) {
        let lowering = Lowering {
            nice: zero,
            disk: DiskPriority::AsStarted,
        };
        let refused = harness.port().lower(harness.gone(), lowering);
        assert!(refused.is_empty(), "{refused:?}");
    }
}

/// A process already as polite as asked, or politer, stays as it is: an
/// unprivileged user may not raise it, and that is no refusal.
fn a_nice_at_or_below_the_current_one_is_no_refusal(harness: &dyn ProcessPriorityHarness) {
    let pid = harness.live();
    let refused = harness.port().lower(pid, at(Nice::POLITEST));
    assert!(refused.is_empty(), "{refused:?}");
    for nice in nices([1, 19]) {
        let refused = harness.port().lower(pid, at(nice));
        assert!(refused.is_empty(), "{nice:?} after 19: {refused:?}");
    }
}

fn a_process_that_is_gone_is_refused(harness: &dyn ProcessPriorityHarness) {
    let lowerings = [
        Priority::Background.lowering(BackgroundWork::Backup),
        Priority::Background.lowering(BackgroundWork::Maintenance),
    ]
    .into_iter()
    .chain(nices([19]).into_iter().map(at));
    for lowering in lowerings {
        let refused = harness.port().lower(harness.gone(), lowering);
        assert!(
            !refused.is_empty(),
            "{lowering:?} of a process that is gone"
        );
        assert!(
            refused.iter().all(|refusal| !refusal.detail.is_empty()),
            "every refusal says why: {refused:?}"
        );
    }
}

/// A command started at a nice of 0, its disk as it started, runs as it
/// is: nothing is put before it.
fn a_start_at_a_nice_of_zero_has_nothing_before_the_command(harness: &dyn ProcessPriorityHarness) {
    for zero in nices([0]) {
        let lowering = Lowering {
            nice: zero,
            disk: DiskPriority::AsStarted,
        };
        assert_eq!(
            harness.port().start_lowered(lowering),
            LoweredStart::default()
        );
    }
}

fn a_start_lowered_is_refused_nothing(harness: &dyn ProcessPriorityHarness) {
    let lowerings = [
        Priority::Background.lowering(BackgroundWork::Backup),
        Priority::Background.lowering(BackgroundWork::Maintenance),
    ]
    .into_iter()
    .chain(nices([1, 7, 19]).into_iter().map(at));
    for lowering in lowerings {
        let start = harness.port().start_lowered(lowering);
        assert!(start.refused.is_empty(), "{lowering:?}: {start:?}");
    }
}

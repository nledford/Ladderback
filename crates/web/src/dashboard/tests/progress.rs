//! A running machine's progress bar.

use super::*;

/// A machine's progress draws as the Operations page's bar does, its last
/// report and the start of its measure both when the hub heard it, and
/// of its operation's run.
#[test]
fn a_machines_progress_reads_as_the_shared_bar_draws_it() {
    let heard = Some(jiff::Timestamp::from_millisecond(AT_MS).unwrap());
    assert_eq!(
        progress_reading(&MachineProgressDto {
            operation: "018f0000-0000-7000-8000-000000000001".to_owned(),
            ..progress(AT)
        }),
        Progress {
            step: Some(api::OperationStep::BackingUp),
            unit: api::ProgressUnit::Bytes,
            current: 512,
            total: Some(2048),
            reported_at: heard,
            since: heard,
            run: Some(0x018f_0000_0000_7000_8000_0000_0000_0001),
        }
    );
}

/// A machine's progress of an operation whose ID isn't a UUID is of no
/// known run, so it measures no pace (#2330).
#[test]
fn a_progress_of_an_operation_that_is_no_uuid_is_of_no_run() {
    let reading = progress_reading(&progress(AT));
    assert_eq!(reading.run, None);
    assert_eq!(reading.current, 512);
}

/// A time the page can't read draws the bar with no time, never a wrong one.
#[test]
fn a_progress_heard_at_an_unreadable_time_shows_no_time() {
    let reading = progress_reading(&progress("yesterday"));
    assert_eq!((reading.reported_at, reading.since), (None, None));
    assert_eq!(reading.current, 512);
}

/// While a machine backs up the one plan its plans say runs, and the run
/// the bar measures started when that plan's run did, to the second, its
/// progress bar names that plan (#1791), a plan queued beside it no
/// matter. It says its step's own words when it runs another step, reports
/// no step, or runs nothing; when its plans name no plan that runs, or
/// several; and when the run it measures can't be tied to the plan's, as
/// while a machine's plans, read once a minute, still say a plan runs that
/// has ended, the next one backing up, since a name it can't vouch for
/// would be wrong.
#[test]
fn a_backup_of_the_one_running_plan_names_it_and_any_other_run_says_its_step() {
    let started = |minutes: i64| MachineOperationDto {
        operation: "op-1".to_owned(),
        started_at: jiff::Timestamp::from_millisecond(AT_MS + minutes * MINUTE_MS + 400)
            .ok()
            .map(|at| at.to_string()),
        ended_at: None,
        outcome: MachineOutcomeDto::Running,
        code: None,
        args: std::collections::BTreeMap::new(),
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    };
    let backing_up = |plans| {
        let mut machine = online(with_plans(machine("demo-desktop", AT), plans, 0));
        machine.progress = Some(progress(AT));
        machine.operations = vec![started(-5)];
        machine
    };
    let one_named = || {
        backing_up(vec![
            plan("documents", Some(("queued", -1)), Some(60)),
            plan("photos", Some(("running", -5)), Some(60)),
            plan("music", Some(("succeeded", -60)), None),
        ])
    };
    let one = one_named();
    assert_eq!(
        progress_words(&one),
        Some(Words {
            id: msg::UI_MACHINE_CARD_BACKING_UP,
            args: vec![("plan", MsgArg::Text("photos".to_owned()))],
        })
    );
    let mut indexing = one.clone();
    if let Some(progress) = indexing.progress.as_mut() {
        progress.step = Some(api::OperationStep::ReadingIndex);
    }
    assert_eq!(progress_words(&indexing), None, "another step says itself");
    let mut unstepped = one.clone();
    if let Some(progress) = unstepped.progress.as_mut() {
        progress.step = None;
    }
    assert_eq!(progress_words(&unstepped), None, "no step says working");
    let mut idle = one;
    idle.progress = None;
    assert_eq!(progress_words(&idle), None, "nothing runs");

    let none = backing_up(vec![plan("photos", Some(("succeeded", -5)), None)]);
    assert_eq!(progress_words(&none), None, "no plan says it runs");
    let unreported = backing_up(Vec::new());
    assert_eq!(progress_words(&unreported), None, "no plan reported");
    let two = backing_up(vec![
        plan("photos", Some(("running", -5)), None),
        plan("documents", Some(("running", -2)), None),
    ]);
    assert_eq!(progress_words(&two), None, "two plans run");
    let mut next = one_named();
    next.operations = vec![started(-1)];
    assert_eq!(
        progress_words(&next),
        None,
        "the run measured started after the plan's: another plan's"
    );
    let mut unlisted = one_named();
    unlisted.operations = Vec::new();
    assert_eq!(
        progress_words(&unlisted),
        None,
        "the run measured isn't listed"
    );
}

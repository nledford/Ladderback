//! Steps for `features/maintenance/restic_active.feature`: they give the
//! scripted repository of the forget scenarios snapshots restic and
//! Ladderback made, and what its `locks/` shows, and read whether a prune
//! was refused or ran.

use app::maintenance::MaintenanceError;
use app::ports::Clock as _;
use cucumber::{given, then};
use domain::SignedDuration;
use domain::execution::WarningKind;
use domain::repository_activity::LockCheck;

use super::Agent;

#[given(expr = "the repository holds a snapshot {word} made {int} day(s) ago")]
fn made_by(agent: &mut Agent, program: String, days: i64) {
    let program = match program.as_str() {
        "Ladderback" => "ladderback 0.4.0",
        "restic" => "restic 0.19.1",
        other => panic!("no program {other}"),
    };
    let time = agent.clock.now() - SignedDuration::from_hours(days * 24);
    agent.forget.snapshot_by(time, program);
}

#[given("restic holds a lock on the repository")]
fn locked(agent: &mut Agent) {
    agent.forget.locks = LockCheck::Fresh;
}

#[given("the repository's locks can't be looked at")]
fn unchecked(agent: &mut Agent) {
    agent.forget.locks = LockCheck::Unchecked;
}

#[then("the prune is refused because restic is still writing to the repository")]
fn refused(agent: &mut Agent) {
    let error = agent.forget.take_refused();
    assert!(
        matches!(error, Some(MaintenanceError::ResticActive)),
        "{error:?}"
    );
}

#[then("the engine was never asked to prune the repository")]
fn never_pruned(agent: &mut Agent) {
    let jobs = agent.forget.jobs();
    assert!(!jobs.contains(&"prune"), "the jobs: {jobs:?}");
}

#[then("the operation warns that its prune couldn't look for restic's locks")]
fn warns_unchecked(agent: &mut Agent) {
    assert!(
        agent
            .operation()
            .warnings()
            .iter()
            .any(|warning| warning.kind == WarningKind::ResticLocksUnchecked),
        "{:?}",
        agent.operation().warnings()
    );
}

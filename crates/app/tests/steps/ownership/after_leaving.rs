//! Holds after leaving a hub, for `maintenance/ownership.feature`.

use super::registry::holds_at_epoch;

use super::*;

/// The hub's own maintenance waits while a machine that left its previous
/// hub is held after leaving, for as long as that hold still runs by the
/// hub's clock (#2078).
#[then(
    expr = "the hub's {word} of {string} was refused because {string} is held after leaving its previous hub, for {int} more {word}"
)]
fn hub_refused_held_after_leaving(
    world: &mut Agent,
    _kind: String,
    _repository: String,
    machine: String,
    count: i64,
    unit: String,
) {
    let left = match unit.as_str() {
        "day" | "days" => SignedDuration::from_hours(24 * count),
        "second" | "seconds" => SignedDuration::from_secs(count),
        other => panic!("no hold runs for {count} more {other}"),
    };
    let until = world.ownership.clock.now().checked_add(left).unwrap();
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HeldForMachineThatLeft {
                machine: Some(machine),
                until,
            }
        )))
    );
}

/// What a machine that left its previous hub with `ladderback unpair`
/// tells the hub it pairs with next: how long its hold after leaving still
/// runs, naming no hub, read as its `Hello` enters the hub, capped (#2078).
#[given(
    expr = "{string} told the hub it is held after leaving its previous hub for {int} more day(s)"
)]
#[when(
    expr = "{string} tells the hub it is held after leaving its previous hub for {int} more day(s)"
)]
async fn tells_held_after_leaving(world: &mut Agent, machine: String, days: u64) {
    let agent_id = world.ownership.machine(&machine);
    let held = ReportedHold::heard(days * 24 * 60 * 60, None).expect("a hold of a day or more");
    world
        .ownership
        .hub
        .hear_hold(agent_id, held)
        .await
        .expect("the hub keeps the hold");
}

#[when(expr = "{string} tells the hub its person said its previous hub is gone")]
async fn tells_old_hub_gone(world: &mut Agent, machine: String) {
    let agent_id = world.ownership.machine(&machine);
    world
        .ownership
        .hub
        .end_hold(agent_id)
        .await
        .expect("the hub ends the hold");
}

/// `machine` reports that it uses no repository.
#[when(expr = "{string} reports no repository")]
async fn reports_nothing(world: &mut Agent, machine: String) {
    world.ownership.report(&machine, Vec::new()).await;
}

/// The hub put the claim off, as in its start window: it grants no new
/// lease while it can't know which repositories a held machine uses
/// (#2078).
#[then(expr = "the claim of {string} was put off")]
fn put_off(world: &mut Agent, machine: String) {
    let outcome = world.ownership.outcome(&machine);
    assert_eq!(outcome, ClaimOutcome::Refused(ClaimRefused::Starting));
    assert!(outcome.put_off_by_the_hub());
}

/// The claim was refused for the hold of `held`, which reported the
/// repository, ending `days` days from now on the hub's clock; a machine
/// is shown it as another machine using the repository (#2078).
#[then(
    expr = "the claim of {string} was refused because {string} is held after leaving its previous hub, for {int} more days"
)]
fn refused_held_after_leaving(world: &mut Agent, machine: String, held: String, days: i64) {
    let outcome = world.ownership.outcome(&machine);
    let until = world
        .ownership
        .clock
        .now()
        .checked_add(SignedDuration::from_hours(24 * days))
        .unwrap();
    assert_eq!(
        outcome,
        ClaimOutcome::Refused(ClaimRefused::HeldAfterLeaving {
            machine: world.ownership.machine(&held),
            until,
        })
    );
    assert_eq!(outcome.refused_for(), Some(RefusedFor::Shared));
}

/// The hub's registry still counts the lease, whatever its holder was
/// told: no other machine is granted the repository while it binds.
#[then(expr = "the hub still counts the lease of {string} on {string} at epoch {int}")]
async fn still_counts(world: &mut Agent, machine: String, repository: String, number: u64) {
    holds_at_epoch(world, machine, repository, number).await;
}

//! Hub recovery hold steps for `maintenance/ownership.feature`.

use super::*;

// The hub's recovery hold (decision 185).

/// Keeps a recovery hold made at the hub's now in its data folder, as a
/// recovery onto an empty data folder will, and starts the hub again, as
/// the hold is read at the start.
#[given("the hub was recovered onto an empty data folder just now")]
#[when("the hub was recovered onto an empty data folder just now")]
async fn recovered_onto_empty(world: &mut Agent) {
    let made = world.ownership.clock.now();
    world
        .ownership
        .hold_files
        .write_recovery_hold(&domain::fleet::RecoveryHold::new(made))
        .await
        .unwrap();
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[given("the hub's recovery hold file is there but can't be read")]
fn hold_unreadable(world: &mut Agent) {
    world
        .ownership
        .hold_files
        .refuse_hold(Some(app::ports::IdentityError::Damaged {
            file: domain::fleet::KeyFile::HubRecoveryHold,
        }));
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then(expr = "the claim of {string} was refused because the hub's recovery hold runs")]
fn refused_held_by_hold(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Held)
    );
}

#[when(expr = "{string} reports the repository {string} without claiming it")]
async fn reports_without_claim(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .report_without_claim(&machine, &repository)
        .await;
}

/// A report that claims nothing is told so while the hold runs, never
/// refused as a claim would be.
#[then(expr = "the report of {string} claimed nothing")]
fn claimed_nothing(world: &mut Agent, machine: String) {
    assert_eq!(world.ownership.outcome(&machine), ClaimOutcome::NoClaim);
}

/// The leases of the machine that runs the hub: it isn't paired, so its
/// maintenance of its own claims no lease, and only the hold holds it.
fn hubs_own_leases(world: &Agent) -> MaintenanceLeases {
    MaintenanceLeases::new(
        Arc::new(InMemoryIdentity::default()),
        Arc::new(InMemoryLeaseCache::default()),
        world.ownership.clock.clone(),
    )
    .with_hold(world.ownership.hold.clone())
}

#[then(expr = "the hub's own maintenance of {string} is refused because its recovery hold runs")]
async fn hubs_own_refused(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        hubs_own_leases(world).permits(Some(&id)).await,
        Err(NoLease::RecoveryHold)
    );
}

/// The hold no longer refuses the hub's own maintenance. This is the hold's
/// gate alone: whether a machine holds a lease on the repository is not
/// looked at here (#2027).
#[then(expr = "the recovery hold no longer refuses the hub's own maintenance of {string}")]
async fn hubs_own_not_held(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(hubs_own_leases(world).permits(Some(&id)).await, Ok(None));
}

#[then(
    expr = "the hub's own maintenance of {string} is refused until a person mends its recovery hold file and restarts the hub"
)]
async fn hubs_own_refused_unreadable(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        hubs_own_leases(world).permits(Some(&id)).await,
        Err(NoLease::HoldUnreadable)
    );
}

#[when("7 days and 1 hour less 1 second pass on the hub")]
fn hold_less_a_second(world: &mut Agent) {
    world
        .ownership
        .pass(domain::fleet::HOLD - SignedDuration::from_secs(1));
}

#[when("1 second passes on the hub")]
fn a_second_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_secs(1));
}

#[when("3 days less 1 second pass on the hub")]
fn three_days_less_a_second(world: &mut Agent) {
    world
        .ownership
        .pass(SignedDuration::from_hours(72) - SignedDuration::from_secs(1));
}

#[when("7 days and 1 hour pass on the hub")]
fn seven_days_and_an_hour(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(7 * 24 + 1));
}

#[when(expr = "{int} hours pass on the hub")]
fn hours_pass(world: &mut Agent, hours: i64) {
    world.ownership.pass(SignedDuration::from_hours(hours));
}

#[when(expr = "{int} minutes pass on the hub")]
fn minutes_pass(world: &mut Agent, minutes: i64) {
    world.ownership.pass(SignedDuration::from_mins(minutes));
}

/// The daemon writes the time the hold ran at least every hour.
#[when(
    expr = "{int} hours pass on the hub, which writes the time its recovery hold ran every hour"
)]
async fn hours_pass_counted(world: &mut Agent, hours: u32) {
    for _ in 0..hours {
        world.ownership.pass(SignedDuration::from_hours(1));
        world.ownership.hold.count().await.unwrap();
    }
}

#[when("the hub stops without writing the time its recovery hold ran, and starts again")]
fn crashes_and_starts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then(expr = "the hub's recovery hold has {int} hours left")]
fn hold_left(world: &mut Agent, hours: i64) {
    assert_eq!(
        world.ownership.hold.standing(),
        HoldStanding::Running {
            left: SignedDuration::from_hours(hours)
        }
    );
}

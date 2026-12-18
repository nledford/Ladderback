//! Registry restart and restore steps for `maintenance/ownership.feature`.

use super::*;

#[given("the hub's database is backed up")]
#[when("the hub's database is backed up")]
fn database_backed_up(world: &mut Agent) {
    world.ownership.backup = Some(world.ownership.owners.backup());
}

#[when("the hub is restored from that backup and starts")]
fn restored_and_starts(world: &mut Agent) {
    let backup = world.ownership.backup.take().expect("a backup was made");
    world.ownership.start_hub(Arc::new(backup));
}

#[when("the hub restarts")]
fn hub_restarts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

//! Steps for the scenarios of `features/fleet/pairing.feature` in which a
//! machine follows its hub's recovery: the hub sends the recoveries it
//! keeps in `Challenge`, and the machine checks them from the recovery key
//! it pinned and keeps the new keys once `Welcome` holds (§16, decisions
//! 120, "Rotation, recovery and the handover chain", 137 and 203).

use std::sync::Arc;

use app::fakes::{
    FakeClock, FakeSigning, InMemoryConfigStore, InMemoryOperationStore, InMemoryOutbox,
};
use app::leases::MaintenanceLeases;
use app::others_snapshots::OthersSnapshots;
use app::pairing::{ChallengeRefused, ConnectFailure, HubPairing, signed_grants};
use app::ports::{Clock as _, ConfigStore as _, Identity as _};
use app::sync::SyncWithHub;
use cucumber::{given, then, when};
use domain::fleet::{HubPin, OutboxEpoch, WelcomeRefused};
use domain::maintenance::{Lease, LeaseEpoch};
use domain::{RepositoryId, SignedDuration, Timestamp, Uuid};

use super::following::NEW_ADDRESS;
use super::sync_replay::Running;
use super::{Agent, Hub, PairingWorld};

/// What the recovery scenarios keep between steps.
#[derive(Default)]
pub(super) struct FollowedWorld {
    /// The first agent's leases, on the lease cache of its machine.
    leases: Option<Arc<MaintenanceLeases>>,
    /// The first agent's sync loop, once it runs.
    sync: Option<Running>,
    /// A copy of the hub's key files from before its recovery, as someone
    /// with its leaked key answers with them.
    leaked: Option<Arc<HubPairing>>,
}

/// The repository the agent's configuration maintains with `local`
/// maintenance (`held_prunes::config`'s "demo").
fn repository() -> RepositoryId {
    RepositoryId::parse(&"07".repeat(32)).expect("a repository ID")
}

/// The highest epoch a hub can grant: the most a machine's store keeps, and
/// the most a report's floor carries back on the wire.
const HIGHEST_EPOCH: u64 = i64::MAX.unsigned_abs();

impl PairingWorld {
    async fn first_pin(&self) -> HubPin {
        self.first().identity.pin().await.unwrap().expect("a pin")
    }

    /// The first agent's leases, made once on its machine's lease cache.
    fn followed_leases(&mut self, clock: Arc<FakeClock>) -> Arc<MaintenanceLeases> {
        let machine = self.first().clone();
        self.followed
            .leases
            .get_or_insert_with(|| {
                Arc::new(MaintenanceLeases::new(
                    machine.identity.clone(),
                    machine.leases.clone(),
                    clock,
                ))
            })
            .clone()
    }
}

/// The agent's clock: as its sync loop's clock reads at first.
fn agent_clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_000).unwrap(),
    ))
}

#[given("the person gave the agent an address where someone with the hub's leaked key answers")]
async fn gave_leaked_address(agent: &mut Agent) {
    let world = &mut agent.pairing;
    // A copy of the hub's key files and registry answers there.
    let leaked = world.hub().copied().await;
    let machine = world.first().clone();
    world
        .give_address(&machine, NEW_ADDRESS, Some(&leaked))
        .await;
    world.followed.leaked = Some(leaked.pairing.clone());
    world.connected();
    assert_eq!(
        world.addresses().await,
        [NEW_ADDRESS, "https://hub.example:9443"]
    );
}

#[given("someone with the hub's leaked key sent the agent the highest possible generation")]
async fn sent_highest_generation(agent: &mut Agent) {
    // This build's hub signs only its first generation, so no hub here can
    // send another: the pin is left as the leaked key's signed `Welcome`
    // would leave it.
    let identity = agent.pairing.first().identity.clone();
    let mut pin = identity.pin().await.unwrap().expect("a pin");
    pin.generation = u64::MAX;
    identity.write_pin(&pin).await.unwrap();
}

#[given("the hub's leaked key granted the agent a repository at the highest generation and epoch")]
async fn leaked_grant(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let clock = agent_clock();
    let leases = world.followed_leases(clock.clone());
    let holder = world.first().agent_id;
    let hub = world.hub();
    let lease = Lease {
        holder,
        epoch: LeaseEpoch::new(HIGHEST_EPOCH).expect("an epoch"),
        expires_at: clock
            .now()
            .checked_add(SignedDuration::from_hours(7 * 24))
            .expect("a time"),
    };
    let grants = signed_grants(
        &FakeSigning,
        &hub.keys,
        holder,
        u64::MAX,
        clock.now(),
        vec![(repository(), lease)],
    )
    .expect("the leaked key signs");
    let refused = leases
        .take(&grants, 0, clock.now())
        .await
        .expect("the cache answers");
    assert_eq!(refused, Vec::new());
    assert!(
        matches!(leases.permits(Some(&repository())).await, Ok(Some(_))),
        "the agent holds the leaked key's lease"
    );
}

#[when("the agent connects while the leaked key still answers at the address the person gave")]
async fn connects_past_leaked(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let leaked = world.followed.leaked.clone().expect("a leaked copy");
    let connector = Arc::new(world.connector(world.hub()).with_hub_at(
        "hub-new.example",
        9443,
        leaked,
    ));
    let machine = world.first().clone();
    let outcome = machine
        .connecting(connector.clone())
        .connect(
            machine.agent_id,
            machine.hostname.clone(),
            machine.zone.clone(),
        )
        .await;
    world.record(outcome, connector).await;
}

#[when("the agent's sync follows the recovery")]
async fn sync_follows(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let clock = agent_clock();
    let leases = world.followed_leases(clock.clone());
    let machine = world.first().clone();
    let configs = Arc::new(InMemoryConfigStore::new());
    configs
        .save(&super::held_prunes::config())
        .await
        .expect("the configuration saves");
    // Its listings found no other machine's snapshots, so the hub grants
    // it the repository.
    let others = Arc::new(OthersSnapshots::default());
    others.listed(repository(), machine.agent_id, clock.now(), &[]);
    let connector = world.connector_to(world.hub());
    let sync = SyncWithHub::new(
        machine.connecting(connector),
        Arc::new(InMemoryOutbox::new(OutboxEpoch::from_uuid(
            Uuid::from_u128(0xf9),
        ))),
        clock.clone(),
        machine.agent_id,
        machine.hostname.clone(),
        machine.zone.clone(),
    )
    .with_leases(
        configs,
        leases.clone(),
        Arc::new(InMemoryOperationStore::default()),
        others,
        Arc::new(app::fakes::InMemoryDriveFlush::default()),
    )
    .with_running(Arc::new(app::running::RunningBackups::new()));
    let running = Running {
        clock,
        task: tokio::spawn(async move { sync.run().await }),
    };
    // Until its sync holds a lease below the leaked key's, or 40 wakes,
    // a heartbeat's worth, have passed.
    for _ in 0..40 {
        running.settle().await;
        if let Ok(Some(epoch)) = leases.permits(Some(&repository())).await
            && epoch.get() < HIGHEST_EPOCH
        {
            break;
        }
        if !running.wake().await {
            break;
        }
    }
    world.followed.sync = Some(running);
}

#[then(expr = "the agent trusts the hub's new key and recovery key, under recovery {int}")]
async fn trusts_new_key(agent: &mut Agent, number: u32) {
    let world = &agent.pairing;
    world.connected();
    let recovery = world.kept_recovery(number).await;
    let pin = world.first_pin().await;
    assert_eq!(pin.hub_key, recovery.new_hub_key);
    assert_eq!(pin.recovery_key, recovery.new_recovery_key);
    assert_eq!(pin.recovery_number, number);
    assert_eq!(world.connected().pin, pin);
}

#[then("the agent holds the hub's own generation")]
async fn holds_hubs_generation(agent: &mut Agent) {
    let world = &agent.pairing;
    world.connected();
    assert_eq!(world.first_pin().await.generation, 1);
}

#[then("the agent refuses the hub because its generation went back")]
fn refuses_lower_generation(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.connect_failure(),
        &ConnectFailure::Welcome(WelcomeRefused::GenerationLower)
    );
}

#[then("the old key is no hub key to the agent")]
async fn old_key_refused(agent: &mut Agent) {
    let world = &mut agent.pairing;
    // The hub's first keys, as a copy of its leaked key files holds them.
    let leaked = Hub::new(1).await;
    assert_eq!(leaked.keys.key(), world.hub().keys.key());
    let before = world.first_pin().await;
    assert_ne!(&before.hub_key, leaked.keys.key());
    world.only_at = None;
    let machine = world.first().clone();
    world.connect(&machine, Some(&leaked)).await;
    assert_eq!(
        world.connect_failure(),
        &ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch)
    );
    assert_eq!(world.first_pin().await, before);
}

#[then("the agent tried the address the person gave, then the address in its token")]
fn tried_given_then_token(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.tried(),
        ["hub-new.example:9443", "hub.example:9443"]
    );
}

#[then("the agent's sync took the recovered hub's lease on the repository, below that floor")]
async fn took_lower_lease(agent: &mut Agent) {
    let world = &agent.pairing;
    let leases = world.followed.leases.as_ref().expect("the agent's leases");
    let held = leases.permits(Some(&repository())).await;
    assert!(
        matches!(held, Ok(Some(epoch)) if epoch.get() < HIGHEST_EPOCH),
        "the agent holds {held:?}"
    );
    assert_eq!(world.first_pin().await.recovery_number, 1);
}

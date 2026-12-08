//! Steps for the untagged scenarios of `features/fleet/leaving_a_hub.feature`:
//! a machine pinned to one hub stops at another hub's token, and leaves its
//! hub, dropping the leases and epoch floors it took (§7.1, §7.3; §16,
//! decision 169).

use std::sync::Arc;

use app::fakes::{FakeClock, InMemoryLeaseCache};
use app::leases::MaintenanceLeases;
use app::ports::{
    AgentRegistry as _, Clock as _, Identity as _, LeaseCache as _, ReportInbox as _,
};
use app::sync::Synced;
use cucumber::{given, then, when};
use domain::maintenance::{EpochFloor, HeldLease, HeldLeases, LeaseEpoch};
use domain::{RepositoryId, Timestamp};

use super::sync_replay::first as first_side;
use super::{Agent, Hub, PairingWorld};

fn repository() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

impl PairingWorld {
    /// The first agent's maintenance leases, judged on a clock of their own.
    fn first_leases(&self) -> (MaintenanceLeases, Arc<InMemoryLeaseCache>) {
        let first = self.first();
        let leases = MaintenanceLeases::new(
            first.identity.clone(),
            first.leases.clone(),
            Arc::new(FakeClock::new(
                Timestamp::from_second(1_800_000_000).unwrap(),
            )),
        );
        (leases, first.leases.clone())
    }
}

#[given("the agent holds a lease its hub granted")]
async fn holds_a_lease(agent: &mut Agent) {
    let epoch = LeaseEpoch::new(3).unwrap();
    let held = HeldLeases::from_parts(
        [(
            repository(),
            HeldLease {
                epoch,
                ends_at: Timestamp::from_second(1_900_000_000).unwrap(),
            },
        )],
        [(
            repository(),
            EpochFloor {
                recovery_number: 0,
                generation: 1,
                epoch,
            },
        )],
        [],
    );
    let (leases, cache) = agent.pairing.first_leases();
    cache.save(&held).await.unwrap();
    assert_eq!(
        leases.permits(Some(&repository())).await,
        Ok(Some(epoch)),
        "the lease binds before the agent leaves"
    );
}

#[when("the agent pairs with another hub's token")]
async fn pairs_with_another_hub(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = Hub::new(500).await;
    world.token = Some(other.token().await);
    let first = world.first().clone();
    world.outcome = world.pair(&first, Some(&other), false).await;
    world.other_hub = Some(other);
}

#[given("the agent's outbox holds 2 reports the hub hasn't acknowledged")]
async fn holds_two_reports(agent: &mut Agent) {
    let side = first_side(agent);
    side.backup(1, true).await;
    assert_eq!(side.waiting().await, 2);
}

#[when("the agent pairs with another hub's token and the other hub approves it")]
async fn pairs_with_another_hub_approved(agent: &mut Agent) {
    pairs_with_another_hub(agent).await;
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    let other = world.other_hub.as_ref().expect("another hub");
    let id = world.first().agent_id;
    let waiting = other.registry.agent(id).await.unwrap().unwrap();
    other
        .registry
        .approve(id, waiting.key, other.clock.now())
        .await
        .unwrap()
        .unwrap();
}

#[when("the agent syncs with the other hub")]
async fn syncs_with_other(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let other = world.other_hub.as_ref().expect("another hub");
    let connector = world.connector_to(other);
    let machine = world.first.take().expect("the first agent");
    let side = first_side(agent);
    side.connector = connector;
    let outcome = side.sync(&machine).await;
    assert!(
        matches!(outcome, Ok(Synced::Replayed { .. })),
        "{outcome:?}"
    );
    agent.pairing.first = Some(machine);
}

#[then(regex = r#"^the other hub holds no report from "([^"]+)"$"#)]
async fn other_holds_none(agent: &mut Agent, hostname: String) {
    let world = &agent.pairing;
    let machine = world.first();
    assert_eq!(machine.hostname.to_string(), hostname);
    let other = world.other_hub.as_ref().expect("another hub");
    let held = other.inbox.reports(machine.agent_id).await.unwrap();
    assert!(held.is_empty(), "{held:?}");
}

#[when("the agent leaves its hub")]
async fn leaves(agent: &mut Agent) {
    let first = agent.pairing.first().clone();
    let left = first.pairing().leave().await;
    agent.pairing.left = Some(left);
}

#[given("the agent left its hub")]
async fn left(agent: &mut Agent) {
    let first = agent.pairing.first().clone();
    assert_eq!(first.pairing().leave().await, Ok(()));
}

/// What `unpair` did before #2078: it dropped the leases and pauses and
/// forgot the pin, and kept the outbox.
#[given("the agent left its hub on an earlier release, which kept the reports it hadn't sent")]
async fn left_keeping_reports(agent: &mut Agent) {
    let first = agent.pairing.first().clone();
    first.leases.save(&HeldLeases::default()).await.unwrap();
    first
        .leases
        .save_pauses(&HeldLeases::default())
        .await
        .unwrap();
    first.identity.forget_pin().await.unwrap();
    assert_eq!(first_side(agent).waiting().await, 2);
}

#[then("the agent holds no lease and no epoch floor")]
async fn holds_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(world.left, Some(Ok(())));
    let held = world.first().leases.load().await.unwrap();
    assert_eq!(held.leases().count(), 0, "{held:?}");
    assert_eq!(held.floors().count(), 0, "{held:?}");
}

#[then("the agent maintains its repositories on its own")]
async fn maintains_alone(agent: &mut Agent) {
    let (leases, _) = agent.pairing.first_leases();
    assert_eq!(leases.permits(Some(&repository())).await, Ok(None));
    assert!(!leases.prune_held(Some(&repository())).await);
}

#[then("the agent pins the other hub's key")]
async fn pins_other(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    let other = world.other_hub.as_ref().expect("another hub");
    let pin = world.first().identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.hub_key, *other.keys.key());
}

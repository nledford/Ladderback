//! Steps for `features/fleet/two_hubs_from_one_kit.feature`: a laptop that
//! sees two hubs recovered from one Recovery Kit, a forked recovery, keeps
//! the other recovery in its pin, runs nothing but checks while it keeps
//! renewing its leases, and follows neither hub when one probe finds both
//! (§7.2; §16, decisions 212, 185 and 137). Each hub is the world's hub on key
//! files the steps write: its hub key, its recovery key and the recoveries
//! it keeps, each signed by the recovery key before it.

use std::sync::Arc;

use api::MachinePairingDto;
use app::fakes::{FakeClock, FakeSigning, InMemoryIdentity, LoopbackHubConnector};
use app::leases::MaintenanceLeases;
use app::pairing::{
    ChallengeRefused, ConnectFailure, PairFromPage, PairWithHub, PairingAs, PairingState,
    Unconnected,
};
use app::ports::{AgentRegistry as _, Clock as _, Identity as _, Signing as _};
use cucumber::{given, then, when};
use domain::fleet::{
    EpochSeconds, Fingerprint, HubAddress, HubPin, HubRecoveries, PublicKey, Recovery, SeedFile,
    Signature, SigningSeed,
};
use domain::maintenance::{Grant, LeaseEpoch, NoLease, RepoGrants};
use domain::{RepositoryId, SignedDuration, Timestamp};

use super::{Agent, Hub, PairingWorld, paired_at};

/// The laptop's other address, the one the person gave it: the token's is
/// `https://hub.example:9443`.
const OTHER_HOST: &str = "hub-other.example";
const OTHER_PORT: u16 = 9443;

/// What the scenarios keep between steps.
#[derive(Default)]
pub(super) struct ForkWorld {
    /// The hub answering at the laptop's other address, while it runs.
    other: Option<Hub>,
    /// The recovery that hub was made by.
    other_recovery: Option<Recovery>,
    /// The laptop's leases, once it holds one.
    leases: Option<Arc<MaintenanceLeases>>,
    /// The laptop's clock, which its leases are judged on.
    clock: Option<Arc<FakeClock>>,
    /// How the laptop's page last read its pairing.
    shown: Option<MachinePairingDto>,
}

/// A seed no other step draws: `branch` tells the chains apart, `number`
/// the recoveries of one.
fn seed(branch: u8, number: u32) -> SigningSeed {
    let mut bytes = [branch; 32];
    bytes[..4].copy_from_slice(&number.to_le_bytes());
    SigningSeed::from_bytes(bytes)
}

fn key_of(seed: &SigningSeed) -> PublicKey {
    FakeSigning.public_key(seed).expect("a key")
}

/// The hub key and the recovery seed of the hub's own recovery `number`:
/// the seed of recovery 2 is the Recovery Kit the scenarios recover from.
fn own_hub(number: u32) -> SigningSeed {
    seed(0x31, number)
}

fn own_kit(number: u32) -> SigningSeed {
    seed(0x32, number)
}

/// The hub key and the recovery seed of the other recovery `number`.
fn other_hub(number: u32) -> SigningSeed {
    seed(0x51, number)
}

fn other_kit(number: u32) -> SigningSeed {
    seed(0x52, number)
}

/// Recovery `number`, both statements signed with `old`, handing the hub
/// to `hub`'s key and the recovery key to `next`'s.
fn recovery(number: u32, old: &SigningSeed, hub: &SigningSeed, next: &SigningSeed) -> Recovery {
    let blank = Signature::from_bytes([0; 64]).expect("a signature");
    let mut recovery = Recovery {
        number,
        made_at: EpochSeconds::from_seconds(1_800_000_000 + u64::from(number)),
        old_recovery_key: key_of(old),
        new_recovery_key: key_of(next),
        new_hub_key: key_of(hub),
        handover_signature: blank,
        rotation_signature: blank,
    };
    recovery.handover_signature = FakeSigning
        .sign(old, &recovery.handover().to_bytes())
        .expect("a signature");
    recovery.rotation_signature = FakeSigning
        .sign(old, &recovery.rotation().to_bytes())
        .expect("a signature");
    recovery
}

/// The hub's own recovery `number`, from the kit of the one before.
fn own_recovery(number: u32) -> Recovery {
    recovery(
        number,
        &own_kit(number - 1),
        &own_hub(number),
        &own_kit(number),
    )
}

/// The other recovery `number`, from the kit of recovery 2.
fn other_recovery(number: u32) -> Recovery {
    recovery(number, &own_kit(2), &other_hub(number), &other_kit(number))
}

/// The repository ID the scenarios name `name` by.
fn repository(name: &str) -> RepositoryId {
    assert_eq!(name, "photos");
    RepositoryId::parse(&"0b".repeat(32)).expect("a repository ID")
}

impl PairingWorld {
    /// A hub on the world's registry whose key files hold `hub`'s key,
    /// `kit`'s recovery key and `recoveries`.
    async fn hub_on(&self, hub: &SigningSeed, kit: &SigningSeed, recoveries: &[Recovery]) -> Hub {
        let identity = Arc::new(InMemoryIdentity::default());
        identity
            .keep_seed(SeedFile::HubKey, hub.clone())
            .await
            .expect("the hub key");
        identity
            .keep_recovery_key(key_of(kit))
            .await
            .expect("the recovery key");
        let kept = recoveries
            .iter()
            .try_fold(HubRecoveries::default(), |kept, recovery| {
                kept.with(recovery.clone(), None)
            })
            .expect("recoveries that follow each other");
        identity
            .write_recoveries(&kept)
            .await
            .expect("the recoveries");
        // Each hub draws its tokens from its own key, so no two share one.
        let drawn = key_of(hub).as_bytes().iter().fold(3_u64, |seed, byte| {
            seed.wrapping_mul(31).wrapping_add(u64::from(*byte))
        });
        let built = self.hub().restarted_drawing(identity, drawn).await;
        assert_eq!(*built.keys.key(), key_of(hub));
        built
    }

    /// The laptop pairs with the world's token and is approved.
    async fn laptop_pairs(&mut self) {
        let machine = super::Machine::new(1, "laptop");
        self.pair_and_keep(&machine).await;
        assert!(matches!(self.outcome, Some(Ok(_))), "{:?}", self.outcome);
        let hub = self.hub();
        let waiting = hub
            .registry
            .agent(machine.agent_id)
            .await
            .expect("the registry reads")
            .expect("the laptop waits");
        hub.registry
            .approve(machine.agent_id, waiting.key, hub.clock.now())
            .await
            .expect("the registry writes")
            .expect("the laptop is approved");
        self.first = Some(machine);
    }

    async fn laptop_pin(&self) -> HubPin {
        self.first()
            .identity
            .pin()
            .await
            .expect("the pin reads")
            .expect("a pin")
    }

    /// The laptop pins the recovery key of the kit of recovery 2 under that
    /// number, as a machine that followed recovery 2 does.
    async fn laptop_holds_kit(&mut self) {
        self.new_token().await;
        self.laptop_pairs().await;
        let mut pin = self.laptop_pin().await;
        pin.recovery_key = key_of(&own_kit(2));
        pin.recovery_number = 2;
        self.first().identity.write_pin(&pin).await.expect("a pin");
    }

    /// The laptop gives its pin the other address, which the person gave.
    async fn laptop_has_other_address(&self) {
        let mut pin = self.laptop_pin().await;
        let address = format!("https://{OTHER_HOST}:{OTHER_PORT}");
        pin.give_address(HubAddress::parse(&address).expect("an address"))
            .expect("room for it");
        self.first().identity.write_pin(&pin).await.expect("a pin");
    }

    /// The laptop connects: the world's hub answers at the token's
    /// address, and `other`, when given, at the other address.
    async fn laptop_connects_with(&mut self, other: Option<&Hub>) {
        let mut connector = self.connector(self.hub());
        if let Some(other) = other {
            connector = connector.with_hub_at(OTHER_HOST, OTHER_PORT, other.pairing.clone());
        }
        let connector: Arc<LoopbackHubConnector> = Arc::new(connector);
        let machine = self.first().clone();
        let outcome = machine
            .connecting(connector.clone())
            .connect(machine.agent_id, machine.hostname.clone(), None)
            .await;
        self.record(outcome, connector).await;
    }

    /// The laptop connects with the other hub answering, while it runs.
    async fn laptop_connects(&mut self) {
        let other = self.fork.other.take();
        self.laptop_connects_with(other.as_ref()).await;
        self.fork.other = other;
    }

    /// The other hub, recovered from the kit of recovery 2 as `number`,
    /// answers at the laptop's other address, and the laptop connects.
    async fn other_hub_answers(&mut self, number: u32) {
        let recovery = other_recovery(number);
        let other = self
            .hub_on(
                &other_hub(number),
                &other_kit(number),
                std::slice::from_ref(&recovery),
            )
            .await;
        self.fork.other = Some(other);
        self.fork.other_recovery = Some(recovery);
        self.laptop_has_other_address().await;
        self.laptop_connects().await;
    }

    /// The other hub, recovered from the kit of recovery 2 as `number` and
    /// then again from its own kit as `number + 1`, answers at the
    /// laptop's other address, and the laptop connects.
    async fn other_hub_answers_again(&mut self, number: u32) {
        let first = other_recovery(number);
        let again = recovery(
            number + 1,
            &other_kit(number),
            &other_hub(number + 1),
            &other_kit(number + 1),
        );
        let other = self
            .hub_on(
                &other_hub(number + 1),
                &other_kit(number + 1),
                &[first.clone(), again],
            )
            .await;
        self.fork.other = Some(other);
        self.fork.other_recovery = Some(first);
        self.laptop_has_other_address().await;
        self.laptop_connects().await;
    }

    /// One hub answers with recovery 3 at the token's address and another
    /// with recovery 9 at the other address, and the laptop connects.
    async fn both_hubs_answer(&mut self) {
        self.hub = Some(
            self.hub_on(&own_hub(3), &own_kit(3), &[own_recovery(3)])
                .await,
        );
        self.other_hub_answers(9).await;
    }

    /// The laptop pairs with a token from `answering`, the world's hub by
    /// default, and the pairing holds.
    async fn laptop_pairs_with(&mut self, answering: Option<&Hub>) {
        let hub = answering.unwrap_or_else(|| self.hub());
        self.token = Some(hub.token().await);
        let machine = self.first().clone();
        self.outcome = self.pair(&machine, answering, false).await;
        assert!(matches!(self.outcome, Some(Ok(_))), "{:?}", self.outcome);
    }

    fn fork_leases(&self) -> &MaintenanceLeases {
        self.fork
            .leases
            .as_deref()
            .expect("the laptop holds a lease")
    }

    fn fork_clock(&self) -> &FakeClock {
        self.fork.clock.as_deref().expect("the laptop's clock")
    }

    /// The two hubs the laptop's page last named, failing when it named
    /// none.
    fn fork_shown(&self) -> &api::MachineForkDto {
        let shown = self.fork.shown.as_ref().expect("the page was read");
        shown.fork.as_ref().expect("the page names two hubs")
    }
}

/// A key's fingerprint, as a page shows it.
fn fingerprint(seed: &SigningSeed) -> String {
    Fingerprint::of_key(&key_of(seed)).to_string()
}

#[given("a laptop that followed recovery 3 from the Recovery Kit of recovery 2")]
async fn followed_three(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.laptop_holds_kit().await;
    world.hub = Some(
        world
            .hub_on(&own_hub(3), &own_kit(3), &[own_recovery(3)])
            .await,
    );
    world.laptop_connects().await;
    assert_eq!(world.connected().pin.recovery_number, 3);
}

#[given("a laptop that holds the recovery key of recovery 2")]
async fn holds_kit(agent: &mut Agent) {
    agent.pairing.laptop_holds_kit().await;
}

#[given(
    "a laptop paired with a token to a hub recovered from the kit of recovery 2, and connected once"
)]
async fn paired_after_recovery(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.ensure_hub().await;
    world.hub = Some(
        world
            .hub_on(&own_hub(3), &own_kit(3), &[own_recovery(3)])
            .await,
    );
    world.new_token().await;
    world.laptop_pairs().await;
    world.laptop_connects().await;
    let pin = world.connected().pin.clone();
    assert_eq!(
        (pin.recovery_key, pin.recovery_number),
        (key_of(&own_kit(3)), 0)
    );
}

#[given(expr = "it holds the lease on the repository {string}")]
async fn holds_lease(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let clock = Arc::new(FakeClock::new(paired_at()));
    let leases = Arc::new(MaintenanceLeases::new(
        world.first().identity.clone(),
        world.first().leases.clone(),
        clock.clone(),
    ));
    leases
        .take(&grants(&name, paired_at()), 3, paired_at())
        .await
        .expect("the lease is kept");
    world.fork.leases = Some(leases);
    world.fork.clock = Some(clock);
}

/// The hub's grant of `name` at epoch 1 for 7 days from `signed_at`.
fn grants(name: &str, signed_at: Timestamp) -> RepoGrants {
    RepoGrants {
        generation: 1,
        signed_at,
        grants: vec![Grant {
            repository: repository(name),
            epoch: LeaseEpoch::new(1).expect("an epoch"),
            expires_at: signed_at
                .checked_add(SignedDuration::from_hours(7 * 24))
                .expect("a time"),
            signature: Signature::from_bytes([0; 64]).expect("a signature"),
        }],
        refused: Vec::new(),
        deferred: Vec::new(),
    }
}

#[given(
    regex = r"^another hub, recovered from the same kit as recovery (\d+), answers at the laptop's other address$"
)]
async fn other_answered(agent: &mut Agent, number: u32) {
    agent.pairing.other_hub_answers(number).await;
}

#[when(
    regex = r"^another hub, recovered from the same kit as recovery (\d+), answers at the laptop's other address$"
)]
async fn other_answers(agent: &mut Agent, number: u32) {
    agent.pairing.other_hub_answers(number).await;
}

#[given("the other hub is stopped")]
fn other_stopped(agent: &mut Agent) {
    agent.pairing.fork.other = None;
}

#[when("one hub answers with recovery 3 and another with recovery 9, both from that kit")]
async fn both_answer(agent: &mut Agent) {
    agent.pairing.both_hubs_answer().await;
}

#[given("one hub answered with recovery 3 and another with recovery 9, both from that kit")]
async fn both_answered(agent: &mut Agent) {
    agent.pairing.both_hubs_answer().await;
}

/// One hub answers with recovery 3, the other with recovery 9, both from
/// the kit of recovery 2, and `again` names the one recovered once more:
/// 4 after 3, or 10 after 9.
#[when(
    regex = r"^one hub answers with recoveries (3(?: and 4)?) and another with recoveries (9(?: and 10)?), both from that kit$"
)]
async fn both_answer_one_recovered_again(agent: &mut Agent, one: String, another: String) {
    let world = &mut agent.pairing;
    let ours = if one.ends_with('4') {
        world
            .hub_on(
                &own_hub(4),
                &own_kit(4),
                &[own_recovery(3), own_recovery(4)],
            )
            .await
    } else {
        world
            .hub_on(&own_hub(3), &own_kit(3), &[own_recovery(3)])
            .await
    };
    world.hub = Some(ours);
    if another.ends_with("10") {
        world.other_hub_answers_again(9).await;
    } else {
        world.other_hub_answers(9).await;
    }
}

#[when("its hub answers with recoveries 3 and 4")]
async fn later_recovery(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.hub = Some(
        world
            .hub_on(
                &own_hub(4),
                &own_kit(4),
                &[own_recovery(3), own_recovery(4)],
            )
            .await,
    );
    world.laptop_connects().await;
}

#[when("one address answers with recovery 3 and the other with no recovery, under the old hub key")]
async fn old_hub_ran_on(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let recovered = world
        .hub_on(&own_hub(3), &own_kit(3), &[own_recovery(3)])
        .await;
    let old = world.hub.replace(recovered).expect("the old hub");
    world.laptop_has_other_address().await;
    world.laptop_connects_with(Some(&old)).await;
}

#[when("the person gives the laptop the address of a hub recovered from another kit")]
async fn foreign_kit(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let foreign = recovery(7, &seed(0x72, 6), &seed(0x71, 7), &seed(0x72, 7));
    let other = world
        .hub_on(
            &seed(0x71, 7),
            &seed(0x72, 7),
            std::slice::from_ref(&foreign),
        )
        .await;
    let machine = world.first().clone();
    world
        .give_address(
            &machine,
            &format!("https://{OTHER_HOST}:{OTHER_PORT}"),
            Some(&other),
        )
        .await;
}

#[when("the laptop pairs again with a token from the hub it follows")]
async fn pairs_again_kept(agent: &mut Agent) {
    agent.pairing.laptop_pairs_with(None).await;
}

#[given("the laptop paired again with a token from the hub it follows")]
async fn paired_again_kept(agent: &mut Agent) {
    agent.pairing.laptop_pairs_with(None).await;
}

#[when(regex = r"^the laptop pairs with a token from the hub recovered as recovery (\d+)$")]
async fn pairs_with_recovered(agent: &mut Agent, number: u32) {
    let world = &mut agent.pairing;
    let other = world.fork.other.take();
    let answering = other
        .as_ref()
        .filter(|_| world.fork.other_recovery.as_ref().map(|other| other.number) == Some(number));
    world.laptop_pairs_with(answering).await;
    world.fork.other = other;
}

#[when(
    regex = r"^the person gives the laptop the address of another hub, recovered from the same kit as recovery (\d+)$"
)]
async fn gives_other(agent: &mut Agent, number: u32) {
    let world = &mut agent.pairing;
    let other = world
        .hub_on(
            &other_hub(number),
            &other_kit(number),
            &[other_recovery(number)],
        )
        .await;
    let machine = world.first().clone();
    world
        .give_address(
            &machine,
            &format!("https://{OTHER_HOST}:{OTHER_PORT}"),
            Some(&other),
        )
        .await;
}

#[then(
    regex = r"^the laptop says its hub came from recovery (\d+), and the other from recovery (\d+)$"
)]
fn says_numbers(agent: &mut Agent, ours: u32, theirs: u32) {
    let ConnectFailure::Forked(forked) = agent.pairing.connect_failure() else {
        panic!("a forked recovery: {:?}", agent.pairing.connect_failure());
    };
    assert_eq!((forked.number, forked.other.number), (ours, theirs));
}

/// The failure names each hub by the recovery that made it, whichever
/// hub the probe heard first.
#[then(regex = r"^the laptop names the two hubs by the hubs recoveries (\d+) and (\d+) made$")]
fn names_by_recoveries(agent: &mut Agent, ours: u32, theirs: u32) {
    let ConnectFailure::Forked(forked) = agent.pairing.connect_failure() else {
        panic!("a forked recovery: {:?}", agent.pairing.connect_failure());
    };
    let mut named = [
        (forked.number, forked.hub_key),
        (forked.other.number, forked.other.new_hub_key),
    ];
    named.sort_by_key(|(number, _)| *number);
    assert_eq!(
        named,
        [
            (ours, key_of(&own_hub(ours))),
            (theirs, key_of(&other_hub(theirs)))
        ]
    );
}

#[when("the laptop connects again")]
async fn connects_again(agent: &mut Agent) {
    agent.pairing.laptop_connects().await;
}

#[then(regex = r"^it keeps recovery (\d+) as two hubs recovered from one Recovery Kit$")]
async fn keeps_recovery(agent: &mut Agent, number: u32) {
    let pin = agent.pairing.laptop_pin().await;
    let kept = pin.fork().expect("a forked recovery kept");
    assert_eq!(kept.recovery, other_recovery(number));
}

#[when("the other hub answers again at the laptop's other address")]
async fn other_answers_again(agent: &mut Agent) {
    agent.pairing.laptop_connects().await;
}

#[then(regex = r"^it pins the hub recovered as recovery (\d+)$")]
async fn pins_recovered(agent: &mut Agent, number: u32) {
    let world = &agent.pairing;
    let hub = if number == 3 {
        own_hub(3)
    } else {
        other_hub(number)
    };
    assert_eq!(world.laptop_pin().await.hub_key, key_of(&hub));
}

#[then(expr = "it holds no lease on {string} from the hub it left")]
async fn no_lease_left(agent: &mut Agent, name: String) {
    let world = &agent.pairing;
    assert_eq!(
        world.fork_leases().permits(Some(&repository(&name))).await,
        Err(NoLease::NoneHeld)
    );
}

#[then("the laptop keeps the other recovery as two hubs recovered from one Recovery Kit")]
async fn keeps_other(agent: &mut Agent) {
    let world = &agent.pairing;
    let pin = world.laptop_pin().await;
    let kept = pin.fork().expect("a forked recovery kept");
    assert_eq!(Some(&kept.recovery), world.fork.other_recovery.as_ref());
    assert_eq!(kept.seen_at, paired_at());
}

#[then("it stays with the hub it followed")]
async fn stays(agent: &mut Agent) {
    let world = &agent.pairing;
    let connected = world.connected();
    assert_eq!(connected.pin.hub_key, key_of(&own_hub(3)));
    assert_eq!(connected.pin.recovery_number, 3);
    let pin = world.laptop_pin().await;
    assert_eq!(pin.hub_key, key_of(&own_hub(3)));
}

#[then(
    expr = "its maintenance of {string} is paused, saying two hubs were recovered from one Recovery Kit"
)]
async fn paused(agent: &mut Agent, name: String) {
    let world = &agent.pairing;
    assert_eq!(
        world.fork_leases().permits(Some(&repository(&name))).await,
        Err(NoLease::HubForked)
    );
}

#[then(expr = "it still renews its lease on {string}, for checks alone")]
async fn still_renews(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    // Its hub still takes it: the connection holds, and its grants are
    // taken past the first lease's end.
    world.laptop_connects().await;
    world.connected();
    let leases = world.fork_leases();
    let clock = world.fork_clock();
    clock.advance(SignedDuration::from_hours(6 * 24));
    let renewed_at = paired_at()
        .checked_add(SignedDuration::from_hours(6 * 24))
        .expect("a time");
    leases
        .take(&grants(&name, renewed_at), 3, renewed_at)
        .await
        .expect("the renewal is kept");
    clock.advance(SignedDuration::from_hours(2 * 24));
    let repository = repository(&name);
    assert_eq!(
        leases.permits_check(Some(&repository)).await,
        Ok(Some(LeaseEpoch::new(1).expect("an epoch")))
    );
    assert_eq!(
        leases.permits(Some(&repository)).await,
        Err(NoLease::HubForked)
    );
}

#[then("the laptop follows neither and keeps them as two hubs recovered from one Recovery Kit")]
async fn follows_neither(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        matches!(world.connect_failure(), ConnectFailure::Forked(_)),
        "{:?}",
        world.connect_failure()
    );
    let pin = world.laptop_pin().await;
    assert_eq!(
        (pin.recovery_key, pin.recovery_number),
        (key_of(&own_kit(2)), 2)
    );
    let kept = pin.fork().expect("a forked recovery kept");
    assert!(
        [own_recovery(3), other_recovery(9)].contains(&kept.recovery),
        "{kept:?}"
    );
}

#[then(expr = "hub-status says {string}")]
fn hub_status_says(agent: &mut Agent, code: String) {
    let world = &agent.pairing;
    let Unconnected::Refused(refusal) = world.connect_failure().said("https://hub.example:9443")
    else {
        panic!("said by its code: {:?}", world.connect_failure());
    };
    assert_eq!(
        serde_json::to_value(refusal.code).expect("a code"),
        serde_json::Value::String(code)
    );
}

#[then(regex = r"^the laptop follows recovery (\d+), from the recovery key of recovery (\d+)$")]
async fn follows_from(agent: &mut Agent, number: u32, from: u32) {
    let world = &agent.pairing;
    assert_eq!(world.connected().pin.recovery_number, number);
    let pin = world.laptop_pin().await;
    assert_eq!(pin.recovery_number, number);
    assert_eq!(pin.followed_from(), Some(key_of(&own_kit(from))));
}

#[then("it keeps no two hubs recovered from one Recovery Kit")]
async fn keeps_no_fork(agent: &mut Agent) {
    let pin = agent.pairing.laptop_pin().await;
    assert_eq!(pin.fork(), None);
}

#[then("the laptop refuses that hub's key")]
fn refuses_foreign(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.connect_failure(),
        &ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch)
    );
}

#[then(expr = "its maintenance of {string} is no longer paused for two hubs")]
async fn no_longer_paused(agent: &mut Agent, name: String) {
    let world = &agent.pairing;
    assert_eq!(
        world.fork_leases().permits(Some(&repository(&name))).await,
        Ok(Some(LeaseEpoch::new(1).expect("an epoch")))
    );
}

#[given("its own hub stops answering")]
async fn own_hub_stops(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.only_at = Some(("hub-gone.example", 9443));
    world.laptop_connects().await;
    world.connect_failure();
}

#[when("the person opens the laptop's pairing")]
async fn opens_pairing(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.first().clone();
    let connector = Arc::new(LoopbackHubConnector::unanswered());
    let page = PairFromPage::new(
        PairWithHub::new(machine.pairing(), connector),
        PairingAs {
            agent_id: Box::new(move || Ok(machine.agent_id)),
            hostname: Box::new(|| "laptop".to_owned()),
            zone: None,
        },
        Arc::new(|| {}),
    );
    let state = PairingState::new(world.first().identity.clone()).with_page(Arc::new(page));
    world.fork.shown = state.machine().await.expect("the pin reads");
}

#[then(
    regex = r"^it says two hubs were recovered from one Recovery Kit: the hub it follows, under recovery (\d+), and the other, under recovery (\d+)$"
)]
fn says_both(agent: &mut Agent, ours: u32, theirs: u32) {
    let shown = agent.pairing.fork_shown();
    assert_eq!(
        (
            shown.hub.as_str(),
            shown.number,
            shown.other.as_str(),
            shown.other_number,
            shown.follows_neither
        ),
        (
            fingerprint(&own_hub(ours)).as_str(),
            ours,
            fingerprint(&other_hub(theirs)).as_str(),
            theirs,
            false
        )
    );
}

#[then("it says when the laptop first saw them")]
fn says_when(agent: &mut Agent) {
    assert_eq!(agent.pairing.fork_shown().seen_at, paired_at().to_string());
}

#[then(
    regex = r"^it says two hubs were recovered from one Recovery Kit, under recoveries (\d+) and (\d+), and that the laptop follows neither$"
)]
fn says_neither(agent: &mut Agent, first: u32, second: u32) {
    let shown = agent.pairing.fork_shown();
    assert!(shown.follows_neither, "{shown:?}");
    let mut named = [
        (shown.hub.clone(), shown.number),
        (shown.other.clone(), shown.other_number),
    ];
    named.sort();
    let mut expected = [
        (fingerprint(&own_hub(first)), first),
        (fingerprint(&other_hub(second)), second),
    ];
    expected.sort();
    assert_eq!(named, expected);
}

#[then("it says two hubs were recovered from one Recovery Kit")]
fn says_forked(agent: &mut Agent) {
    agent.pairing.fork_shown();
}

#[then("it says nothing of two hubs recovered from one Recovery Kit")]
fn says_no_fork(agent: &mut Agent) {
    let shown = agent
        .pairing
        .fork
        .shown
        .as_ref()
        .expect("the page was read");
    assert!(shown.hub.is_some(), "{shown:?}");
    assert_eq!(shown.fork, None);
}

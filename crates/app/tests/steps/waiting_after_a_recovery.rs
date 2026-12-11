//! Steps for `features/fleet/waiting_after_a_recovery.feature`: a hub
//! rebuilt onto an empty data folder from its Recovery Kit, its recovery
//! hold running, takes a machine that follows the recovery and that it
//! doesn't know in to wait for approval under its own machine ID and key
//! (§16, decisions 185 and 203). The dead hub is the world's hub before the
//! rebuild; the rebuilt one serves its recovered key files on an empty
//! registry, its owners reading the hold at its start as the daemon's do.

use std::sync::Arc;

use app::fakes::{
    FakeSigning, FakeThisMachine, InMemoryAgentRegistry, InMemoryDriveFlush,
    InMemoryOwnershipRegistry, InMemoryReportInbox, LoopbackHubConnector, SeededRandom,
};
use app::ownership::RepositoryOwners;
use app::pairing::{AfterLeaving, ConnectFailure, Connected, HubPairing, HubRecovery, Unconnected};
use app::ports::{AgentRegistry as _, Clock as _, Identity as _, IdentityError, Signing as _};
use app::recovery_hold::{CountedHold, HoldStanding};
use cucumber::{given, then, when};
use domain::access::Client;
use domain::fleet::{
    Approval, BindingKind, HOLD, IntakeFlags, IntakeFrom, IntakeRequest, KeyFile, Leaving,
    MachineIdentifier, OsUserName, PENDING_LIFE, PairRequest, PublicKey, RecoveryHold, SeedFile,
    SigningSeed, intake_flags,
};
use domain::maintenance::{OldHubGone, ReportedHold};
use domain::{AgentId, SignedDuration, Timestamp, Uuid};

use super::{Agent, Hub, HubOwners, Machine, PairingWorld, paired_at};

/// What the scenarios keep between steps.
#[derive(Default)]
pub(super) struct IntakeWorld {
    /// The machines other than the laptop, by name, as they connect.
    others: Vec<Machine>,
    /// How the last connection to the rebuilt hub ended.
    last: Option<Result<Connected, ConnectFailure>>,
    /// When the laptop began waiting.
    entered: Option<Timestamp>,
    /// The laptop's connection whose `Hello` is held, and its connector.
    held: Option<(Arc<LoopbackHubConnector>, Connecting)>,
}

/// A connection running on a task of its own.
type Connecting = tokio::task::JoinHandle<Result<Connected, ConnectFailure>>;

/// The seed of the agent key of machine `n`, other than the laptop.
fn seed_of(n: u64) -> SigningSeed {
    let byte = u8::try_from(0x60 + n).expect("a machine number under 160");
    SigningSeed::from_bytes([byte; 32])
}

fn key_of(seed: &SigningSeed) -> PublicKey {
    FakeSigning.public_key(seed).expect("a key")
}

/// One IPv4 address, numbered.
fn address(n: u32) -> IntakeFrom {
    IntakeFrom::Client(Client::V4(n))
}

/// Recovers `hub` with the recovery seed it keeps, as `ladderback
/// hub-recover` does while it is stopped.
async fn recover(hub: &Hub) {
    let seed = hub
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the hub's recovery seed");
    HubRecovery::new(
        hub.identity.clone(),
        Arc::new(FakeSigning),
        hub.clock.clone(),
        hub.kit_views.clone(),
        Arc::new(SeededRandom::new(55)),
        Arc::new(FakeThisMachine::new(Some("hub")).with_recorded("hub")),
    )
    .recover(seed, OsUserName::parse("nick").unwrap())
    .await
    .expect("the recovery");
}

/// `hub`'s key files served on `registry`, its owners reading the
/// recovery hold at its start.
async fn serve(hub: &Hub, registry: Arc<InMemoryAgentRegistry>) -> Hub {
    let counted = CountedHold::read(hub.identity.clone(), hub.clock.clone()).await;
    let ownership = Arc::new(InMemoryOwnershipRegistry::new().with_agents(registry.clone()));
    let use_case = Arc::new(
        RepositoryOwners::new(
            registry.clone(),
            ownership.clone(),
            hub.clock.clone(),
            Arc::new(InMemoryDriveFlush::default()),
        )
        .with_hold(Arc::new(counted)),
    );
    use_case.open().await.expect("the owners open");
    let inbox = Arc::new(InMemoryReportInbox::default());
    let pairing = Arc::new(
        HubPairing::new(
            registry.clone(),
            hub.identity.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(41)),
            hub.clock.clone(),
            "0.5.0-hub".to_owned(),
        )
        .with_inbox(inbox.clone())
        .with_events(hub.events.clone())
        .with_kit_views(hub.kit_views.clone())
        .with_owners(use_case.clone()),
    );
    let keys = pairing.keys().await.expect("the hub's keys");
    Hub {
        registry,
        identity: hub.identity.clone(),
        clock: hub.clock.clone(),
        pairing,
        keys,
        inbox,
        events: hub.events.clone(),
        heard: hub.heard.clone(),
        kit_views: hub.kit_views.clone(),
        owners: Some(HubOwners {
            use_case,
            registry: ownership,
        }),
    }
}

impl PairingWorld {
    /// The laptop pairs with the world's hub and is approved there.
    async fn laptop_paired_and_approved(&mut self) {
        self.new_token().await;
        let laptop = Machine::new(1, "laptop");
        self.pair_and_keep(&laptop).await;
        assert!(matches!(self.outcome, Some(Ok(_))), "{:?}", self.outcome);
        let hub = self.hub();
        let key = hub
            .registry
            .agent(laptop.agent_id)
            .await
            .unwrap()
            .expect("the laptop paired")
            .key;
        hub.registry
            .approve(laptop.agent_id, key, hub.clock.now())
            .await
            .unwrap()
            .expect("the laptop is approved");
        self.first = Some(laptop);
    }

    /// The rebuilt hub's standing hold, which the scenario's start set.
    fn recovery_hold(&self) -> HoldStanding {
        self.hub().pairing.hold()
    }

    /// A machine numbered `n` named `name` that holds the laptop's pin, the
    /// dead hub's, and an agent key of its own: one that will follow the
    /// recovery handover.
    async fn following(&self, n: u64, name: &str) -> Machine {
        let machine = Machine::new(n, name);
        let pin = self
            .first()
            .identity
            .pin()
            .await
            .unwrap()
            .expect("the laptop's pin");
        machine.identity.write_pin(&pin).await.unwrap();
        machine
            .identity
            .keep_seed(SeedFile::AgentKey, seed_of(n))
            .await
            .unwrap();
        machine
    }

    /// `machine`'s agent key.
    async fn key_held(machine: &Machine) -> PublicKey {
        let seed = machine
            .identity
            .seed(SeedFile::AgentKey)
            .await
            .unwrap()
            .expect("an agent key");
        key_of(&seed)
    }

    /// `machine` connects to the rebuilt hub from `from`, when given.
    async fn connect_from(&mut self, machine: &Machine, from: Option<IntakeFrom>) {
        let mut connector = LoopbackHubConnector::to(self.hub().pairing.clone());
        if let Some(from) = from {
            connector = connector.from_address(from);
        }
        let outcome = machine
            .connecting(Arc::new(connector))
            .connect(
                machine.agent_id,
                machine.hostname.clone(),
                machine.zone.clone(),
            )
            .await;
        self.intake.last = Some(outcome);
    }

    /// The laptop connects and waits, as from the address numbered 1.
    async fn laptop_waits(&mut self) {
        let laptop = self.first().clone();
        let at = self.hub().clock.now();
        self.connect_from(&laptop, Some(address(1))).await;
        self.told_waiting();
        self.intake.entered = Some(at);
    }

    fn last(&self) -> &Result<Connected, ConnectFailure> {
        self.intake.last.as_ref().expect("a connection")
    }

    fn told_waiting(&self) {
        match self.last() {
            Ok(connected) => assert_eq!(connected.approval, Approval::Pending),
            Err(failure) => panic!("the machine didn't connect: {failure:?}"),
        }
    }

    /// What the machine says of its last failed connection: its code's
    /// wire name.
    fn said_code(&self) -> String {
        let Err(failure) = self.last() else {
            panic!("the connection didn't fail: {:?}", self.last());
        };
        match failure.said("https://hub.example:9443") {
            Unconnected::Refused(refusal) => serde_json::to_value(refusal.code)
                .unwrap()
                .as_str()
                .expect("a code")
                .to_owned(),
            other => panic!("not said by a code: {other:?}"),
        }
    }

    /// The machines the rebuilt hub holds waiting, by machine ID and key.
    async fn waiting(&self) -> Vec<(AgentId, PublicKey)> {
        let hub = self.hub();
        let read = hub.registry.intake(hub.clock.now()).await.unwrap();
        assert_eq!(read.unreadable, 0);
        read.entries
            .iter()
            .map(|entry| (entry.agent_id, entry.key))
            .collect()
    }

    fn other(&self, name: &str) -> &Machine {
        self.intake
            .others
            .iter()
            .rev()
            .find(|machine| machine.hostname.as_str() == name)
            .unwrap_or_else(|| panic!("no machine named {name}"))
    }

    /// The laptop's machine ID and key, approved on the rebuilt hub
    /// without a token and then removed there, so its tombstone holds them.
    async fn laptop_removed(&mut self) {
        let laptop = self.first().clone();
        let key = Self::key_held(&laptop).await;
        let hub = self.hub();
        let now = hub.clock.now();
        hub.registry.hold(domain::fleet::AgentRecord {
            agent_id: laptop.agent_id,
            key,
            hostname: laptop.hostname.clone(),
            status: domain::fleet::AgentStatus::Approved { at: now },
            counter: 1,
            last_seen: now,
            zone: None,
            version: None,
        });
        hub.registry
            .remove(laptop.agent_id, key, Leaving::Removed, now)
            .await
            .unwrap()
            .expect("the laptop is removed");
    }

    /// The rebuilt hub's registry pairs `laptop` under `key` with a token
    /// of its own, for the token's binding kind, as a pairing on another
    /// connection would: the laptop's key files still pin the dead hub.
    async fn laptop_paired_on_rebuilt(&self, laptop: &Machine, key: PublicKey) {
        let hub = self.hub();
        let token = hub.token().await;
        let paired = hub
            .registry
            .pair(
                &PairRequest {
                    pairing_key: key_of(token.pairing_seed()),
                    agent_id: laptop.agent_id,
                    agent_key: key,
                    hostname: laptop.hostname.clone(),
                    zone: None,
                    counter: 1,
                    kind: BindingKind::TlsExporter,
                    hub_key: *hub.keys.key(),
                },
                hub.clock.now(),
            )
            .await
            .unwrap();
        assert!(paired.is_ok(), "{paired:?}");
    }

    /// `machine` pairs with a new token of the rebuilt hub, and the pairing
    /// holds.
    async fn pairs_with_token(&mut self, machine: &Machine) {
        self.token = Some(self.hub().token().await);
        let outcome = self.pair(machine, None, false).await;
        assert!(matches!(outcome, Some(Ok(_))), "{outcome:?}");
    }
}

#[given("a hub recovered onto an empty data folder from its Recovery Kit an hour ago")]
async fn rebuilt_from_kit(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.laptop_paired_and_approved().await;
    let dead = world.hub.take().expect("the dead hub");
    recover(&dead).await;
    dead.identity
        .write_recovery_hold(&RecoveryHold::new(
            dead.clock.now() - SignedDuration::from_hours(1),
        ))
        .await
        .unwrap();
    let rebuilt = serve(&dead, Arc::new(InMemoryAgentRegistry::new())).await;
    world.hub = Some(rebuilt);
    assert!(
        matches!(world.recovery_hold(), HoldStanding::Running { .. }),
        "{:?}",
        world.recovery_hold()
    );
}

#[given("a hub recovered with its recovery seed from its own data folder instead")]
async fn recovered_in_place(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.hub = Some(Hub::new(5).await);
    world.laptop_paired_and_approved().await;
    let hub = world.hub.take().expect("the hub");
    recover(&hub).await;
    let served = serve(&hub, hub.registry.clone()).await;
    world.hub = Some(served);
    assert_eq!(world.recovery_hold(), HoldStanding::None);
}

#[given("the rebuilt hub's recovery hold file can't be read")]
async fn hold_unreadable(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let hub = world.hub.take().expect("the hub");
    hub.identity.refuse_hold(Some(IdentityError::Damaged {
        file: KeyFile::HubRecoveryHold,
    }));
    let served = serve(&hub, Arc::new(InMemoryAgentRegistry::new())).await;
    world.hub = Some(served);
    assert_eq!(world.recovery_hold(), HoldStanding::Unreadable);
}

#[given("the recovery hold has run")]
fn hold_has_run(agent: &mut Agent) {
    let world = &agent.pairing;
    world.hub().clock.advance(HOLD);
    assert_eq!(world.recovery_hold(), HoldStanding::None);
}

#[given("a laptop that followed the recovery handover")]
async fn laptop_followed(agent: &mut Agent) {
    let world = &agent.pairing;
    let pin = world
        .first()
        .identity
        .pin()
        .await
        .unwrap()
        .expect("the laptop's pin");
    assert_ne!(
        pin.hub_key,
        *world.hub().keys.key(),
        "the laptop pins the dead hub"
    );
}

#[given("the laptop waits after the recovery")]
async fn laptop_waits(agent: &mut Agent) {
    agent.pairing.laptop_waits().await;
}

#[given(expr = "the laptop waits after the recovery under the name {string}")]
async fn laptop_waits_named(agent: &mut Agent, name: String) {
    assert_eq!(agent.pairing.first().hostname.as_str(), name);
    agent.pairing.laptop_waits().await;
}

#[given("the laptop began waiting after the recovery 7 days ago")]
async fn laptop_began_waiting(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first().clone();
    let key = PairingWorld::key_held(&laptop).await;
    let hub = world.hub();
    let taken = hub
        .registry
        .take_intake(
            &IntakeRequest {
                agent_id: laptop.agent_id,
                key,
                hostname: laptop.hostname.clone(),
                kind: BindingKind::TlsExporter,
                from: address(1),
                counter: 1,
                machine: None,
            },
            hub.clock.now() - PENDING_LIFE,
        )
        .await
        .unwrap()
        .decided;
    assert!(taken.is_ok(), "{taken:?}");
}

#[given(expr = "a stranger that followed the recovery handover naming itself {string}")]
async fn stranger_named(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let stranger = world.following(2, &name).await;
    world.intake.others.push(stranger);
}

#[given(
    "a stranger that followed the recovery handover under the laptop's machine ID with a key of its own"
)]
async fn stranger_under_laptops_id(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let mut stranger = world.following(2, "stranger").await;
    stranger.agent_id = world.first().agent_id;
    world.intake.others.push(stranger);
}

#[given(expr = "{int} machines wait after the recovery, the first since 7 days ago less a minute")]
async fn machines_wait_first_lapsing(agent: &mut Agent, count: u32) {
    let world = &mut agent.pairing;
    let hub = world.hub();
    let now = hub.clock.now();
    for n in 0..count {
        let entered = if n == 0 {
            now - PENDING_LIFE + SignedDuration::from_mins(1)
        } else {
            now
        };
        let taken = hub
            .registry
            .take_intake(
                &IntakeRequest {
                    agent_id: AgentId::from_uuid(Uuid::from_u128(0x100 + u128::from(n))),
                    key: key_of(&seed_of(100 + u64::from(n))),
                    hostname: domain::fleet::Hostname::parse(&format!("machine-{n}")).unwrap(),
                    kind: BindingKind::TlsExporter,
                    from: address(100 + n),
                    counter: 1,
                    machine: None,
                },
                entered,
            )
            .await
            .unwrap()
            .decided;
        assert!(taken.is_ok(), "{taken:?}");
    }
}

#[given(expr = "{int} machines from one address wait after the recovery")]
async fn machines_from_one_address(agent: &mut Agent, count: u64) {
    let world = &mut agent.pairing;
    for n in 0..count {
        let machine = world.following(10 + n, &format!("machine-{n}")).await;
        world.connect_from(&machine, Some(address(7))).await;
        world.told_waiting();
    }
}

#[given(expr = "{int} machines wait after the recovery that connected through the proxy")]
async fn machines_through_the_proxy(agent: &mut Agent, count: u64) {
    let world = &mut agent.pairing;
    for n in 0..count {
        let machine = world.following(10 + n, &format!("machine-{n}")).await;
        world
            .connect_from(&machine, Some(IntakeFrom::Proxied))
            .await;
        world.told_waiting();
    }
}

#[given("the laptop was approved and then removed on the rebuilt hub")]
async fn laptop_removed(agent: &mut Agent) {
    agent.pairing.laptop_removed().await;
}

#[given("the laptop's Hello to the rebuilt hub is held after its proof was taken for the intake")]
async fn hello_held(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let connector = Arc::new(LoopbackHubConnector::to(world.hub().pairing.clone()));
    connector.hold_hellos();
    let laptop = world.first().clone();
    let connecting = laptop.connecting(connector.clone());
    let task = tokio::spawn(async move {
        connecting
            .connect(laptop.agent_id, laptop.hostname.clone(), None)
            .await
    });
    connector.hello_held().await;
    world.intake.held = Some((connector, task));
}

#[given("an approved NAS on the rebuilt hub")]
async fn approved_nas(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let nas = Machine::new(20, "nas");
    world.pairs_with_token(&nas).await;
    let key = PairingWorld::key_held(&nas).await;
    let hub = world.hub();
    hub.registry
        .approve(nas.agent_id, key, hub.clock.now())
        .await
        .unwrap()
        .expect("the NAS is approved");
    world.intake.others.push(nas);
}

#[given("a waiting machine whose stored entry can't be read, which began waiting 8 days ago")]
fn unreadable_entry(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    hub.registry
        .plant_unreadable_intake(hub.clock.now() - SignedDuration::from_hours(8 * 24));
}

#[given("the laptop is approved on the rebuilt hub")]
async fn laptop_approved_on_rebuilt(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    let key = PairingWorld::key_held(&laptop).await;
    world.laptop_paired_on_rebuilt(&laptop, key).await;
    let hub = world.hub();
    hub.registry
        .approve(laptop.agent_id, key, hub.clock.now())
        .await
        .unwrap()
        .expect("the laptop is approved");
}

#[when("the laptop connects to the rebuilt hub")]
async fn laptop_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    world.connect_from(&laptop, None).await;
}

#[when(
    "the laptop connects to the rebuilt hub, its Hello saying it is held after leaving another hub and that hub is gone"
)]
async fn laptop_says_it_left(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    let connector = Arc::new(LoopbackHubConnector::to(world.hub().pairing.clone()));
    let leaving = AfterLeaving {
        old_hub_gone: OldHubGone::heard(
            Some(key_of(&SigningSeed::from_bytes([0x77; 32]))),
            paired_at(),
            Some(paired_at() + SignedDuration::from_hours(1)),
            paired_at(),
        ),
        held: ReportedHold::heard(3_600, None),
    };
    assert!(leaving.old_hub_gone.is_some() && leaving.held.is_some());
    let outcome = laptop
        .connecting(connector)
        .connect_stating(
            laptop.agent_id,
            laptop.hostname.clone(),
            None,
            None,
            None,
            leaving,
        )
        .await
        .map(|(connected, _channel)| connected);
    world.intake.last = Some(outcome);
}

#[when(
    expr = "a minute passes and the laptop connects to the rebuilt hub again naming itself {string}"
)]
async fn laptop_renamed(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    world.hub().clock.advance(SignedDuration::from_mins(1));
    let mut laptop = world.first().clone();
    laptop.hostname = domain::fleet::Hostname::parse(&name).unwrap();
    world.connect_from(&laptop, Some(address(1))).await;
    world.told_waiting();
}

#[when("the laptop and the stranger connect to the rebuilt hub")]
async fn laptop_and_stranger(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    world.connect_from(&laptop, Some(address(1))).await;
    world.told_waiting();
    let stranger = world.intake.others.last().expect("the stranger").clone();
    world.connect_from(&stranger, Some(address(2))).await;
    world.told_waiting();
}

#[when("a copy of the laptop's data folder on another computer connects to the rebuilt hub")]
async fn copy_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let mut copy = world.first().clone();
    copy.identifier = MachineIdentifier::parse(&"ff".repeat(16)).ok();
    assert_ne!(copy.identifier, world.first().identifier);
    world.connect_from(&copy, Some(address(9))).await;
}

#[when("a 21st machine connects to the rebuilt hub")]
async fn twenty_first(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.following(30, "late").await;
    world.connect_from(&machine, Some(address(30))).await;
    world.intake.others.push(machine);
}

#[when("a minute passes and the 21st machine connects to the rebuilt hub again")]
async fn twenty_first_again(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.hub().clock.advance(SignedDuration::from_mins(1));
    let machine = world.other("late").clone();
    world.connect_from(&machine, Some(address(30))).await;
}

#[when("a fifth machine from that address connects to the rebuilt hub")]
async fn fifth_from_address(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.following(20, "fifth").await;
    world.connect_from(&machine, Some(address(7))).await;
}

#[when("a fifth machine connects to the rebuilt hub through the proxy")]
async fn fifth_through_proxy(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.following(20, "fifth").await;
    world
        .connect_from(&machine, Some(IntakeFrom::Proxied))
        .await;
}

#[when("a NAS that followed the recovery handover connects to the rebuilt hub")]
async fn nas_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let nas = world.following(21, "nas").await;
    world.connect_from(&nas, Some(address(21))).await;
    world.intake.others.push(nas);
}

#[when("a machine with the laptop's key and a new machine ID connects to the rebuilt hub")]
async fn laptops_key_new_id(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let mut renamed = world.first().clone();
    renamed.agent_id = AgentId::from_uuid(Uuid::from_u128(0x7e57));
    world.connect_from(&renamed, Some(address(1))).await;
}

#[when("the laptop pairs with a token on another connection and a person rejects it")]
async fn paired_and_rejected(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    let key = PairingWorld::key_held(&laptop).await;
    world.laptop_paired_on_rebuilt(&laptop, key).await;
    let hub = world.hub();
    let now = hub.clock.now();
    hub.registry
        .remove(laptop.agent_id, key, Leaving::Rejected, now)
        .await
        .unwrap()
        .expect("the laptop is rejected");
}

#[when("the laptop's Hello reaches the rebuilt hub")]
async fn hello_reaches(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let (connector, task) = world.intake.held.take().expect("a held Hello");
    connector.release_hellos();
    world.intake.last = Some(task.await.expect("the connection ran"));
}

#[when("the NAS connects to the rebuilt hub")]
async fn approved_nas_connects(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let nas = world.other("nas").clone();
    world.connect_from(&nas, None).await;
}

#[then(
    "the rebuilt hub holds the laptop waiting for approval under its machine ID and key, and made no pairing token"
)]
async fn laptop_held_waiting(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first();
    let key = PairingWorld::key_held(laptop).await;
    assert_eq!(world.waiting().await, [(laptop.agent_id, key)]);
    let hub = world.hub();
    let now = hub.clock.now();
    let read = hub.registry.intake(now).await.unwrap();
    let entry = read.entries.first().expect("the laptop waits");
    assert_eq!(entry.hostname, laptop.hostname);
    assert_eq!(entry.kind, BindingKind::TlsExporter);
    assert_eq!(hub.registry.agents().await.unwrap(), []);
    assert_eq!(hub.registry.unused_tokens(now).await.unwrap(), []);
}

#[then("the laptop is told it waits for approval on the rebuilt hub")]
fn laptop_told_waiting(agent: &mut Agent) {
    agent.pairing.told_waiting();
}

#[then("the rebuilt hub keeps neither the hold nor the statement")]
async fn keeps_neither(agent: &mut Agent) {
    let world = &agent.pairing;
    let hub = world.hub();
    assert_eq!(
        hub.pairing
            .held_after_leaving(world.first().agent_id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(hub.registry.old_hubs_gone().await.unwrap(), []);
}

#[then(
    expr = "the rebuilt hub holds one laptop waiting, named {string}, waiting since it first connected"
)]
async fn one_laptop_named(agent: &mut Agent, name: String) {
    let world = &agent.pairing;
    let hub = world.hub();
    let read = hub.registry.intake(hub.clock.now()).await.unwrap();
    let [entry] = read.entries.as_slice() else {
        panic!("one machine waits: {read:?}");
    };
    assert_eq!(entry.agent_id, world.first().agent_id);
    assert_eq!(entry.hostname.as_str(), name);
    assert_eq!(Some(entry.entered_at), world.intake.entered);
    assert!(entry.last_seen > entry.entered_at);
}

/// The flags of the machines waiting, in the order they began waiting.
async fn flags(world: &PairingWorld) -> Vec<IntakeFlags> {
    let hub = world.hub();
    let read = hub.registry.intake(hub.clock.now()).await.unwrap();
    assert_eq!(read.entries.len(), 2, "{read:?}");
    let registered = hub.registry.agents().await.unwrap();
    intake_flags(&read.entries, &registered)
}

#[then("both wait, each flagged as sharing its name")]
async fn both_share_name(agent: &mut Agent) {
    let shared = IntakeFlags {
        shares_name: true,
        shares_id: false,
    };
    assert_eq!(flags(&agent.pairing).await, [shared, shared]);
}

#[then("both wait, each flagged as sharing its machine ID")]
async fn both_share_id(agent: &mut Agent) {
    let shared = IntakeFlags {
        shares_name: false,
        shares_id: true,
    };
    assert_eq!(flags(&agent.pairing).await, [shared, shared]);
}

#[then("the copy is refused as another computer under the laptop's machine ID")]
fn copy_refused(agent: &mut Agent) {
    assert_eq!(agent.pairing.said_code(), "identity-conflict");
}

#[then("the rebuilt hub holds only the laptop waiting")]
async fn only_laptop(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first();
    let key = PairingWorld::key_held(laptop).await;
    assert_eq!(world.waiting().await, [(laptop.agent_id, key)]);
}

#[then("the rebuilt hub holds only the NAS waiting")]
async fn only_nas(agent: &mut Agent) {
    let world = &agent.pairing;
    world.told_waiting();
    let nas = world.other("nas");
    let key = PairingWorld::key_held(nas).await;
    assert_eq!(world.waiting().await, [(nas.agent_id, key)]);
}

#[then("it is refused because the rebuilt hub's list is full, and is not told to pair again")]
fn refused_full(agent: &mut Agent) {
    assert_eq!(agent.pairing.said_code(), "waiting-list-full");
}

#[then("the 21st machine waits")]
async fn twenty_first_waits(agent: &mut Agent) {
    let world = &agent.pairing;
    world.told_waiting();
    let late = world.other("late");
    let key = PairingWorld::key_held(late).await;
    let waiting = world.waiting().await;
    assert_eq!(waiting.len(), 20, "the first lapsed: {waiting:?}");
    assert!(waiting.contains(&(late.agent_id, key)));
}

#[then("a machine from another address waits once it connects")]
async fn another_address_waits(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let machine = world.following(25, "elsewhere").await;
    world.connect_from(&machine, Some(address(8))).await;
    world.told_waiting();
    assert_eq!(world.waiting().await.len(), 5);
}

#[then("it is refused proof-refused, and is told to pair again with a token")]
fn refused_proof(agent: &mut Agent) {
    assert_eq!(agent.pairing.said_code(), "proof-refused");
}

#[then("it is told it was removed")]
fn told_removed(agent: &mut Agent) {
    assert_eq!(agent.pairing.said_code(), "machine-removed");
}

#[then("no machine waits on the rebuilt hub")]
async fn none_waits(agent: &mut Agent) {
    assert_eq!(agent.pairing.waiting().await, []);
}

#[then("the NAS is told the rebuilt hub approved it")]
fn nas_approved(agent: &mut Agent) {
    match agent.pairing.last() {
        Ok(connected) => assert_eq!(connected.approval, Approval::Approved),
        Err(failure) => panic!("the NAS didn't connect: {failure:?}"),
    }
}

#[then("a token pairing on the rebuilt hub still pairs")]
async fn token_still_pairs(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let desktop = Machine::new(22, "desktop");
    world.pairs_with_token(&desktop).await;
    let hub = world.hub();
    assert!(
        hub.registry
            .agent(desktop.agent_id)
            .await
            .unwrap()
            .is_some()
    );
}

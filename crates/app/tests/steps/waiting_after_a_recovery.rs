//! Steps for `features/fleet/waiting_after_a_recovery.feature`: a hub
//! rebuilt onto an empty data folder from its Recovery Kit, its recovery
//! hold running, takes a machine that follows the recovery and that it
//! doesn't know in to wait for approval under its own machine ID and key
//! (§16, decisions 185 and 203). The dead hub is the world's hub before the
//! rebuild; the rebuilt one serves its recovered key files on an empty
//! registry, its owners reading the hold at its start as the daemon's do.

use std::cell::RefCell;
use std::sync::Arc;

use api::UiEvent;
use app::access::Access;
use app::fakes::{
    FakeSigning, FakeThisMachine, InMemoryAdminPassword, InMemoryAgentRegistry,
    InMemoryApiTokenStore, InMemoryDriveFlush, InMemoryOwnershipRegistry, InMemoryReportInbox,
    InMemorySessionStore, LoopbackHubConnector, SeededRandom,
};
use app::ownership::{Reported, RepositoryOwners};
use app::pairing::{
    AfterLeaving, ApprovalAsk, ApprovalsAsk, ConnectFailure, Connected, HubPairing, HubRecovery,
    NamedForApproval, RemovalAsk, TokenAskRefused, Unconnected,
};
use app::ports::ClaimDecision;
use app::ports::{AgentRegistry as _, Clock as _, Identity as _, IdentityError, Signing as _};
use app::recovery_hold::{CountedHold, HoldStanding};
use cucumber::{given, then, when};
use domain::access::Client;
use domain::access::step_up::StepUpConfirmation;
use domain::fleet::{
    AgentRecord, AgentStatus, Approval, ApprovalRefused, ApprovalSelection, ApprovalsRefused,
    BindingKind, Fingerprint, HOLD, Hostname, IntakeFlags, IntakeFrom, IntakeRequest, KeyFile,
    Leaving, ListedAgent, MachineIdentifier, OsUserName, PENDING_LIFE, PairRequest, PublicKey,
    RecoveryHold, Removal, SeedFile, SigningSeed,
};
use domain::maintenance::{
    ClaimOutcome, ClaimRefused, OldHubGone, ReportedHold, RepositoryReport, RepositoryReports,
};
use domain::planning::Maintenance;
use domain::{AgentId, RepositoryId, SignedDuration, Timestamp, Uuid};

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
    /// What the rebuilt hub answered the last approval a person asked for.
    approved: Option<Result<Result<AgentRecord, ApprovalRefused>, TokenAskRefused>>,
    /// What the rebuilt hub decided of the laptop's last report.
    reported: Option<Reported>,
    /// The machine the rebuilt hub's terminal found under a name.
    named: Option<NamedForApproval>,
    /// What the rebuilt hub answered the last list a person approved.
    approved_list: Option<ListAnswer>,
    /// What the rebuilt hub logged while it decided that list.
    logged: Vec<String>,
}

/// The rebuilt hub's answer to a list a person approved.
type ListAnswer = Result<Result<Vec<AgentRecord>, ApprovalsRefused>, TokenAskRefused>;

/// The admin password of the rebuilt hub, which a person's step-up gives.
const PASSWORD: &str = "demo-admin-pass";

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
    let access = Arc::new(Access::new(
        Arc::new(InMemoryAdminPassword::with(PASSWORD)),
        Arc::new(SeededRandom::new(3)),
        hub.clock.clone(),
        Arc::new(InMemoryApiTokenStore::new()),
        Arc::new(InMemorySessionStore::new()),
    ));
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
        .with_owners(use_case.clone())
        .with_access(access),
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
    /// dead hub's, kept under its own name, and an agent key of its own:
    /// one that will follow the recovery handover.
    async fn following(&self, n: u64, name: &str) -> Machine {
        let machine = Machine::new(n, name);
        let mut pin = self
            .first()
            .identity
            .pin()
            .await
            .unwrap()
            .expect("the laptop's pin");
        pin.pair_as(machine.hostname.clone()).unwrap();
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

/// The flags the rebuilt hub's page shows on the machines waiting after the
/// recovery, in the order they began waiting.
async fn flags(world: &PairingWorld) -> Vec<IntakeFlags> {
    let listed = world.listed().await;
    let flags: Vec<IntakeFlags> = listed
        .iter()
        .filter_map(|agent| agent.intake.clone())
        .collect();
    assert_eq!(flags.len(), 2, "{listed:?}");
    flags
}

#[then("both wait, each flagged as sharing its name")]
async fn both_share_name(agent: &mut Agent) {
    let shared = IntakeFlags {
        shares_name: true,
        shares_id: false,
        looks_like: None,
    };
    assert_eq!(flags(&agent.pairing).await, [shared.clone(), shared]);
}

#[then("both wait, each flagged as sharing its machine ID")]
async fn both_share_id(agent: &mut Agent) {
    let shared = IntakeFlags {
        shares_name: false,
        shares_id: true,
        looks_like: None,
    };
    assert_eq!(flags(&agent.pairing).await, [shared.clone(), shared]);
}

#[given(expr = "an approved machine named {string}")]
async fn approved_named(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let machine = Machine::new(21, &name);
    world.pairs_with_token(&machine).await;
    let key = PairingWorld::key_held(&machine).await;
    let hub = world.hub();
    hub.registry
        .approve(machine.agent_id, key, hub.clock.now())
        .await
        .unwrap()
        .expect("the machine is approved");
}

#[when(expr = "a machine named {string} follows the recovery and connects")]
async fn named_follows_and_connects(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let machine = world.following(22, &name).await;
    world.connect_from(&machine, Some(address(3))).await;
    world.told_waiting();
}

#[given(
    expr = "a machine named {string} and one named {string}, with a Cyrillic а, that both follow the recovery"
)]
async fn two_lookalikes_follow(agent: &mut Agent, first: String, second: String) {
    let world = &mut agent.pairing;
    let one = world.following(23, &first).await;
    let other = world.following(24, &second).await;
    world.intake.others.extend([one, other]);
}

#[given(
    expr = "a laptop and a stranger that both name themselves {string}, and a machine named {string}, with a Cyrillic а, that follows the recovery"
)]
async fn laptop_stranger_and_lookalike(agent: &mut Agent, name: String, lookalike: String) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    assert_eq!(laptop.hostname.as_str(), name);
    let stranger = world.following(2, &name).await;
    let other = world.following(25, &lookalike).await;
    world.intake.others.extend([laptop, stranger, other]);
}

/// The machines the scenario named, in the order it named them, connect
/// from addresses of their own and wait.
async fn all_connect(world: &mut PairingWorld) {
    let machines = world.intake.others.clone();
    for (n, machine) in (5..).zip(&machines) {
        world.connect_from(machine, Some(address(n))).await;
        world.told_waiting();
    }
}

#[when("both connect")]
async fn both_connect(agent: &mut Agent) {
    all_connect(&mut agent.pairing).await;
}

#[when("the three connect")]
async fn three_connect(agent: &mut Agent) {
    all_connect(&mut agent.pairing).await;
}

/// The machines waiting after the recovery, as the rebuilt hub's page
/// lists them, in the order they began waiting.
async fn waiting_rows(world: &PairingWorld) -> Vec<ListedAgent> {
    world
        .listed()
        .await
        .into_iter()
        .filter(|listed| listed.intake.is_some())
        .collect()
}

#[then(expr = "the hub lists {string} waiting after the recovery, looking like {string}")]
async fn listed_looking_like(agent: &mut Agent, name: String, like: String) {
    let rows = waiting_rows(&agent.pairing).await;
    let [row] = rows.as_slice() else {
        panic!("one machine waits: {rows:?}");
    };
    assert_eq!(row.record.hostname.as_str(), name);
    assert_eq!(
        row.looks_like.as_ref().map(|other| other.hostname.as_str()),
        Some(like.as_str()),
        "{row:?}"
    );
}

#[then("each waits, looking like the other")]
async fn each_looks_like_the_other(agent: &mut Agent) {
    let rows = waiting_rows(&agent.pairing).await;
    let looked: Vec<(AgentId, Option<AgentId>)> = rows
        .iter()
        .map(|row| {
            (
                row.record.agent_id,
                row.looks_like.as_ref().map(|other| other.agent_id),
            )
        })
        .collect();
    let [(one, _), (other, _)] = looked.as_slice() else {
        panic!("two machines wait: {rows:?}");
    };
    assert_eq!(looked, [(*one, Some(*other)), (*other, Some(*one))]);
}

#[then(
    expr = "the two named {string} wait, each flagged as sharing its name and looking like {string}, not like each other"
)]
async fn namesakes_look_like_the_lookalike(agent: &mut Agent, name: String, like: String) {
    let rows = waiting_rows(&agent.pairing).await;
    let namesakes: Vec<&ListedAgent> = rows
        .iter()
        .filter(|row| row.record.hostname.as_str() == name)
        .collect();
    assert_eq!(namesakes.len(), 2, "{rows:?}");
    for row in namesakes {
        assert!(
            row.intake.as_ref().is_some_and(|flags| flags.shares_name),
            "{row:?}"
        );
        assert_eq!(
            row.looks_like.as_ref().map(|other| other.hostname.as_str()),
            Some(like.as_str()),
            "{row:?}"
        );
    }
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

impl PairingWorld {
    /// The machines the rebuilt hub's page lists: the registered ones, then
    /// those waiting after the recovery.
    async fn listed(&self) -> Vec<ListedAgent> {
        self.hub()
            .pairing
            .agents()
            .await
            .expect("the hub lists its machines")
    }

    /// A person approves `agent_id` under `key` on the rebuilt hub's page,
    /// confirming with the admin password, and the hub's answer is kept.
    async fn approve_on_page(&mut self, agent_id: AgentId, key: PublicKey) {
        let ask = ApprovalAsk {
            agent_id,
            agent_key: key,
            peer: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            beyond_loopback: false,
            confirmation: StepUpConfirmation::parse(PASSWORD.to_owned()).ok(),
            session: None,
        };
        self.intake.approved = Some(self.hub().pairing.approve_asked(ask).await);
    }

    /// The laptop approved on the rebuilt hub by its machine ID and key.
    async fn approve_laptop(&mut self) {
        let laptop = self.first().clone();
        let key = Self::key_held(&laptop).await;
        self.approve_on_page(laptop.agent_id, key).await;
    }

    /// The laptop's record in the rebuilt hub's registry, approved.
    async fn laptop_registered_approved(&self) -> AgentRecord {
        let laptop = self.first();
        let key = Self::key_held(laptop).await;
        let hub = self.hub();
        let record = hub
            .registry
            .agent(laptop.agent_id)
            .await
            .unwrap()
            .expect("the rebuilt hub registered the laptop");
        assert_eq!(record.key, key);
        assert!(
            matches!(record.status, AgentStatus::Approved { .. }),
            "{record:?}"
        );
        record
    }
}

#[given("the laptop and the stranger wait after the recovery")]
async fn laptop_and_stranger_wait(agent: &mut Agent) {
    laptop_and_stranger(agent).await;
}

#[given("the laptop was approved from the intake on the rebuilt hub")]
async fn laptop_approved_from_intake(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.laptop_waits().await;
    world.approve_laptop().await;
    assert!(
        matches!(world.intake.approved, Some(Ok(Ok(_)))),
        "{:?}",
        world.intake.approved
    );
}

#[given("the laptop waits after the recovery, as the rebuilt hub's page lists it")]
async fn laptop_waits_listed(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.laptop_waits().await;
    let laptop = world.first().clone();
    let listed = world.listed().await;
    let [row] = listed.as_slice() else {
        panic!("one machine listed: {listed:?}");
    };
    assert_eq!(row.record.agent_id, laptop.agent_id);
    assert!(row.record.is_pending(), "{row:?}");
    assert_eq!(
        row.intake,
        Some(IntakeFlags {
            shares_name: false,
            shares_id: false,
            looks_like: None,
        })
    );
}

#[when(
    "a person approves the laptop on the rebuilt hub's page by its machine ID and key, confirming with the admin password"
)]
async fn approves_laptop(agent: &mut Agent) {
    agent.pairing.approve_laptop().await;
}

#[when(
    "a person approves the laptop's machine ID on the rebuilt hub's page with another key, confirming with the admin password"
)]
async fn approves_laptop_other_key(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let id = world.first().agent_id;
    world
        .approve_on_page(id, key_of(&SigningSeed::from_bytes([0x5a; 32])))
        .await;
}

#[when("the laptop asks the rebuilt hub to maintain a repository")]
async fn laptop_claims(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().agent_id;
    let reports = RepositoryReports::new(vec![RepositoryReport {
        repository: RepositoryId::parse(&"1".repeat(64)).unwrap(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor: None,
    }]);
    let owners = world.hub().owners.as_ref().expect("the hub's owners");
    let reported = owners
        .use_case
        .report(laptop, &reports, &[])
        .await
        .expect("the registry answers");
    world.intake.reported = Some(reported);
}

#[when("a person rejects the laptop on the rebuilt hub's page")]
async fn rejects_laptop(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    let key = PairingWorld::key_held(&laptop).await;
    let removed = world
        .hub()
        .pairing
        .remove_asked(RemovalAsk {
            agent_id: laptop.agent_id,
            agent_key: key,
            leaving: Leaving::Rejected,
            beyond_loopback: false,
        })
        .await;
    match removed {
        Ok(Ok(Removal::Dropped(entry))) => {
            assert_eq!((entry.agent_id, entry.key), (laptop.agent_id, key));
        }
        other => panic!("the laptop's entry wasn't dropped: {other:?}"),
    }
}

#[when("the laptop pairs with a token made on the rebuilt hub")]
async fn laptop_pairs_with_token(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first().clone();
    let key = PairingWorld::key_held(&laptop).await;
    world.laptop_paired_on_rebuilt(&laptop, key).await;
}

#[when(
    expr = "the person names {string} to approve at the rebuilt hub's terminal, and confirms its machine ID and key"
)]
async fn terminal_approves(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let hub = world.hub();
    let named = hub
        .pairing
        .named_for_approval(&Hostname::parse(&name).unwrap())
        .await
        .expect("the hub reads its machines");
    let NamedForApproval::One(record) = named else {
        panic!("one machine named {name}: {named:?}");
    };
    let laptop = world.first();
    assert_eq!(
        (record.agent_id, record.key),
        (laptop.agent_id, PairingWorld::key_held(laptop).await)
    );
    world.intake.approved = Some(Ok(hub
        .pairing
        .approve(&record)
        .await
        .expect("the hub approves")));
}

#[when(expr = "the person names {string} to approve at the rebuilt hub's terminal")]
async fn terminal_names(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let named = world
        .hub()
        .pairing
        .named_for_approval(&Hostname::parse(&name).unwrap())
        .await
        .expect("the hub reads its machines");
    world.intake.named = Some(named);
}

#[then(
    "the laptop is approved on the rebuilt hub, and the hub's browsers are told so as of any approval"
)]
async fn laptop_approved_and_told(agent: &mut Agent) {
    let world = &agent.pairing;
    let record = world.laptop_registered_approved().await;
    assert!(
        matches!(&world.intake.approved, Some(Ok(Ok(approved))) if *approved == record),
        "{:?}",
        world.intake.approved
    );
    assert_eq!(world.waiting().await, []);
    let heard = Arc::clone(&world.hub().heard);
    let mut stream = heard.lock().unwrap();
    let mut told = false;
    while let Some(Some(event)) =
        futures::FutureExt::now_or_never(futures::StreamExt::next(&mut *stream))
    {
        if let UiEvent::MachineApproved {
            machine, hostname, ..
        } = event
        {
            told |= machine == record.agent_id.as_uuid().to_string()
                && hostname == record.hostname.as_str();
        }
    }
    assert!(told, "the browsers weren't told the laptop was approved");
}

#[then(
    "the laptop's next connection to the rebuilt hub is told it is approved, and no pairing token was made"
)]
async fn laptop_next_connection_approved(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    world.connect_from(&laptop, Some(address(1))).await;
    match world.last() {
        Ok(connected) => assert_eq!(connected.approval, Approval::Approved),
        Err(failure) => panic!("the laptop didn't connect: {failure:?}"),
    }
    let hub = world.hub();
    assert_eq!(
        hub.registry.unused_tokens(hub.clock.now()).await.unwrap(),
        []
    );
}

#[then("the rebuilt hub refuses the claim because its recovery hold runs")]
fn claim_refused_held(agent: &mut Agent) {
    match &agent.pairing.intake.reported {
        Some(Reported::Decided(decided)) => match decided.as_slice() {
            [ClaimDecision { outcome, .. }] => {
                assert_eq!(*outcome, ClaimOutcome::Refused(ClaimRefused::Held));
            }
            other => panic!("one decision: {other:?}"),
        },
        other => panic!("the laptop's report wasn't decided: {other:?}"),
    }
}

#[then("the rebuilt hub's page lists the laptop approved, and the stranger no longer waits")]
async fn laptop_approved_stranger_dropped(agent: &mut Agent) {
    let world = &agent.pairing;
    let record = world.laptop_registered_approved().await;
    let listed = world.listed().await;
    let [row] = listed.as_slice() else {
        panic!("only the laptop is listed: {listed:?}");
    };
    assert_eq!(row.record, record);
    assert_eq!(row.intake, None);
    assert_eq!(world.waiting().await, []);
}

#[then("the rebuilt hub approves nothing, because no such machine waits")]
async fn approves_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        matches!(
            world.intake.approved,
            Some(Ok(Err(ApprovalRefused::Unknown)))
        ),
        "{:?}",
        world.intake.approved
    );
    let hub = world.hub();
    assert_eq!(hub.registry.agents().await.unwrap(), []);
}

#[then("the rebuilt hub's page lists only the laptop, waiting after the recovery")]
async fn lists_only_laptop_waiting(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first();
    let key = PairingWorld::key_held(laptop).await;
    let listed = world.listed().await;
    let [row] = listed.as_slice() else {
        panic!("one machine listed: {listed:?}");
    };
    assert_eq!(
        (row.record.agent_id, row.record.key),
        (laptop.agent_id, key)
    );
    assert!(row.record.is_pending(), "{row:?}");
    assert!(row.intake.is_some(), "{row:?}");
}

#[then("the rebuilt hub dropped the laptop's entry and keeps no tombstone of it")]
async fn dropped_without_tombstone(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first();
    assert_eq!(world.waiting().await, []);
    let hub = world.hub();
    assert_eq!(hub.registry.tombstone(laptop.agent_id).await.unwrap(), None);
}

#[then("the rebuilt hub's page lists the laptop once, waiting under that token")]
async fn listed_once_under_token(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.first();
    let listed = world.listed().await;
    let [row] = listed.as_slice() else {
        panic!("one machine listed: {listed:?}");
    };
    assert_eq!(row.record.agent_id, laptop.agent_id);
    assert!(row.record.is_pending(), "{row:?}");
    assert_eq!(row.intake, None, "{row:?}");
    assert_eq!(world.waiting().await, []);
}

#[then("the laptop is approved on the rebuilt hub")]
async fn laptop_approved(agent: &mut Agent) {
    let world = &agent.pairing;
    let record = world.laptop_registered_approved().await;
    assert!(
        matches!(&world.intake.approved, Some(Ok(Ok(approved))) if *approved == record),
        "{:?}",
        world.intake.approved
    );
    assert_eq!(world.waiting().await, []);
}

#[then("the rebuilt hub's terminal refuses, as two machines wait under that name")]
fn terminal_refuses_shared(agent: &mut Agent) {
    assert_eq!(agent.pairing.intake.named, Some(NamedForApproval::Shared));
}

tokio::task_local! {
    /// The lines the hub logs inside the step that runs under it.
    static STEP_LOG: RefCell<Vec<String>>;
}

/// A logger that keeps the lines logged inside a step that asks for them,
/// and only those: scenarios run at once, each on tasks of its own.
struct StepLogger;

impl log::Log for StepLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let _ = STEP_LOG.try_with(|lines| lines.borrow_mut().push(record.args().to_string()));
    }

    fn flush(&self) {}
}

static STEP_LOGGER: StepLogger = StepLogger;

impl PairingWorld {
    /// The machine the scenario calls `role` other than the laptop: the
    /// NAS, or the stranger that names itself "laptop".
    fn chosen(&self, role: &str) -> &Machine {
        let name = match role {
            "NAS" => "nas",
            "stranger" => "laptop",
            other => panic!("no machine called the {other}"),
        };
        self.intake
            .others
            .iter()
            .find(|machine| machine.hostname.as_str() == name)
            .unwrap_or_else(|| panic!("no {role}"))
    }

    /// The laptop and the machines `roles` name, each under its own
    /// machine ID and key, in that order.
    async fn laptop_and(&self, roles: &[&str]) -> Vec<(AgentId, PublicKey)> {
        let mut machines = vec![self.first()];
        machines.extend(roles.iter().map(|role| self.chosen(role)));
        let mut chosen = Vec::new();
        for machine in machines {
            chosen.push((machine.agent_id, Self::key_held(machine).await));
        }
        chosen
    }

    /// A person approves `chosen` in one list on the rebuilt hub's page,
    /// confirming once with `password`, from loopback; the hub's answer is
    /// kept, with the lines it logged meanwhile.
    async fn approve_in_one_list(&mut self, chosen: Vec<(AgentId, PublicKey)>, password: &str) {
        // Another scenario may have set it already.
        let _ = log::set_logger(&STEP_LOGGER);
        log::set_max_level(log::LevelFilter::Info);
        let ask = ApprovalsAsk {
            chosen: ApprovalSelection::new(chosen).expect("a list a person can approve"),
            peer: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            beyond_loopback: false,
            confirmation: StepUpConfirmation::parse(password.to_owned()).ok(),
        };
        let pairing = self.hub().pairing.clone();
        let (answer, logged) = STEP_LOG
            .scope(RefCell::new(Vec::new()), async move {
                let answer = pairing.approve_list_asked(ask).await;
                (answer, STEP_LOG.with(RefCell::take))
            })
            .await;
        self.intake.approved_list = Some(answer);
        self.intake.logged = logged;
    }

    fn list_answer(&self) -> &ListAnswer {
        self.intake
            .approved_list
            .as_ref()
            .expect("a list was approved")
    }

    /// The rebuilt hub approved nothing: no machine is approved there.
    async fn approved_none(&self) {
        let hub = self.hub();
        let agents = hub.registry.agents().await.unwrap();
        assert!(
            agents.iter().all(AgentRecord::is_pending),
            "approved: {agents:?}"
        );
    }

    /// The laptop and the machines `roles` name still wait, and no others.
    async fn still_wait(&self, roles: &[&str]) {
        let mut waiting = self.waiting().await;
        let mut expected = self.laptop_and(roles).await;
        waiting.sort_by_key(|(id, _)| id.as_uuid());
        expected.sort_by_key(|(id, _)| id.as_uuid());
        assert_eq!(waiting, expected);
    }
}

#[given("the laptop and the NAS wait after the recovery")]
async fn laptop_and_nas_wait(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.laptop_waits().await;
    let nas = world.following(21, "nas").await;
    world.connect_from(&nas, Some(address(21))).await;
    world.told_waiting();
    world.intake.others.push(nas);
}

#[given("the laptop, the stranger and the NAS wait after the recovery")]
async fn laptop_stranger_and_nas_wait(agent: &mut Agent) {
    laptop_and_stranger(agent).await;
    let world = &mut agent.pairing;
    let nas = world.following(21, "nas").await;
    world.connect_from(&nas, Some(address(21))).await;
    world.told_waiting();
    world.intake.others.push(nas);
}

#[given("a person rejected the NAS on the rebuilt hub's page")]
async fn nas_rejected(agent: &mut Agent) {
    let world = &agent.pairing;
    let nas = world.chosen("NAS");
    let key = PairingWorld::key_held(nas).await;
    let removed = world
        .hub()
        .pairing
        .remove_asked(RemovalAsk {
            agent_id: nas.agent_id,
            agent_key: key,
            leaving: Leaving::Rejected,
            beyond_loopback: false,
        })
        .await;
    assert!(
        matches!(removed, Ok(Ok(Removal::Dropped(_)))),
        "{removed:?}"
    );
}

#[given(expr = "a machine named {string} paired with a token on the rebuilt hub")]
async fn named_paired_with_token(agent: &mut Agent, name: String) {
    let world = &mut agent.pairing;
    let machine = Machine::new(22, &name);
    world.pairs_with_token(&machine).await;
}

#[when(
    expr = "a person approves the laptop and the {word} in one list on the rebuilt hub's page, confirming once with the admin password"
)]
async fn approves_in_one_list(agent: &mut Agent, role: String) {
    let world = &mut agent.pairing;
    let chosen = world.laptop_and(&[&role]).await;
    world.approve_in_one_list(chosen, PASSWORD).await;
}

#[when(
    "a person approves the laptop and the NAS in one list on the rebuilt hub's page with a wrong admin password"
)]
async fn approves_in_one_list_wrongly(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let chosen = world.laptop_and(&["NAS"]).await;
    world.approve_in_one_list(chosen, "not-the-password").await;
}

#[then(
    "the laptop and the NAS are approved on the rebuilt hub, and the hub's browsers are told so of each as of any approval"
)]
async fn laptop_and_nas_approved_and_told(agent: &mut Agent) {
    let world = &agent.pairing;
    let laptop = world.laptop_registered_approved().await;
    let nas = world.chosen("NAS");
    let hub = world.hub();
    let nas = hub
        .registry
        .agent(nas.agent_id)
        .await
        .unwrap()
        .expect("the rebuilt hub registered the NAS");
    assert!(!nas.is_pending(), "{nas:?}");
    assert_eq!(
        world.list_answer(),
        &Ok(Ok(vec![laptop.clone(), nas.clone()]))
    );
    assert_eq!(world.waiting().await, []);
    let heard = Arc::clone(&hub.heard);
    let mut stream = heard.lock().unwrap();
    let mut told = Vec::new();
    while let Some(Some(event)) =
        futures::FutureExt::now_or_never(futures::StreamExt::next(&mut *stream))
    {
        if let UiEvent::MachineApproved {
            machine, hostname, ..
        } = event
        {
            told.push((machine, hostname));
        }
    }
    let named = |agent: &AgentRecord| {
        (
            agent.agent_id.as_uuid().to_string(),
            agent.hostname.as_str().to_owned(),
        )
    };
    assert_eq!(told, [named(&laptop), named(&nas)]);
}

#[then(
    "the laptop's and the NAS's next connections to the rebuilt hub are told they are approved, and no pairing token was made"
)]
async fn laptop_and_nas_next_connections_approved(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let laptop = world.first().clone();
    let nas = world.chosen("NAS").clone();
    for (machine, from) in [(laptop, address(1)), (nas, address(21))] {
        world.connect_from(&machine, Some(from)).await;
        match world.last() {
            Ok(connected) => assert_eq!(connected.approval, Approval::Approved),
            Err(failure) => panic!("{} didn't connect: {failure:?}", machine.hostname),
        }
    }
    let hub = world.hub();
    assert_eq!(
        hub.registry.unused_tokens(hub.clock.now()).await.unwrap(),
        []
    );
}

#[then("the rebuilt hub approves nothing, naming the NAS's machine ID as no longer waiting")]
async fn approves_nothing_nas_gone(agent: &mut Agent) {
    let world = &agent.pairing;
    let nas = world.chosen("NAS").agent_id;
    assert_eq!(
        world.list_answer(),
        &Ok(Err(ApprovalsRefused::NotWaiting { agent_id: nas }))
    );
    world.approved_none().await;
}

#[then("the laptop still waits after the recovery")]
async fn laptop_still_waits(agent: &mut Agent) {
    agent.pairing.still_wait(&[]).await;
}

#[then(
    expr = "the rebuilt hub approves nothing, because two of the machines chosen share the name {string}"
)]
async fn approves_nothing_shared(agent: &mut Agent, name: String) {
    let world = &agent.pairing;
    assert_eq!(
        world.list_answer(),
        &Ok(Err(ApprovalsRefused::Shared {
            hostname: Hostname::parse(&name).unwrap()
        }))
    );
    world.approved_none().await;
}

#[then("the laptop and the stranger still wait after the recovery")]
async fn laptop_and_stranger_still_wait(agent: &mut Agent) {
    agent.pairing.still_wait(&["stranger"]).await;
}

#[then(
    expr = "the rebuilt hub approves nothing, naming the waiting NAS's machine ID and {string} as holding its name"
)]
async fn approves_nothing_name_taken(agent: &mut Agent, holder: String) {
    let world = &agent.pairing;
    let nas = world.chosen("NAS");
    match world.list_answer() {
        Ok(Err(ApprovalsRefused::HostnameTaken {
            agent_id,
            hostname,
            holder: held_by,
            ..
        })) => {
            assert_eq!(*agent_id, nas.agent_id);
            assert_eq!(hostname, &nas.hostname);
            assert_eq!(held_by.as_str(), holder);
        }
        other => panic!("not refused for the NAS's name: {other:?}"),
    }
    world.approved_none().await;
}

#[then("the laptop and the NAS still wait after the recovery")]
async fn laptop_and_nas_still_wait(agent: &mut Agent) {
    agent.pairing.still_wait(&["NAS"]).await;
}

#[then("the rebuilt hub approves nothing, refusing the step-up")]
async fn approves_nothing_step_up(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(world.list_answer(), &Err(TokenAskRefused::StepUpFailed));
    world.approved_none().await;
    world.still_wait(&["NAS"]).await;
}

#[then("one failed sign-in is counted against the page's address")]
async fn one_failure_counted(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let chosen = world.laptop_and(&["NAS"]).await;
    world.approve_in_one_list(chosen, PASSWORD).await;
    // One failure makes the next try wait 1 second; two would make it 2.
    assert_eq!(
        world.list_answer(),
        &Err(TokenAskRefused::StepUpWait { seconds: 1 })
    );
    world.still_wait(&["NAS"]).await;
}

#[then(
    "the rebuilt hub's page lists the laptop and the NAS approved, and the stranger no longer waits"
)]
async fn laptop_and_nas_listed_approved(agent: &mut Agent) {
    let world = &agent.pairing;
    let listed = world.listed().await;
    let rows: Vec<(AgentId, bool, bool)> = listed
        .iter()
        .map(|row| {
            (
                row.record.agent_id,
                row.record.is_pending(),
                row.intake.is_some(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (world.first().agent_id, false, false),
            (world.chosen("NAS").agent_id, false, false)
        ]
    );
    assert_eq!(world.waiting().await, []);
}

#[then("the hub's log says the stranger was dropped because a person approved the laptop")]
async fn log_says_stranger_dropped(agent: &mut Agent) {
    let world = &agent.pairing;
    let stranger = world.chosen("stranger");
    let key = PairingWorld::key_held(stranger).await;
    let dropped = format!(
        "(agent {} with key {}) no longer waits after the hub's recovery: a person approved ",
        stranger.agent_id.as_uuid(),
        Fingerprint::of_key(&key),
    );
    let laptop = world.first().agent_id.as_uuid().to_string();
    let lines = &world.intake.logged;
    assert!(
        lines.iter().any(|line| line
            .split_once(&dropped)
            .is_some_and(|(_, by)| by.contains(&laptop))),
        "no line says the stranger was dropped by the laptop's approval: {lines:#?}"
    );
}

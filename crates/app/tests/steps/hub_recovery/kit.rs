//! Steps for the untagged scenarios of `features/fleet/hub_recovery.feature`
//! on an empty data folder: `hub-recover` from the Recovery Kit, checked by
//! the person against the kit's fingerprint and recovery number, with the
//! recovery hold written before the recovery is kept (§16, decision 185).

use std::sync::Arc;

use app::fakes::{
    FakeClock, FakeSigning, FakeThisMachine, InMemoryAgentRegistry, InMemoryIdentity,
    InMemoryKitViews, SeededRandom,
};
use app::pairing::{Folder, HubRecovery, KitClaim, KitFingerprint, RecoverRefused, Recovered};
use app::ports::{Clock as _, Identity as _, IdentityError, Signing as _, ThisMachine as _};
use cucumber::{given, then, when};
use domain::fleet::{
    AgentRecord, AgentStatus, Fingerprint, Hostname, KeyFile, OsUserName, PublicKey, RecoveryHold,
    SeedFile, SigningSeed, TypedFingerprint,
};
use domain::{AgentId, Timestamp, Uuid};

use super::super::{Agent, PairingWorld};

/// The seed on the person's Recovery Kit.
const KIT_SEED: [u8; 32] = [0x6b; 32];

/// The time on the hub's clock when it is recovered onto an empty folder.
const RECOVERED_AT: i64 = 1_800_000_000;

/// What the scenarios on an empty data folder keep between steps.
#[derive(Debug, Default)]
pub(super) struct KitWorld {
    folder: Option<KitFolder>,
    /// The recovery number the kit shows.
    number: Option<u32>,
    /// What the folder read as before the recovery.
    read_as: Option<Folder>,
    recovered: Option<Result<Recovered, RecoverRefused>>,
}

/// The data folder recovered from the kit: its key files, its registry and
/// the machine it is on.
struct KitFolder {
    identity: Arc<InMemoryIdentity>,
    registry: Arc<InMemoryAgentRegistry>,
    machine: Arc<FakeThisMachine>,
    clock: Arc<FakeClock>,
    kit_views: Arc<InMemoryKitViews>,
}

impl std::fmt::Debug for KitFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KitFolder").finish_non_exhaustive()
    }
}

fn kit_seed() -> SigningSeed {
    SigningSeed::from_bytes(KIT_SEED)
}

fn kit_key() -> PublicKey {
    FakeSigning.public_key(&kit_seed()).expect("the kit's key")
}

impl PairingWorld {
    fn kit_folder(&self) -> &KitFolder {
        self.recovery.kit.folder.as_ref().expect("a data folder")
    }

    fn kit_recovered(&self) -> &Result<Recovered, RecoverRefused> {
        self.recovery
            .kit
            .recovered
            .as_ref()
            .expect("a recovery from the kit")
    }

    fn kit_recovery(&self) -> HubRecovery {
        let folder = self.kit_folder();
        HubRecovery::new(
            folder.identity.clone(),
            Arc::new(FakeSigning),
            folder.clock.clone(),
            folder.kit_views.clone(),
            Arc::new(SeededRandom::new(300)),
            folder.machine.clone(),
        )
        .with_registry(folder.registry.clone())
    }

    /// Recovers from the kit with `fingerprint` and `number`, the old hub
    /// said gone when `gone`.
    async fn recover_from_kit(&mut self, fingerprint: KitFingerprint, number: u32, gone: bool) {
        if self.hub.is_some() {
            self.recovery.before = Some(self.kept().await);
        }
        let command = self.kit_recovery();
        let command = if gone {
            command.old_hub_gone()
        } else {
            command
        };
        let claim = KitClaim {
            number,
            fingerprint,
        };
        let user = OsUserName::parse("nick").expect("a user");
        self.recovery.kit.recovered = Some(command.recover_from_kit(kit_seed(), claim, user).await);
    }
}

fn the_kits_fingerprint() -> KitFingerprint {
    typed(&Fingerprint::of_key(&kit_key()))
}

/// `fingerprint` typed from the kit.
fn typed(fingerprint: &Fingerprint) -> KitFingerprint {
    KitFingerprint::Typed(
        TypedFingerprint::parse(&fingerprint.to_string()).expect("a fingerprint's shape"),
    )
}

#[given("an empty data folder and a Recovery Kit that shows recovery number 2")]
async fn empty_folder(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.recovery.kit.folder = Some(KitFolder {
        identity: Arc::new(InMemoryIdentity::default()),
        registry: Arc::new(InMemoryAgentRegistry::new()),
        machine: Arc::new(FakeThisMachine::new(Some("new-disk"))),
        clock: Arc::new(FakeClock::new(
            Timestamp::from_second(RECOVERED_AT).expect("a time"),
        )),
        kit_views: Arc::new(InMemoryKitViews::default()),
    });
    world.recovery.kit.number = Some(2);
}

/// The data folder of the world's hub, which the kit's recovery runs on.
async fn hubs_folder(world: &mut PairingWorld) {
    world.ensure_hub().await;
    let hub = world.hub();
    world.recovery.kit.folder = Some(KitFolder {
        identity: hub.identity.clone(),
        registry: hub.registry.clone(),
        machine: Arc::new(FakeThisMachine::new(Some("hub")).with_recorded("hub")),
        clock: hub.clock.clone(),
        kit_views: hub.kit_views.clone(),
    });
}

#[given("a hub that started on an empty disk and has no machine, no spent token and no recovery")]
async fn unused_hub(agent: &mut Agent) {
    hubs_folder(&mut agent.pairing).await;
}

#[given("a hub with an approved machine")]
async fn used_hub(agent: &mut Agent) {
    let world = &mut agent.pairing;
    hubs_folder(world).await;
    let hub = world.hub();
    hub.registry.hold(AgentRecord {
        agent_id: AgentId::from_uuid(Uuid::from_u128(7)),
        key: FakeSigning
            .public_key(&SigningSeed::from_bytes([0x70; 32]))
            .expect("a key"),
        hostname: Hostname::parse("laptop").expect("a hostname"),
        status: AgentStatus::Approved {
            at: hub.clock.now(),
        },
        counter: 1,
        last_seen: hub.clock.now(),
        zone: None,
        version: None,
    });
}

#[given("a Recovery Kit that shows recovery number 2")]
async fn kit_shows_two(agent: &mut Agent) {
    agent.pairing.recovery.kit.number = Some(2);
}

#[given("the data folder's recovery hold can't be written")]
async fn hold_cant_be_written(agent: &mut Agent) {
    agent
        .pairing
        .kit_folder()
        .identity
        .refuse_hold(Some(IdentityError::Unavailable {
            file: KeyFile::HubRecoveryHold,
            detail: "the disk is full".to_owned(),
        }));
}

#[when(
    expr = "the person says the old hub is gone and recovers from the kit, its fingerprint and the number {int} confirmed"
)]
async fn recovers_from_kit(agent: &mut Agent, number: u32) {
    let world = &mut agent.pairing;
    world.recovery.kit.read_as = Some(
        world
            .kit_recovery()
            .folder()
            .await
            .expect("the folder reads"),
    );
    world
        .recover_from_kit(the_kits_fingerprint(), number, true)
        .await;
}

#[when(
    expr = "the person recovers from the kit, its fingerprint and the number {int} confirmed, without saying the old hub is gone"
)]
async fn recovers_without_old_hub_gone(agent: &mut Agent, number: u32) {
    agent
        .pairing
        .recover_from_kit(the_kits_fingerprint(), number, false)
        .await;
}

#[when(
    "the person says the old hub is gone and recovers from the kit with another kit's fingerprint"
)]
async fn recovers_with_another_fingerprint(agent: &mut Agent) {
    let other = FakeSigning
        .public_key(&SigningSeed::from_bytes([0x6c; 32]))
        .expect("a key");
    let typed = typed(&Fingerprint::of_key(&other));
    agent.pairing.recover_from_kit(typed, 2, true).await;
}

#[then(
    expr = "the data folder keeps recovery {int}, signed by the kit's recovery key, with a new hub key and a new recovery key"
)]
async fn keeps_kit_recovery(agent: &mut Agent, number: u32) {
    let world = &agent.pairing;
    let recovered = match world.kit_recovered() {
        Ok(recovered) => recovered,
        Err(refused) => panic!("the recovery was refused: {refused:?}"),
    };
    assert_eq!(recovered.kit.recovery_number, number);
    let identity = &world.kit_folder().identity;
    let kept = identity.recoveries().await.expect("hub-recoveries reads");
    assert_eq!(kept.as_slice().len(), 1, "the one recovery");
    let recovery = kept.last().expect("a recovery");
    assert_eq!(recovery.number, number);
    assert_eq!(recovery.old_recovery_key, kit_key());
    assert!(FakeSigning.verify(
        &kit_key(),
        &recovery.handover().to_bytes(),
        &recovery.handover_signature
    ));
    assert!(FakeSigning.verify(
        &kit_key(),
        &recovery.rotation().to_bytes(),
        &recovery.rotation_signature
    ));
    let hub_seed = identity
        .seed(SeedFile::HubKey)
        .await
        .expect("the hub key reads")
        .expect("a hub key");
    assert_eq!(
        FakeSigning.public_key(&hub_seed).expect("its key"),
        recovery.new_hub_key
    );
    assert_eq!(
        identity.recovery_key().await,
        Ok(Some(recovery.new_recovery_key))
    );
    assert_ne!(recovery.new_recovery_key, kit_key());
}

#[then(
    "the data folder holds a recovery hold of 7 days and an hour that hasn't run, from the time of the recovery"
)]
async fn holds(agent: &mut Agent) {
    let world = &agent.pairing;
    let hold = world
        .kit_folder()
        .identity
        .recovery_hold()
        .await
        .expect("the hold reads")
        .expect("a hold");
    assert_eq!(
        hold,
        RecoveryHold::new(Timestamp::from_second(RECOVERED_AT).expect("a time"))
    );
    assert_eq!(hold.left(), domain::fleet::HOLD);
}

#[then("the data folder records this computer as the hub's own")]
async fn records_this_computer(agent: &mut Agent) {
    let machine = &agent.pairing.kit_folder().machine;
    assert_eq!(
        machine.recorded().expect("the record reads"),
        Some(machine.identifier().expect("this computer's"))
    );
}

#[then(expr = "the person is shown a new kit with the recovery number {int}")]
async fn shown_new_kit(agent: &mut Agent, number: u32) {
    let world = &agent.pairing;
    let Ok(recovered) = world.kit_recovered() else {
        panic!("the recovery was refused");
    };
    assert_eq!(recovered.kit.recovery_number, number);
    let seed = world
        .kit_folder()
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .expect("the seed reads")
        .expect("the new seed is kept");
    assert_eq!(
        recovered.kit.seed.expose(),
        domain::fleet::SeedText::of(&seed).expose()
    );
}

#[then("the recovery is refused until the old hub is said gone")]
async fn refused_old_hub(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit_recovered().as_ref().err(),
        Some(&RecoverRefused::OldHubNotGone)
    );
}

#[then("the recovery is refused, naming the fingerprint of the seed's recovery key")]
async fn refused_fingerprint(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit_recovered().as_ref().err(),
        Some(&RecoverRefused::FingerprintMismatch {
            seed: Fingerprint::of_key(&kit_key())
        })
    );
}

#[then(expr = "the recovery is refused, naming {int} as the highest number it takes")]
async fn refused_number(agent: &mut Agent, most: u32) {
    assert_eq!(
        agent.pairing.kit_recovered().as_ref().err(),
        Some(&RecoverRefused::NumberTooHigh { most })
    );
}

#[then("the recovery is refused, as the data folder has been used")]
async fn refused_used(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.kit_recovered().as_ref().err(),
        Some(&RecoverRefused::FolderUsed)
    );
}

#[then("the hub's data folder reads as holding unused keys, which the recovery replaces")]
async fn reads_as_unused(agent: &mut Agent) {
    let world = &agent.pairing;
    let before = world
        .recovery
        .before
        .as_ref()
        .and_then(|keys| keys.recovery_key)
        .expect("the hub's recovery key before");
    assert_eq!(
        world.recovery.kit.read_as,
        Some(Folder::Unused {
            recovery_key: Fingerprint::of_key(&before)
        })
    );
    let now = world
        .kit_folder()
        .identity
        .recovery_key()
        .await
        .expect("the recovery key reads");
    assert_ne!(now, Some(before), "the unused recovery key is replaced");
}

#[then("the data folder holds no key, no recovery and no hold")]
async fn holds_nothing(agent: &mut Agent) {
    let folder = agent.pairing.kit_folder();
    let identity = &folder.identity;
    for file in [SeedFile::HubKey, SeedFile::RecoverySeed] {
        assert!(identity.seed(file).await.ok().flatten().is_none());
        assert!(identity.staged_seed(file).await.ok().flatten().is_none());
    }
    assert_eq!(identity.recovery_key().await, Ok(None));
    assert!(identity.recoveries().await.expect("reads").last().is_none());
    assert_eq!(identity.recovery_hold().await, Ok(None));
    assert_eq!(folder.machine.recorded().expect("the record reads"), None);
}

#[then("the recovery fails, and the data folder keeps no recovery and records no computer")]
async fn fails_keeping_nothing(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        matches!(world.kit_recovered(), Err(RecoverRefused::Hub(_))),
        "{:?}",
        world.kit_recovered()
    );
    let folder = world.kit_folder();
    assert!(
        folder
            .identity
            .recoveries()
            .await
            .expect("reads")
            .last()
            .is_none()
    );
    assert_eq!(folder.identity.recovery_key().await, Ok(None));
    assert_eq!(folder.machine.recorded().expect("the record reads"), None);
}

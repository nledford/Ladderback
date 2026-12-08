//! Steps for the untagged scenarios of `features/fleet/hub_recovery.feature`:
//! the hub recovered with its recovery seed, as `ladderback hub-recover`
//! recovers it, on the hub's key files (§16, decisions 120, "Rotation,
//! recovery and the handover chain", and 137).

use std::sync::Arc;

use app::fakes::{FakeSigning, SeededRandom};
use app::pairing::{
    HubRecovery, KitConfirmRefused, RecoverRefused, RecoveryKit, RecoveryKitCommand,
};
use app::ports::{Clock as _, Identity, IdentityError, KitViews as _, Signing as _};
use cucumber::{given, then, when};
use domain::fleet::{
    EpochSeconds, Fingerprint, HubRecoveries, KeyFile, KitAct, KitViewer, KitWay, OsUserName,
    PublicKey, Recovery, SeedFile, SeedText, SignedMessage, SigningSeed, TypedGroup,
};

use super::{Agent, PairingWorld};

#[path = "hub_recovery/kit.rs"]
mod kit;

/// The operating-system user who runs the command.
const USER: &str = "nick";

/// What the scenarios keep between steps.
#[derive(Debug, Default)]
pub(super) struct RecoveryWorld {
    /// The recovery seed the person holds, from the hub's latest kit.
    seed: Option<SigningSeed>,
    /// The seed the person held before the latest recovery.
    earlier_seed: Option<SigningSeed>,
    /// The hub's keys and recoveries before the latest recovery.
    before: Option<Kept>,
    /// What the latest recovery answered.
    recovered: Option<Result<RecoveryKit, RecoverRefused>>,
    /// How many recoveries the world has made, so each draws other seeds.
    made: u64,
    /// The recovery onto an empty data folder from the Recovery Kit.
    kit: kit::KitWorld,
}

/// What the hub's key files hold of its keys and its recoveries.
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    hub_seed: Option<[u8; 32]>,
    recovery_seed: Option<[u8; 32]>,
    recovery_key: Option<PublicKey>,
    recoveries: HubRecoveries,
}

impl PairingWorld {
    fn recovered(&self) -> &Result<RecoveryKit, RecoverRefused> {
        self.recovery
            .recovered
            .as_ref()
            .expect("a recovery was asked for")
    }

    fn recovered_kit(&self) -> &RecoveryKit {
        match self.recovered() {
            Ok(kit) => kit,
            Err(refused) => panic!("the recovery was refused: {refused:?}"),
        }
    }

    /// The recovery the command makes, on the hub's key files.
    fn recovery_command(&mut self) -> HubRecovery {
        self.recovery.made += 1;
        let hub = self.hub();
        HubRecovery::new(
            hub.identity.clone(),
            Arc::new(FakeSigning),
            hub.clock.clone(),
            hub.kit_views.clone(),
            Arc::new(SeededRandom::new(100 + self.recovery.made)),
            Arc::new(app::fakes::FakeThisMachine::new(Some("hub")).with_recorded("hub")),
        )
    }

    async fn kept(&self) -> Kept {
        let identity = &self.hub().identity;
        let seed = |seed: Result<Option<SigningSeed>, IdentityError>| {
            seed.unwrap().map(|seed| *seed.expose())
        };
        Kept {
            hub_seed: seed(identity.seed(SeedFile::HubKey).await),
            recovery_seed: seed(identity.seed(SeedFile::RecoverySeed).await),
            recovery_key: identity.recovery_key().await.unwrap(),
            recoveries: identity.recoveries().await.unwrap(),
        }
    }

    /// Recovers the hub with `text`, read as the command reads it.
    async fn recover_with(&mut self, text: &str) {
        self.recovery.before = Some(self.kept().await);
        let seed = SeedText::read(text).expect("text the command reads as a seed");
        let command = self.recovery_command();
        let user = OsUserName::parse(USER).expect("a user");
        self.recovery.recovered = Some(
            command
                .recover(seed, user)
                .await
                .map(|recovered| recovered.kit),
        );
    }

    /// The seed the person holds, as its kit shows it.
    fn held_text(&self) -> String {
        let seed = self.recovery.seed.as_ref().expect("a seed kept from a kit");
        SeedText::of(seed).expose().to_owned()
    }

    async fn recoveries(&self) -> HubRecoveries {
        self.hub().identity.recoveries().await.unwrap()
    }

    /// The recovery numbered `number` the hub keeps.
    pub(super) async fn kept_recovery(&self, number: u32) -> Recovery {
        self.recoveries()
            .await
            .as_slice()
            .iter()
            .find(|recovery| recovery.number == number)
            .cloned()
            .unwrap_or_else(|| panic!("the hub keeps no recovery {number}"))
    }

    /// The person keeps the seed the hub holds now, from its kit.
    async fn keep_seed_from_kit(&mut self) {
        let seed = self
            .hub()
            .identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .expect("an unconfirmed recovery seed");
        self.recovery.earlier_seed = self.recovery.seed.replace(seed);
    }
}

#[given("a hub whose recovery seed the person kept from its kit")]
async fn kept_from_kit(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.ensure_hub().await;
    world.keep_seed_from_kit().await;
}

#[given("the hub was recovered once, and the agent followed it")]
async fn recovered_once_and_followed(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let text = world.held_text();
    world.recover_with(&text).await;
    world.recovered_kit();
    world.keep_seed_from_kit().await;
    let machine = world.first().clone();
    world.connect(&machine, None).await;
    world.connected();
    let pin = machine.identity.pin().await.unwrap().expect("a pin");
    assert_eq!(pin.recovery_number, 1);
}

/// The hub recovered with the seed of its latest kit under the number the
/// person typed plus one, as `hub-recover` signs a recovery on an empty
/// data folder from the number on the kit (decision 185): its earlier
/// recoveries aren't kept, and the new one is the first. Its registry is
/// kept, so the machine is still known to it.
#[when(expr = "the hub is recovered from its latest kit with the recovery number typed as {int}")]
async fn recovered_with_typed_number(agent: &mut Agent, typed: u32) {
    let world = &mut agent.pairing;
    let held = world
        .recovery
        .seed
        .as_ref()
        .expect("a seed kept from a kit");
    let seed = SigningSeed::from_bytes(*held.expose());
    let hub_seed = SigningSeed::from_bytes([0x41; 32]);
    let recovery_seed = SigningSeed::from_bytes([0x42; 32]);
    let old_recovery_key = FakeSigning.public_key(&seed).unwrap();
    let new_hub_key = FakeSigning.public_key(&hub_seed).unwrap();
    let new_recovery_key = FakeSigning.public_key(&recovery_seed).unwrap();
    let number = typed + 1;
    let hub = world.hub();
    let made_at = EpochSeconds::from_timestamp(hub.clock.now()).expect("a time after 1970");
    let handover = SignedMessage::RecoveryHandover {
        recovery_key: old_recovery_key,
        new_hub_key,
        recovery_number: number,
        made_at,
    };
    let rotation = SignedMessage::RecoveryRotation {
        old_recovery_key,
        new_recovery_key,
        recovery_number: number,
        made_at,
    };
    let recovery = Recovery {
        number,
        made_at,
        old_recovery_key,
        new_recovery_key,
        new_hub_key,
        handover_signature: FakeSigning.sign(&seed, &handover.to_bytes()).unwrap(),
        rotation_signature: FakeSigning.sign(&seed, &rotation.to_bytes()).unwrap(),
    };
    let identity = &hub.identity;
    identity
        .stage_seed(SeedFile::HubKey, &hub_seed)
        .await
        .unwrap();
    identity
        .stage_seed(SeedFile::RecoverySeed, &recovery_seed)
        .await
        .unwrap();
    let kept = HubRecoveries::default()
        .with(recovery, None)
        .expect("a first recovery may take any number");
    identity.write_recoveries(&kept).await.unwrap();
    // The hub's next start puts the staged seeds in place.
    world.hub = Some(world.hub().restarted().await);
}

#[given("a hub that was recovered once")]
async fn recovered_once(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.ensure_hub().await;
    world.keep_seed_from_kit().await;
    let text = world.held_text();
    world.recover_with(&text).await;
    world.recovered_kit();
    world.keep_seed_from_kit().await;
}

#[given("the hub's key files can't be put in place")]
async fn key_files_cant_be_put_in_place(agent: &mut Agent) {
    agent
        .pairing
        .hub()
        .identity
        .refuse_promote(Some(IdentityError::Unavailable {
            file: KeyFile::HubKey,
            detail: "the disk is full".to_owned(),
        }));
}

#[when("the person recovers the hub with the recovery seed")]
async fn recovers(agent: &mut Agent) {
    let text = agent.pairing.held_text();
    agent.pairing.recover_with(&text).await;
}

#[when("the person recovers the hub with the recovery seed of its new kit")]
async fn recovers_with_new_kit(agent: &mut Agent) {
    recovers(agent).await;
}

#[when(
    "the person recovers the hub with the recovery seed typed in small letters, with spaces, line breaks and Crockford's aliases"
)]
async fn recovers_typed_loosely(agent: &mut Agent) {
    let text = agent.pairing.held_text();
    let loose: String = text
        .chars()
        .enumerate()
        .flat_map(|(at, c)| {
            let c = match c {
                '0' => 'o',
                '1' if at % 2 == 0 => 'i',
                '1' => 'L',
                c => c.to_ascii_lowercase(),
            };
            let gap = match at % 8 {
                3 => Some(' '),
                7 => Some('\n'),
                _ => None,
            };
            [Some(c), gap].into_iter().flatten()
        })
        .collect();
    agent.pairing.recover_with(&loose).await;
}

#[when("the person recovers the hub with a recovery seed that isn't the hub's")]
async fn recovers_with_another(agent: &mut Agent) {
    let seed = agent.pairing.recovery.seed.as_ref().expect("a seed");
    let held = *seed.expose().first().expect("a byte");
    let other = SigningSeed::from_bytes([held.wrapping_add(1); 32]);
    let text = SeedText::of(&other).expose().to_owned();
    agent.pairing.recover_with(&text).await;
}

#[when("the person recovers the hub with the recovery seed it had before")]
async fn recovers_with_earlier(agent: &mut Agent) {
    let earlier = agent
        .pairing
        .recovery
        .earlier_seed
        .as_ref()
        .expect("a seed held before");
    let text = SeedText::of(earlier).expose().to_owned();
    agent.pairing.recover_with(&text).await;
}

#[when("the hub starts again with its key files working")]
async fn starts_again(agent: &mut Agent) {
    let hub = agent.pairing.hub();
    hub.identity.refuse_promote(None);
    let started = hub.pairing.start().await;
    assert!(started.is_ok(), "the hub starts: {started:?}");
}

#[then("the hub has a new hub key and a new recovery key")]
async fn new_keys(agent: &mut Agent) {
    let world = &agent.pairing;
    world.recovered_kit();
    let before = world.recovery.before.as_ref().expect("keys before");
    let after = world.kept().await;
    assert!(after.hub_seed.is_some());
    assert_ne!(after.hub_seed, before.hub_seed, "a new hub key");
    assert!(after.recovery_key.is_some());
    assert_ne!(
        after.recovery_key, before.recovery_key,
        "a new recovery key"
    );
    assert_ne!(
        after.recovery_seed, before.recovery_seed,
        "a new recovery seed"
    );
    let new_recovery_seed = SigningSeed::from_bytes(after.recovery_seed.expect("the new seed"));
    assert_eq!(
        FakeSigning.public_key(&new_recovery_seed).ok(),
        after.recovery_key,
        "the recovery key kept is the new seed's"
    );
}

#[then(
    "the hub keeps recovery 1: a recovery handover to its new hub key and a recovery rotation to its new recovery key, both signed by the old recovery key"
)]
async fn keeps_recovery_one(agent: &mut Agent) {
    let world = &agent.pairing;
    let recovery = world.kept_recovery(1).await;
    assert_eq!(world.recoveries().await.as_slice().len(), 1);
    let before = world.recovery.before.as_ref().expect("keys before");
    let after = world.kept().await;
    let hub_seed = SigningSeed::from_bytes(after.hub_seed.expect("a hub key"));
    assert_eq!(
        Some(recovery.old_recovery_key),
        before.recovery_key,
        "signed by the recovery key the hub kept"
    );
    assert_eq!(
        recovery.new_hub_key,
        FakeSigning.public_key(&hub_seed).unwrap()
    );
    assert_eq!(Some(recovery.new_recovery_key), after.recovery_key);
    assert_signed_by(&recovery, &recovery.old_recovery_key);
    assert_eq!(
        Some(recovery.made_at.seconds()),
        u64::try_from(world.hub().clock.now().as_second()).ok(),
        "made at the hub's time"
    );
}

/// Both statements of `recovery` verify under `key`, and under no other.
fn assert_signed_by(recovery: &Recovery, key: &PublicKey) {
    let verify = |message: domain::fleet::SignedMessage<'_>, signature| {
        FakeSigning.verify(key, &message.to_bytes(), signature)
    };
    assert!(verify(recovery.handover(), &recovery.handover_signature));
    assert!(verify(recovery.rotation(), &recovery.rotation_signature));
    assert!(
        !verify(recovery.handover(), &recovery.rotation_signature),
        "each signature is its own statement's"
    );
}

#[then(regex = r"^the hub shows the new recovery seed as a kit with the recovery number (\d+)$")]
async fn shows_new_kit(agent: &mut Agent, number: u32) {
    let world = &agent.pairing;
    let kit = world.recovered_kit();
    let after = world.kept().await;
    let seed = SigningSeed::from_bytes(after.recovery_seed.expect("the new seed is kept"));
    assert_eq!(kit.seed.expose(), SeedText::of(&seed).expose());
    assert_eq!(kit.recovery_number, number);
    assert_eq!(
        Some(kit.recovery_key),
        after.recovery_key.as_ref().map(Fingerprint::of_key)
    );
    let hub_seed = SigningSeed::from_bytes(after.hub_seed.expect("a hub key"));
    assert_eq!(
        kit.hub_key,
        Fingerprint::of_key(&FakeSigning.public_key(&hub_seed).unwrap())
    );
    let before = world.recovery.before.as_ref().expect("keys before");
    assert_ne!(after.recovery_seed, before.recovery_seed);
}

#[then("the hub's recovery-kit command shows the same kit")]
async fn command_shows_same(agent: &mut Agent) {
    let world = &agent.pairing;
    let shown = world
        .kit_command()
        .show(OsUserName::parse(USER).unwrap())
        .await
        .expect("the kit is shown");
    let kit = world.recovered_kit();
    assert_eq!(shown.seed.expose(), kit.seed.expose());
    assert_eq!(shown.recovery_key, kit.recovery_key);
    assert_eq!(shown.hub_key, kit.hub_key);
    assert_eq!(shown.recovery_number, kit.recovery_number);
}

#[then("the new kit's view is recorded as the command's")]
async fn view_recorded(agent: &mut Agent) {
    let world = &agent.pairing;
    let untold = world.hub().kit_views.untold().await.unwrap();
    let first = untold.first().expect("a view recorded");
    assert_eq!(first.act, KitAct::Viewed);
    assert_eq!(first.way, KitWay::Command);
    assert_eq!(
        first.viewer,
        KitViewer::OsUser(OsUserName::parse(USER).unwrap())
    );
    assert_eq!(first.peer, None);
    assert_eq!(first.at, world.hub().clock.now());
}

#[then(
    "the hub refuses the seed, naming its fingerprint and the fingerprint of the hub's recovery key"
)]
async fn refuses_seed(agent: &mut Agent) {
    let world = &agent.pairing;
    let before = world.recovery.before.as_ref().expect("keys before");
    let kept = Fingerprint::of_key(&before.recovery_key.expect("a recovery key"));
    match world.recovered() {
        Err(RecoverRefused::WrongSeed { seed, kept: named }) => {
            assert_eq!(*named, kept);
            assert_ne!(*seed, kept);
        }
        other => panic!("not refused as a wrong seed: {other:?}"),
    }
}

#[then("the hub's keys, recovery seed and recoveries are as they were")]
async fn unchanged(agent: &mut Agent) {
    let world = &agent.pairing;
    assert_eq!(
        Some(&world.kept().await),
        world.recovery.before.as_ref(),
        "nothing changed"
    );
    let hub = world.hub();
    for file in [SeedFile::HubKey, SeedFile::RecoverySeed] {
        assert!(
            hub.identity.staged_seed(file).await.unwrap().is_none(),
            "no {file:?} staged"
        );
    }
}

#[then("the hub keeps recovery 2, signed by the recovery key recovery 1 handed over to")]
async fn keeps_recovery_two(agent: &mut Agent) {
    let world = &agent.pairing;
    world.recovered_kit();
    let first = world.kept_recovery(1).await;
    let second = world.kept_recovery(2).await;
    assert_eq!(second.old_recovery_key, first.new_recovery_key);
    assert_signed_by(&second, &first.new_recovery_key);
    assert_eq!(
        world.kept().await.recovery_key,
        Some(second.new_recovery_key)
    );
}

#[then(
    "the hub says it was recovered and its next start finishes the recovery, and it keeps recovery 1"
)]
async fn kept_not_finished(agent: &mut Agent) {
    let world = &agent.pairing;
    assert!(
        matches!(world.recovered(), Err(RecoverRefused::KeptNotFinished(_))),
        "the recovery is kept but not finished: {:?}",
        world.recovered()
    );
    world.kept_recovery(1).await;
}

#[when("the hub's key files work again, while the hub is stopped")]
async fn key_files_work_again(agent: &mut Agent) {
    agent.pairing.hub().identity.refuse_promote(None);
}

impl PairingWorld {
    /// `ladderback recovery-kit` on the hub's key files.
    fn kit_command(&self) -> RecoveryKitCommand {
        let hub = self.hub();
        RecoveryKitCommand::new(
            hub.identity.clone(),
            Arc::new(FakeSigning),
            hub.clock.clone(),
            hub.kit_views.clone(),
            Arc::new(SeededRandom::new(9)),
        )
    }
}

#[then("the hub's recovery-kit command shows the kit of recovery 1")]
async fn command_shows_recovery_one(agent: &mut Agent) {
    let world = &agent.pairing;
    let shown = world
        .kit_command()
        .show(OsUserName::parse(USER).unwrap())
        .await
        .expect("the kit is shown");
    let recovery = world.kept_recovery(1).await;
    assert_eq!(shown.recovery_number, 1);
    assert_eq!(
        shown.recovery_key,
        Fingerprint::of_key(&recovery.new_recovery_key)
    );
    assert_eq!(shown.hub_key, Fingerprint::of_key(&recovery.new_hub_key));
    let held = world.recovery.seed.as_ref().expect("the kit kept before");
    assert_ne!(shown.seed.expose(), SeedText::of(held).expose());
}

#[then("the hub's recovery-kit command refuses a group of the kit the person kept before")]
async fn command_refuses_old_group(agent: &mut Agent) {
    let world = &agent.pairing;
    let command = world.kit_command();
    let group = command.group_to_ask().await.expect("a group to ask");
    let held = world.recovery.seed.as_ref().expect("the kit kept before");
    let typed = TypedGroup::parse(SeedText::of(held).group(group).to_owned()).expect("a group");
    assert_eq!(
        command
            .confirm(OsUserName::parse(USER).unwrap(), group, &typed)
            .await,
        Err(KitConfirmRefused::WrongGroup)
    );
    assert!(
        world.kept().await.recovery_seed.is_some(),
        "the new seed is kept"
    );
}

#[then("the hub's keys are the ones recovery 1 handed over to")]
async fn keys_of_recovery_one(agent: &mut Agent) {
    let world = &agent.pairing;
    let recovery = world.kept_recovery(1).await;
    let after = world.kept().await;
    let hub_seed = SigningSeed::from_bytes(after.hub_seed.expect("a hub key"));
    let recovery_seed = SigningSeed::from_bytes(after.recovery_seed.expect("a recovery seed"));
    assert_eq!(
        FakeSigning.public_key(&hub_seed).unwrap(),
        recovery.new_hub_key
    );
    assert_eq!(
        FakeSigning.public_key(&recovery_seed).unwrap(),
        recovery.new_recovery_key
    );
    assert_eq!(after.recovery_key, Some(recovery.new_recovery_key));
    let keys = world.hub().pairing.keys().await.expect("the hub's keys");
    assert_eq!(*keys.key(), recovery.new_hub_key);
    assert_eq!(*keys.recovery_key(), recovery.new_recovery_key);
}

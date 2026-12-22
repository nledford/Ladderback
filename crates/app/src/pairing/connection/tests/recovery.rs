//! Tests of a machine following its hub's recovery (§16, decisions 120,
//! "Rotation, recovery and the handover chain", 137 and 203): the chain
//! from its pinned recovery key in `Challenge`, kept only once `Welcome`
//! holds.

use domain::fleet::{BindingKind, Connect, HubPin, HubRecoveries, OsUserName, Recovery, Signature};

use super::*;
use crate::fakes::InMemoryKitViews;
use crate::pairing::{HubKeys, HubRecovery};

/// Recovers `hub` with the recovery seed it keeps, as `ladderback
/// hub-recover` does while it is stopped; each recovery makes keys of its
/// own.
pub(super) async fn recover(hub: &Hub) {
    let seed = hub
        .identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .expect("the hub's recovery seed");
    let last = hub
        .identity
        .recoveries()
        .await
        .unwrap()
        .as_slice()
        .last()
        .map_or(0, |recovery| recovery.number);
    HubRecovery::new(
        hub.identity.clone(),
        Arc::new(FakeSigning),
        hub.clock.clone(),
        Arc::new(InMemoryKitViews::default()),
        Arc::new(SeededRandom::new(55 + u64::from(last))),
        Arc::new(crate::fakes::FakeThisMachine::new(Some("hub")).with_recorded("hub")),
    )
    .recover(seed, OsUserName::parse("nick").unwrap())
    .await
    .unwrap();
}

async fn connect(identity: &Arc<InMemoryIdentity>, hub: &Hub) -> Result<Connected, ConnectFailure> {
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    connecting(identity.clone(), connector)
        .connect(agent_id(1), hostname(1), None)
        .await
}

async fn pin_of(identity: &InMemoryIdentity) -> HubPin {
    identity.pin().await.unwrap().expect("a pin")
}

/// `before` once it follows the recovery the hub's `keys` came from,
/// numbered `number`, the hub's first generation its floor.
fn followed(before: &HubPin, keys: &HubKeys, number: u32) -> HubPin {
    let mut pin = before.clone();
    let from = keys
        .recoveries()
        .last()
        .map_or(before.recovery_key, |last| last.old_recovery_key);
    pin.follow(Followed {
        number,
        hub_key: *keys.key(),
        recovery_key: *keys.recovery_key(),
        from,
    })
    .unwrap();
    pin
}

/// A recovered hub sends the recoveries it keeps, oldest first, in every
/// `Challenge` (decision 203).
#[tokio::test]
async fn a_recovered_hub_sends_its_recoveries_in_its_challenge() {
    let hub = hub(1);
    let keys = hub.pairing.keys().await.unwrap();
    let connect = Connect {
        reads: domain::fleet::ShapesRead::NONE,
        agent_id: agent_id(1),
        agent_nonce: Nonce::from_bytes([1; KEY_BYTES]),
        binding_kind: BindingKind::from_byte(0).unwrap(),
    };
    let (challenge, _) = hub.pairing.challenge(&keys, &connect, None).unwrap();
    assert_eq!(challenge.recoveries, Vec::<Recovery>::new());
    recover(&hub).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let (challenge, _) = hub.pairing.challenge(&keys, &connect, None).unwrap();
    let kept = hub.identity.recoveries().await.unwrap();
    assert_eq!(kept.as_slice().len(), 2);
    assert_eq!(challenge.recoveries, kept.as_slice());
}

/// A machine follows its hub's recovery: it proves itself to the new hub
/// key, and once `Welcome` holds keeps that key, the new recovery key and
/// the recovery's number, its generation floor started again; its
/// addresses stay.
#[tokio::test]
async fn a_machine_follows_its_hubs_recovery_once_welcomed() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let mut before = pin_of(&identity).await;
    before
        .give_address(HubAddress::parse("https://hub-new.example:9443").unwrap())
        .unwrap();
    // A floor a leaked key raised.
    before.generation = u64::MAX;
    identity.write_pin(&before).await.unwrap();
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let connected = connect(&identity, &hub).await.unwrap();
    let pin = pin_of(&identity).await;
    assert_eq!(pin, followed(&before, &keys, 1));
    assert_eq!(connected.pin, pin);
    // From the next connection it is the hub it pins.
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    connect(&identity, &hub).await.unwrap();
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 2));
}

/// A machine that follows its hub's recovery tells the recovered hub that
/// it takes nothing, on the connection that follows it and on the next: its
/// consent was to the key before (decision 259).
#[tokio::test]
async fn a_machine_consents_to_no_command_of_the_hub_its_recovery_hands_over_to() {
    let hub = hub(1);
    let identity = approved(&hub).await;
    let mut before = pin_of(&identity).await;
    before.set_commands_consent(true).unwrap();
    identity.write_pin(&before).await.unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let clock = Arc::new(FakeClock::new(hub.clock.now()));
    let sync = crate::sync::SyncWithHub::new(
        connecting(identity.clone(), connector.clone()),
        Arc::new(crate::fakes::InMemoryOutbox::new(
            domain::fleet::OutboxEpoch::from_uuid(Uuid::from_u128(0xe1)),
        )),
        clock.clone(),
        agent_id(1),
        hostname(1),
        None,
    )
    .with_commands(Arc::new(crate::hub_commands::AnswerHubCommands::new(
        identity.clone(),
        Arc::new(crate::fakes::InMemoryCommandLedger::default()),
        Arc::new(StartsOne),
        clock,
    )));
    sync.sync_once().await.unwrap();
    recover(&hub).await;
    sync.sync_once().await.unwrap();
    sync.sync_once().await.unwrap();
    let said: Vec<_> = sent_of(&connector, &hello_kind())
        .iter()
        .map(|hello| {
            let hello = api::sync::HelloPayload::from_bytes(hello).unwrap();
            hello.accepts.map(|names| names.len())
        })
        .collect();
    assert_eq!(said, [Some(2), Some(0), Some(0)]);
}

/// A machine that missed two recoveries follows both at once.
#[tokio::test]
async fn a_machine_follows_every_recovery_it_missed() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    recover(&hub).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    connect(&identity, &hub).await.unwrap();
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 2));
}

/// The key the machine followed is kept only once the hub's `Welcome`
/// holds: a refused proof leaves the pin as it was.
#[tokio::test]
async fn a_recovery_followed_on_a_connection_that_fails_isnt_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let stranger = with_pin_of(&identity).await;
    let before = pin_of(&stranger).await;
    recover(&hub).await;
    let failure = connect(&stranger, &hub).await.unwrap_err();
    let ConnectFailure::Refused(refused) = failure else {
        panic!("the proof wasn't refused, signed by the new key: {failure:?}");
    };
    assert_eq!(refused.code.as_str(), "proof-refused");
    assert_eq!(pin_of(&stranger).await, before);
}

/// Once a machine follows a recovery, the old hub key is no hub key to
/// it: a hub still holding it is refused before the machine proves
/// anything.
#[tokio::test]
async fn the_old_key_is_no_hub_key_once_followed() {
    let hub = hub(1);
    // The same random seed makes the same keys: a copy of the leaked ones.
    let leaked = self::hub(1);
    leaked.pairing.keys().await.unwrap();
    let identity = paired(&hub, 1).await;
    recover(&hub).await;
    connect(&identity, &hub).await.unwrap();
    let followed = pin_of(&identity).await;
    assert_eq!(
        connect(&identity, &leaked).await,
        Err(ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch))
    );
    assert_eq!(pin_of(&identity).await, followed);
}

/// A recovery the machine's pinned recovery key didn't sign moves nothing:
/// someone with the leaked hub key who sends one is still answered under
/// the key the machine pins, and the pin stays as it was.
#[tokio::test]
async fn a_recovery_the_pinned_recovery_key_didnt_sign_moves_nothing() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    let attacker = SigningSeed::from_bytes([0x66; KEY_BYTES]);
    let mut forged = Recovery {
        number: 1,
        made_at: EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: before.recovery_key,
        new_recovery_key: agent_key(&attacker),
        new_hub_key: agent_key(&attacker),
        handover_signature: Signature::from_bytes([0; 64]).unwrap(),
        rotation_signature: Signature::from_bytes([0; 64]).unwrap(),
    };
    forged.handover_signature = FakeSigning
        .sign(&attacker, &forged.handover().to_bytes())
        .unwrap();
    forged.rotation_signature = FakeSigning
        .sign(&attacker, &forged.rotation().to_bytes())
        .unwrap();
    hub.identity
        .write_recoveries(&HubRecoveries::default().with(forged, None).unwrap())
        .await
        .unwrap();
    let connected = connect(&identity, &hub).await.unwrap();
    assert_eq!(connected.pin.hub_key, before.hub_key);
    assert_eq!(pin_of(&identity).await, before);
}

/// A machine paired after a recovery pins the recovery key it handed over
/// to, its number still 0 (decision 137), and follows the next recovery
/// from that key. The token's pairing learned the key its pinned one came
/// from, with that recovery's number; a connection learns nothing more
/// (decision 212).
#[tokio::test]
async fn a_machine_paired_after_a_recovery_follows_the_next() {
    let hub = hub(1);
    hub.pairing.keys().await.unwrap();
    recover(&hub).await;
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    assert_eq!(before.recovery_number, 0);
    let paired_keys = hub.pairing.keys().await.unwrap();
    let led = paired_keys.recoveries().last().unwrap();
    assert_eq!(before.followed_from(), Some(led.old_recovery_key));
    assert_eq!(before.followed_number(), Some(led.number));
    connect(&identity, &hub).await.unwrap();
    assert_eq!(pin_of(&identity).await, before);
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    connect(&identity, &hub).await.unwrap();
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 2));
}

/// A hub that proves the pinned hub key on an ordinary connection can't
/// plant the key the machine followed from: a list whose recovery hands
/// over to the pinned recovery key from a key of its own choosing changes
/// nothing, so a leaked hub key can't leave a fork behind that outlives
/// the recovery that replaces it (decision 212).
#[tokio::test]
async fn a_hub_on_an_ordinary_connection_cant_plant_the_key_followed_from() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    assert_eq!(before.followed_from(), None);
    let planted_seed = SigningSeed::from_bytes([0x44; 32]);
    let planted = FakeSigning.public_key(&planted_seed).unwrap();
    let blank = Signature::from_bytes([0; 64]).unwrap();
    let mut crafted = Recovery {
        number: 1,
        made_at: domain::fleet::EpochSeconds::from_seconds(1_800_000_100),
        old_recovery_key: planted,
        new_recovery_key: before.recovery_key,
        new_hub_key: before.hub_key,
        handover_signature: blank,
        rotation_signature: blank,
    };
    crafted.handover_signature = FakeSigning
        .sign(&planted_seed, &crafted.handover().to_bytes())
        .unwrap();
    crafted.rotation_signature = FakeSigning
        .sign(&planted_seed, &crafted.rotation().to_bytes())
        .unwrap();
    hub.identity
        .write_recoveries(&HubRecoveries::default().with(crafted, None).unwrap())
        .await
        .unwrap();
    connect(&identity, &hub).await.unwrap();
    assert_eq!(pin_of(&identity).await.followed_from(), None);
}

/// A fork found against one pin is written only while the pin is still
/// that one: a token that paired the machine again meanwhile, ending the
/// fork, isn't undone by a connection that found it before (decision
/// 212).
#[tokio::test]
async fn a_fork_found_before_a_token_paired_again_isnt_written_after_it() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let found_against = pin_of(&identity).await;
    let blank = Signature::from_bytes([0; 64]).unwrap();
    let other_key = FakeSigning
        .public_key(&SigningSeed::from_bytes([0x45; 32]))
        .unwrap();
    let forked = Forked {
        hub_key: found_against.hub_key,
        number: 1,
        other: Recovery {
            number: 1,
            made_at: domain::fleet::EpochSeconds::from_seconds(1_800_000_100),
            old_recovery_key: found_against.recovery_key,
            new_recovery_key: other_key,
            new_hub_key: other_key,
            handover_signature: blank,
            rotation_signature: blank,
        },
        beside: None,
    };
    // A token pairs the machine again while the fork is being kept.
    let mut paired_again = found_against.clone();
    paired_again
        .mark_paired(domain::Timestamp::from_second(1_800_000_600).unwrap())
        .unwrap();
    identity.write_pin(&paired_again).await.unwrap();
    let connection = connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone())),
    );
    assert_eq!(
        connection.keep_fork(&forked, &found_against).await,
        Err(ConnectFailure::PinChanged)
    );
    assert_eq!(pin_of(&identity).await, paired_again);
    // Found against the pin as it stands, it is kept.
    assert_eq!(connection.keep_fork(&forked, &paired_again).await, Ok(()));
    assert_eq!(
        pin_of(&identity).await.fork().map(|kept| &kept.recovery),
        Some(&forked.other)
    );
}

/// The address someone with the hub's leaked key answers at, which the
/// person gave the machine.
const LEAKED_AT: &str = "https://hub-new.example:9443";

/// A copy of `hub`'s key files as they are now, as someone with its leaked
/// key holds them, answering with the hub's registry.
async fn leaked_copy(hub: &Hub) -> Hub {
    copy_of(hub, hub.registry.clone()).await
}

/// A copy of `hub`'s key files as they are now, answering with `registry`.
async fn copy_of(hub: &Hub, registry: Arc<InMemoryAgentRegistry>) -> Hub {
    let identity = Arc::new(InMemoryIdentity::default());
    identity
        .keep_seed(
            SeedFile::HubKey,
            hub.identity.seed(SeedFile::HubKey).await.unwrap().unwrap(),
        )
        .await
        .unwrap();
    identity
        .keep_recovery_key(hub.identity.recovery_key().await.unwrap().unwrap())
        .await
        .unwrap();
    let pairing = Arc::new(HubPairing::new(
        registry.clone(),
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        hub.clock.clone(),
        "0.5.0-hub".to_owned(),
    ));
    Hub {
        registry,
        identity,
        clock: hub.clock.clone(),
        pairing,
    }
}

/// `identity` gives the address where `leaked` answers, as `ladderback pair
/// <address>` does; the hub there proves the key the machine pins.
async fn give_leaked_address(identity: &Arc<InMemoryIdentity>, leaked: &Hub) {
    let connector = Arc::new(LoopbackHubConnector::to(leaked.pairing.clone()));
    connecting(identity.clone(), connector)
        .connect_at(
            agent_id(1),
            hostname(1),
            None,
            HubAddress::parse(LEAKED_AT).unwrap(),
            None,
        )
        .await
        .unwrap();
}

/// A machine led onto someone with the leaked key, who still answers at
/// the address the person gave it, reaches the recovered hub at its
/// token's address and follows the recovery (decision 120, "What recovery
/// can't do"); from then on the copy is no hub to it.
#[tokio::test]
async fn a_machine_whose_given_address_answers_with_the_leaked_key_follows_the_recovery() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let leaked = leaked_copy(&hub).await;
    give_leaked_address(&identity, &leaked).await;
    let before = pin_of(&identity).await;
    let both = || {
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).with_hub_at(
            "hub-new.example",
            9443,
            leaked.pairing.clone(),
        ))
    };
    // Before the recovery, both prove the key the machine pins.
    let connected = connecting(identity.clone(), both())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(connected.pin, before);
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let connector = both();
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(
        super::handshake::hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(connected.pin, followed(&before, &keys, 1));
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 1));
    assert_eq!(
        connecting(
            identity.clone(),
            Arc::new(LoopbackHubConnector::to(leaked.pairing.clone()))
        )
        .connect(agent_id(1), hostname(1), None)
        .await,
        Err(ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch))
    );
}

/// A connection that read the pin before another followed a recovery
/// proves nothing and writes nothing: here `ladderback pair <address>` at
/// the leaked key's address, answered once the daemon's sync followed the
/// recovery. Its next try starts from the recovery (#1468).
#[tokio::test]
async fn a_connection_that_started_before_a_recovery_was_followed_ends() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let leaked = leaked_copy(&hub).await;
    let before = pin_of(&identity).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let slow = Arc::new(LoopbackHubConnector::to(leaked.pairing.clone()));
    slow.hold_answers();
    let pairing_again = connecting(identity.clone(), slow.clone());
    let given = tokio::spawn(async move {
        pairing_again
            .connect_at(
                agent_id(1),
                hostname(1),
                None,
                HubAddress::parse(LEAKED_AT).unwrap(),
                None,
            )
            .await
    });
    // A bound turns a connection that never reaches the hub, or answers
    // never let go, into a failure rather than a hang; and a connection
    // that ended without reaching it ends the wait at once.
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while slow.routes().is_empty() && !given.is_finished() {
            tokio::task::yield_now().await;
        }
        connect(&identity, &hub).await.unwrap();
        slow.let_answers_go();
        given.await.unwrap()
    })
    .await
    .expect("the connection ends once the held answers are let go");
    assert_eq!(ended, Err(ConnectFailure::PinChanged));
    assert_eq!(super::handshake::proofs(&slow), 0);
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 1));
}

/// A machine given the recovered hub's address with `ladderback pair
/// <address>` follows the recovery there, and keeps that address.
#[tokio::test]
async fn a_machine_given_the_recovered_hubs_address_follows_the_recovery_there() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let address = HubAddress::parse("https://hub-new.example:9443").unwrap();
    let connected = connecting(
        identity.clone(),
        Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).only_at("hub-new.example", 9443)),
    )
    .connect_at(agent_id(1), hostname(1), None, address.clone(), None)
    .await
    .unwrap();
    let mut expected = followed(&before, &keys, 1);
    expected.give_address(address).unwrap();
    assert_eq!(connected.pin, expected);
    assert_eq!(pin_of(&identity).await, expected);
}

/// Someone with the leaked key who replays the recovered hub's recoveries
/// at the address the person gave can't prove the hub key they hand over
/// to: the machine proves nothing there, tries its token's address and
/// follows the recovery at the recovered hub.
#[tokio::test]
async fn a_leaked_key_replaying_the_recoveries_is_passed_by_for_the_recovered_hub() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let leaked = leaked_copy(&hub).await;
    give_leaked_address(&identity, &leaked).await;
    let before = pin_of(&identity).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    leaked
        .identity
        .write_recoveries(&hub.identity.recoveries().await.unwrap())
        .await
        .unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).with_hub_at(
        "hub-new.example",
        9443,
        leaked.pairing.clone(),
    ));
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(
        super::handshake::hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(super::handshake::proofs(&connector), 1);
    assert_eq!(connected.pin, followed(&before, &keys, 1));
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 1));
}

/// The address of another hub, or of something that holds it.
const OTHER_AT: &str = "https://hub-other.example:9443";

/// `identity` keeps `address` as the one the person gave.
async fn give(identity: &InMemoryIdentity, address: &str) {
    let mut pin = pin_of(identity).await;
    pin.give_address(HubAddress::parse(address).unwrap())
        .unwrap();
    identity.write_pin(&pin).await.unwrap();
}

/// A copy holding the key recovery 1 made, which leaked, at the address the
/// person gave, sends the shorter chain that ends there; the recovered hub
/// at the token's address has recovered again since. The machine probes
/// both and follows the highest recovery: it proves itself once, to the
/// recovered hub, and never to the copy (decision 120, "What recovery
/// can't do").
#[tokio::test]
async fn the_highest_recovery_any_address_follows_to_wins() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    give(&identity, LEAKED_AT).await;
    let before = pin_of(&identity).await;
    recover(&hub).await;
    let leaked = leaked_copy(&hub).await;
    leaked
        .identity
        .write_recoveries(&hub.identity.recoveries().await.unwrap())
        .await
        .unwrap();
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()).with_hub_at(
        "hub-new.example",
        9443,
        leaked.pairing.clone(),
    ));
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await
        .unwrap();
    assert_eq!(
        super::handshake::hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(super::handshake::proofs(&connector), 1);
    assert_eq!(connected.pin, followed(&before, &keys, 2));
    assert_eq!(pin_of(&identity).await, followed(&before, &keys, 2));
}

/// When no address follows a recovery, the first whose hub proved the
/// pinned key gets the proof, though the next proves it too: here the
/// machine's hub at the address the person gave, and at the token's a copy
/// of its keys that knows no machine.
#[tokio::test]
async fn the_first_address_that_proves_the_pinned_key_gets_the_proof() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    give(&identity, LEAKED_AT).await;
    let before = pin_of(&identity).await;
    let copy = copy_of(&hub, Arc::new(InMemoryAgentRegistry::new())).await;
    let connector = Arc::new(LoopbackHubConnector::to(copy.pairing.clone()).with_hub_at(
        "hub-new.example",
        9443,
        hub.pairing.clone(),
    ));
    let connected = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(
        super::handshake::hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    assert_eq!(super::handshake::proofs(&connector), 1);
    assert_eq!(connected.map(|connected| connected.pin), Ok(before));
}

/// A machine whose hub proved itself at the first address, and at whose
/// second something takes the connection and never answers, gives up on
/// the second once [`PROBE_WITHIN`] has passed and proves itself to the
/// first, on the connection it held meanwhile.
#[tokio::test]
async fn an_address_that_never_answers_costs_the_probe_time_and_no_more() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    give(&identity, LEAKED_AT).await;
    let before = pin_of(&identity).await;
    let connector = Arc::new(
        LoopbackHubConnector::to(hub.pairing.clone())
            .only_at("hub-new.example", 9443)
            .silent_at("hub.example", 9443),
    );
    let clock = Arc::new(FakeClock::new(
        Timestamp::from_second(1_800_000_030).unwrap(),
    ));
    let connecting = ConnectToHub::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        clock.clone(),
        connector.clone(),
        "0.5.0-agent".to_owned(),
        None,
    );
    let connection =
        tokio::spawn(async move { connecting.connect(agent_id(1), hostname(1), None).await });
    let settle = || async {
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
    };
    settle().await;
    assert_eq!(
        super::handshake::hosts(&connector),
        ["hub-new.example:9443", "hub.example:9443"]
    );
    clock.advance(PROBE_WITHIN - SignedDuration::from_secs(1));
    settle().await;
    assert!(!connection.is_finished(), "it gave up before its time");
    clock.advance(SignedDuration::from_secs(1));
    let connected = tokio::time::timeout(std::time::Duration::from_secs(5), connection)
        .await
        .expect("it waited past its time")
        .unwrap()
        .unwrap();
    assert_eq!(connected.pin, before);
    assert_eq!(super::handshake::proofs(&connector), 1);
}

/// An identity whose first read of the pin gives `stale`, as one read
/// before another connection wrote the pin, and whose every write of the
/// pin first tries to begin an attempt, keeping whether it was refused as
/// one in flight.
struct ReadBefore {
    inner: Arc<InMemoryIdentity>,
    stale: std::sync::Mutex<Option<HubPin>>,
    in_flight: std::sync::Mutex<Vec<bool>>,
}

impl ReadBefore {
    fn new(inner: Arc<InMemoryIdentity>, stale: Option<HubPin>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            stale: std::sync::Mutex::new(stale),
            in_flight: std::sync::Mutex::default(),
        })
    }

    async fn connect(
        self: &Arc<Self>,
        connector: Arc<LoopbackHubConnector>,
    ) -> Result<Connected, ConnectFailure> {
        ConnectToHub::new(
            self.clone(),
            Arc::new(FakeSigning),
            Arc::new(SeededRandom::new(77)),
            Arc::new(FakeClock::new(
                Timestamp::from_second(1_800_000_030).unwrap(),
            )),
            connector,
            "0.5.0-agent".to_owned(),
            None,
        )
        .connect(agent_id(1), hostname(1), None)
        .await
    }
}

#[async_trait]
impl Identity for ReadBefore {
    async fn seed(&self, file: SeedFile) -> Result<Option<SigningSeed>, IdentityError> {
        self.inner.seed(file).await
    }

    async fn keep_seed(
        &self,
        file: SeedFile,
        seed: SigningSeed,
    ) -> Result<SigningSeed, IdentityError> {
        self.inner.keep_seed(file, seed).await
    }

    async fn forget_recovery_seed(&self) -> Result<(), IdentityError> {
        self.inner.forget_recovery_seed().await
    }

    async fn recovery_seed_made(&self) -> Result<Option<Timestamp>, IdentityError> {
        self.inner.recovery_seed_made().await
    }

    async fn renew_agent_key(&self, seed: SigningSeed) -> Result<(), IdentityError> {
        self.inner.renew_agent_key(seed).await
    }

    async fn recovery_key(&self) -> Result<Option<PublicKey>, IdentityError> {
        self.inner.recovery_key().await
    }

    async fn keep_recovery_key(&self, key: PublicKey) -> Result<PublicKey, IdentityError> {
        self.inner.keep_recovery_key(key).await
    }

    async fn tls_key(&self) -> Result<Option<domain::fleet::TlsKey>, IdentityError> {
        self.inner.tls_key().await
    }

    async fn keep_tls_key(
        &self,
        key: domain::fleet::TlsKey,
    ) -> Result<domain::fleet::TlsKey, IdentityError> {
        self.inner.keep_tls_key(key).await
    }

    async fn pin(&self) -> Result<Option<HubPin>, IdentityError> {
        let stale = self
            .stale
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        match stale {
            Some(stale) => Ok(Some(stale)),
            None => self.inner.pin().await,
        }
    }

    async fn write_pin(&self, pin: &HubPin) -> Result<(), IdentityError> {
        let refused = matches!(
            self.inner.begin_attempt().await,
            Err(IdentityError::AttemptInFlight)
        );
        self.in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(refused);
        self.inner.write_pin(pin).await
    }

    async fn forget_pin(&self) -> Result<(), IdentityError> {
        self.inner.forget_pin().await
    }

    async fn begin_attempt(&self) -> Result<crate::ports::Attempt, IdentityError> {
        self.inner.begin_attempt().await
    }

    async fn recoveries(&self) -> Result<HubRecoveries, IdentityError> {
        self.inner.recoveries().await
    }

    async fn write_recoveries(&self, recoveries: &HubRecoveries) -> Result<(), IdentityError> {
        self.inner.write_recoveries(recoveries).await
    }

    async fn stage_seed(&self, file: SeedFile, seed: &SigningSeed) -> Result<(), IdentityError> {
        self.inner.stage_seed(file, seed).await
    }

    async fn staged_seed(&self, file: SeedFile) -> Result<Option<SigningSeed>, IdentityError> {
        self.inner.staged_seed(file).await
    }

    async fn promote_seed(&self, file: SeedFile) -> Result<(), IdentityError> {
        self.inner.promote_seed(file).await
    }

    async fn discard_staged_seed(&self, file: SeedFile) -> Result<(), IdentityError> {
        self.inner.discard_staged_seed(file).await
    }

    async fn replace_recovery_key(&self, key: PublicKey) -> Result<(), IdentityError> {
        self.inner.replace_recovery_key(key).await
    }

    async fn recovery_hold(&self) -> Result<Option<domain::fleet::RecoveryHold>, IdentityError> {
        self.inner.recovery_hold().await
    }

    async fn write_recovery_hold(
        &self,
        hold: &domain::fleet::RecoveryHold,
    ) -> Result<(), IdentityError> {
        self.inner.write_recovery_hold(hold).await
    }
}

/// The pin on disk moved to another hub key, or another recovery, after
/// the connection read it: the connection proves nothing, writes nothing,
/// and ends for the next to try against the pin as it is now.
#[tokio::test]
async fn a_pin_moved_to_another_key_or_recovery_while_connecting_ends_the_connection() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let read = pin_of(&identity).await;
    let mut other_key = read.clone();
    other_key.hub_key = agent_key(&SigningSeed::from_bytes([0x66; KEY_BYTES]));
    let mut other_recovery = read.clone();
    other_recovery.recovery_number = 5;
    for moved in [other_key, other_recovery] {
        identity.write_pin(&moved).await.unwrap();
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        let failure = ReadBefore::new(identity.clone(), Some(read.clone()))
            .connect(connector.clone())
            .await;
        assert_eq!(failure, Err(ConnectFailure::PinChanged), "{moved:?}");
        assert_eq!(super::handshake::proofs(&connector), 0);
        assert_eq!(pin_of(&identity).await, moved);
    }
}

/// The pin forgotten after the connection read it, as by `ladderback
/// unpair`, isn't written back.
#[tokio::test]
async fn a_pin_forgotten_while_connecting_isnt_written_back() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let read = pin_of(&identity).await;
    recover(&hub).await;
    identity.forget_pin().await.unwrap();
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let failure = ReadBefore::new(identity.clone(), Some(read))
        .connect(connector.clone())
        .await;
    assert_eq!(failure, Err(ConnectFailure::PinChanged));
    assert_eq!(super::handshake::proofs(&connector), 0);
    assert_eq!(identity.pin().await.unwrap(), None);
}

/// What another connection wrote to the pin while this one opened stays:
/// this one adds only the recovery it followed. Here an address the person
/// gave meanwhile.
#[tokio::test]
async fn an_address_given_while_connecting_stays_with_the_recovery_followed() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let read = pin_of(&identity).await;
    give(&identity, OTHER_AT).await;
    let given = pin_of(&identity).await;
    recover(&hub).await;
    let keys = hub.pairing.keys().await.unwrap();
    let connected = ReadBefore::new(identity.clone(), Some(read))
        .connect(Arc::new(LoopbackHubConnector::to(hub.pairing.clone())))
        .await
        .unwrap();
    assert_eq!(connected.pin, followed(&given, &keys, 1));
    assert_eq!(pin_of(&identity).await, followed(&given, &keys, 1));
}

/// A generation floor raised on disk while the connection opened is the
/// floor its `Welcome` is checked against, and it stays: a hub below it is
/// refused as `generation-lower`.
#[tokio::test]
async fn a_generation_raised_on_disk_while_connecting_is_the_floor_kept() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let read = pin_of(&identity).await;
    let mut raised = read.clone();
    raised.generation = 5;
    identity.write_pin(&raised).await.unwrap();
    let failure = ReadBefore::new(identity.clone(), Some(read))
        .connect(Arc::new(LoopbackHubConnector::to(hub.pairing.clone())))
        .await;
    assert_eq!(
        failure,
        Err(ConnectFailure::Welcome(WelcomeRefused::GenerationLower))
    );
    assert_eq!(pin_of(&identity).await, raised);
}

/// The pin is written while the attempt is still held: nothing else on
/// the data folder can begin one until it is.
#[tokio::test]
async fn the_pin_is_written_before_the_attempt_is_let_go() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    recover(&hub).await;
    let watched = ReadBefore::new(identity.clone(), None);
    watched
        .connect(Arc::new(LoopbackHubConnector::to(hub.pairing.clone())))
        .await
        .unwrap();
    assert_eq!(
        *watched
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        [true]
    );
}

/// `pin` with lines this build doesn't know added, so its text is exactly
/// the most bytes a pin may have.
fn filled(pin: &HubPin) -> HubPin {
    let mut text = pin.to_text();
    let mut n = 0;
    while domain::fleet::MAX_PIN_BYTES - text.len() > 40 {
        text.push_str(&format!("x{n:07} = 1\n"));
        n += 1;
    }
    let rest = domain::fleet::MAX_PIN_BYTES - text.len();
    text.push_str(&format!("y = {}\n", "1".repeat(rest - 5)));
    HubPin::parse(&text).unwrap()
}

/// A recovery whose number would write a full pin past the most bytes is
/// refused before the machine proves anything, and the pin kept as it was:
/// here recovery 10, from a pin at recovery 9.
#[tokio::test]
async fn a_recovery_that_would_make_the_pin_too_long_isnt_followed() {
    let hub = hub(1);
    let identity = paired(&hub, 1).await;
    let before = pin_of(&identity).await;
    for _ in 0..9 {
        recover(&hub).await;
    }
    let keys = hub.pairing.keys().await.unwrap();
    let full = filled(&followed(&before, &keys, 9));
    identity.write_pin(&full).await.unwrap();
    recover(&hub).await;
    let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
    let failure = connecting(identity.clone(), connector.clone())
        .connect(agent_id(1), hostname(1), None)
        .await;
    assert_eq!(failure, Err(ConnectFailure::PinFull));
    assert_eq!(super::handshake::proofs(&connector), 0);
    assert_eq!(pin_of(&identity).await, full);
}

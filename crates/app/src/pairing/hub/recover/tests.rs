use domain::Timestamp;
use domain::fleet::{HubRecoveries, PublicKey};

use super::*;
use crate::fakes::{
    FakeClock, FakeSigning, FakeThisMachine, InMemoryIdentity, InMemoryKitViews, SeededRandom,
};

fn seed(byte: u8) -> SigningSeed {
    SigningSeed::from_bytes([byte; 32])
}

fn key_of(seed: &SigningSeed) -> PublicKey {
    FakeSigning.public_key(seed).unwrap()
}

fn user() -> OsUserName {
    OsUserName::parse("nick").unwrap()
}

/// A hub whose key files hold the hub key of seed 1 and the recovery key
/// of seed 2, and the recovery over its key files at `now`, on `machine`.
async fn hub_on(
    now: Timestamp,
    machine: Arc<FakeThisMachine>,
) -> (Arc<InMemoryIdentity>, HubRecovery) {
    let identity = Arc::new(InMemoryIdentity::default());
    identity.keep_seed(SeedFile::HubKey, seed(1)).await.unwrap();
    identity.keep_recovery_key(key_of(&seed(2))).await.unwrap();
    let recovery = HubRecovery::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(FakeClock::new(now)),
        Arc::new(InMemoryKitViews::default()),
        Arc::new(SeededRandom::new(7)),
        machine,
    );
    (identity, recovery)
}

/// As [`hub_on`], on the machine its data folder records.
async fn hub_at(now: Timestamp) -> (Arc<InMemoryIdentity>, HubRecovery) {
    hub_on(now, Arc::new(here().with_recorded("here"))).await
}

fn here() -> FakeThisMachine {
    FakeThisMachine::new(Some("here"))
}

fn the_time() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

async fn hub() -> (Arc<InMemoryIdentity>, HubRecovery) {
    hub_at(the_time()).await
}

/// The identifier `machine`'s data folder records.
fn recorded(machine: &FakeThisMachine) -> Option<String> {
    machine
        .recorded()
        .unwrap()
        .map(|identifier| identifier.as_str().to_owned())
}

/// On a machine its data folder doesn't record, as a hub copied from
/// another machine runs, the recovery records this machine's identifier
/// once it is done, so the hub's next start isn't in recovery mode
/// (decision 137).
#[tokio::test]
async fn a_recovery_on_another_machine_records_this_machines_identifier() {
    let machine = Arc::new(here().with_recorded("there"));
    let (_, recovery) = hub_on(the_time(), machine.clone()).await;
    let recovered = recovery
        .old_hub_gone()
        .recover(seed(2), user())
        .await
        .unwrap();
    assert_eq!(recovered.machine, MachineRecorded::Recorded);
    assert_eq!(recorded(&machine).as_deref(), Some("here"));
}

/// On the machine its data folder records, the recovery says so.
#[tokio::test]
async fn a_recovery_on_its_own_machine_records_nothing_new() {
    let machine = Arc::new(here().with_recorded("here"));
    let (_, recovery) = hub_on(the_time(), machine.clone()).await;
    let recovered = recovery.recover(seed(2), user()).await.unwrap();
    assert_eq!(recovered.machine, MachineRecorded::Already);
    assert_eq!(recorded(&machine).as_deref(), Some("here"));
}

/// The recovery tells whether this machine is another than its data
/// folder records, which `hub-recover` asks about before it reads the
/// seed; a data folder that records none is no other's (decision 137).
#[tokio::test]
async fn the_recovery_tells_whether_it_runs_on_another_machine() {
    for (recorded, elsewhere) in [(Some("there"), true), (Some("here"), false), (None, false)] {
        let machine = match recorded {
            Some(recorded) => here().with_recorded(recorded),
            None => here(),
        };
        let (_, recovery) = hub_on(the_time(), Arc::new(machine)).await;
        assert_eq!(recovery.elsewhere(), Ok(elsewhere), "{recorded:?}");
    }
}

/// On another machine than its data folder records, the recovery changes
/// nothing until the person said the old hub is stopped or gone: two hubs
/// with one data folder would both grant (decision 137).
#[tokio::test]
async fn on_another_machine_nothing_changes_until_the_old_hub_is_said_gone() {
    let machine = Arc::new(here().with_recorded("there"));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::OldHubNotGone)
    );
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert!(identity.recoveries().await.unwrap().last().is_none());
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
}

/// A recorded identifier that can't be read refuses the recovery as an
/// unread identifier does: the question can't be told, so no seed is read
/// and nothing is recorded (decision 137).
#[tokio::test]
async fn a_recorded_identifier_that_cant_be_read_is_refused_before_anything_changes() {
    let machine = Arc::new(here().with_recorded("there"));
    let refused = MachineError {
        detail: "machine-identifier holds no machine identifier".to_owned(),
    };
    machine.refuse_recorded(Some(refused.clone()));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    assert_eq!(
        recovery.elsewhere(),
        Err(RecoverRefused::MachineUnread(refused.clone()))
    );
    assert_eq!(
        recovery.old_hub_gone().recover(seed(2), user()).await.err(),
        Some(RecoverRefused::MachineUnread(refused))
    );
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert!(identity.recoveries().await.unwrap().last().is_none());
    machine.refuse_recorded(None);
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
}

/// A machine whose identifier can't be read is refused before anything
/// changes: the recovery couldn't end its recovery mode (decision 137).
#[tokio::test]
async fn a_machine_whose_identifier_cant_be_read_is_refused_before_anything_changes() {
    let machine = Arc::new(FakeThisMachine::new(None).with_recorded("there"));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    assert!(matches!(
        recovery.elsewhere(),
        Err(RecoverRefused::MachineUnread(_))
    ));
    assert!(matches!(
        recovery.old_hub_gone().recover(seed(2), user()).await,
        Err(RecoverRefused::MachineUnread(_))
    ));
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert!(identity.recoveries().await.unwrap().last().is_none());
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
}

/// A recovery cut short once it was kept, before its files were in
/// place, records no identifier: the hub copied from another machine
/// stays in recovery mode, never one that records this machine without a
/// recovery handover in place (decision 137).
#[tokio::test]
async fn a_recovery_cut_short_records_no_identifier() {
    let machine = Arc::new(here().with_recorded("there"));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    identity.refuse_promote(Some(IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    assert!(matches!(
        recovery.old_hub_gone().recover(seed(2), user()).await,
        Err(RecoverRefused::KeptNotFinished(_))
    ));
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
}

/// An identifier that can't be recorded once the recovery is done leaves
/// the recovery done, and says so.
#[tokio::test]
async fn an_identifier_that_cant_be_recorded_is_said_once_the_recovery_is_done() {
    let machine = Arc::new(here().with_recorded("there"));
    let refused = MachineError {
        detail: "the disk is full".to_owned(),
    };
    machine.refuse_record(Some(refused.clone()));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    let recovered = recovery
        .old_hub_gone()
        .recover(seed(2), user())
        .await
        .unwrap();
    assert_eq!(recovered.machine, MachineRecorded::Failed(refused));
    assert_eq!(recovered.kit.recovery_number, 1);
    assert!(identity.recoveries().await.unwrap().last().is_some());
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
}

/// After an identifier that couldn't be recorded, a second recovery on the
/// same machine, with the seed of the kit the first one made, records it:
/// the way out `hub-recover` names, so the hub's next start isn't in
/// recovery mode (decision 137, as amended).
#[tokio::test]
async fn a_second_recovery_with_the_new_seed_records_the_identifier_the_first_couldnt() {
    let machine = Arc::new(here().with_recorded("there"));
    machine.refuse_record(Some(MachineError {
        detail: "the disk is full".to_owned(),
    }));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    let recovery = recovery.old_hub_gone();
    let first = recovery.recover(seed(2), user()).await.unwrap();
    assert!(matches!(first.machine, MachineRecorded::Failed(_)));
    machine.refuse_record(None);
    let new_seed = identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    let second = recovery.recover(new_seed, user()).await.unwrap();
    assert_eq!(second.machine, MachineRecorded::Recorded);
    assert_eq!(second.kit.recovery_number, 2);
    assert_eq!(recorded(&machine).as_deref(), Some("here"));
}

/// After a recovery cut short on another machine, a second recovery with
/// the seed it handed over to finishes the first and records the
/// identifier, as `cli-hub-recover-kept-not-finished-elsewhere` says.
#[tokio::test]
async fn a_second_recovery_after_one_cut_short_on_another_machine_records_the_identifier() {
    let machine = Arc::new(here().with_recorded("there"));
    let (identity, recovery) = hub_on(the_time(), machine.clone()).await;
    let recovery = recovery.old_hub_gone();
    identity.refuse_promote(Some(IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    assert!(matches!(
        recovery.recover(seed(2), user()).await,
        Err(RecoverRefused::KeptNotFinished(_))
    ));
    identity.refuse_promote(None);
    assert_eq!(recorded(&machine).as_deref(), Some("there"));
    let handed_over = identity
        .staged_seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    let second = recovery.recover(handed_over, user()).await.unwrap();
    assert_eq!(second.machine, MachineRecorded::Recorded);
    assert_eq!(recorded(&machine).as_deref(), Some("here"));
}

async fn hub_seed(identity: &InMemoryIdentity) -> Option<[u8; 32]> {
    identity
        .seed(SeedFile::HubKey)
        .await
        .unwrap()
        .map(|seed| *seed.expose())
}

/// The fingerprint shown for a seed is the one of the recovery key it
/// makes, as its kit shows it.
#[tokio::test]
async fn the_fingerprint_shown_is_the_seeds_recovery_keys() {
    let (_, recovery) = hub().await;
    assert_eq!(
        recovery.fingerprint(&seed(2)),
        Ok(Fingerprint::of_key(&key_of(&seed(2))))
    );
    assert_ne!(
        recovery.fingerprint(&seed(3)),
        recovery.fingerprint(&seed(2))
    );
}

/// The hub keys the recoveries `identity` keeps replaced, oldest first.
async fn replaced_keys(identity: &InMemoryIdentity) -> Vec<PublicKey> {
    let kept = identity.recoveries().await.unwrap();
    kept.replaced_hub_keys().map(|(key, _)| *key).collect()
}

/// A recovery keeps the public half of the hub key it replaces beside it,
/// so the floors that key signed still prove a lease (decision 194).
#[tokio::test]
async fn a_recovery_keeps_the_hub_key_it_replaces() {
    let (identity, recovery) = hub().await;
    let recovered = recovery.recover(seed(2), user()).await.unwrap();
    assert!(recovered.replaced_hub_key_known);
    assert_eq!(replaced_keys(&identity).await, [key_of(&seed(1))]);
}

/// A recovery whose `hub-key` is gone, as a lost key's is, still recovers
/// the hub, keeps no replaced key and says so: the floors it signed prove
/// nothing.
#[tokio::test]
async fn a_recovery_of_a_lost_hub_key_keeps_no_replaced_key() {
    let (identity, recovery) = hub().await;
    identity.lose_seed(SeedFile::HubKey);
    let recovered = recovery.recover(seed(2), user()).await.unwrap();
    assert_eq!(recovered.kit.recovery_number, 1);
    assert!(!recovered.replaced_hub_key_known);
    assert_eq!(replaced_keys(&identity).await, []);
}

/// A later recovery of a lost `hub-key` replaced the key the recovery
/// before handed over to, which the hub knows: its floors still prove.
#[tokio::test]
async fn a_later_recovery_of_a_lost_hub_key_knows_the_key_it_replaced() {
    let (identity, recovery) = hub().await;
    let first = recovery.recover(seed(2), user()).await.unwrap();
    let handed_over = identity
        .seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    let first_new = identity
        .recoveries()
        .await
        .unwrap()
        .last()
        .unwrap()
        .new_hub_key;
    identity.lose_seed(SeedFile::HubKey);
    let second = recovery.recover(handed_over, user()).await.unwrap();
    assert!(first.replaced_hub_key_known);
    assert!(second.replaced_hub_key_known);
    assert_eq!(
        replaced_keys(&identity).await,
        [key_of(&seed(1)), first_new]
    );
}

/// A `hub-key` that is damaged, or that others can read, is a key the
/// recovery is for: the hub is recovered without it, and says so.
#[tokio::test]
async fn a_recovery_of_a_damaged_or_exposed_hub_key_goes_ahead_without_it() {
    for error in [
        IdentityError::Damaged {
            file: KeyFile::HubKey,
        },
        IdentityError::Exposed {
            file: KeyFile::HubKey,
            mode: 0o644,
        },
    ] {
        let (identity, recovery) = hub().await;
        identity.refuse_seed(SeedFile::HubKey, Some(error.clone()));
        let recovered = recovery.recover(seed(2), user()).await.unwrap();
        assert_eq!(recovered.kit.recovery_number, 1, "{error:?}");
        assert!(!recovered.replaced_hub_key_known, "{error:?}");
        assert_eq!(replaced_keys(&identity).await, [], "{error:?}");
    }
}

/// A `hub-key` the operating system wouldn't read is refused before
/// anything changes: the person can run the recovery again, and then it
/// keeps the key.
#[tokio::test]
async fn a_hub_key_that_cant_be_read_now_refuses_the_recovery_and_changes_nothing() {
    let (identity, recovery) = hub().await;
    let unavailable = IdentityError::Unavailable {
        file: KeyFile::HubKey,
        detail: "busy".to_owned(),
    };
    identity.refuse_seed(SeedFile::HubKey, Some(unavailable.clone()));
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::Hub(HubPairingError::Identity(unavailable)))
    );
    identity.refuse_seed(SeedFile::HubKey, None);
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert!(recovery.recover(seed(2), user()).await.is_ok());
    assert_eq!(replaced_keys(&identity).await, [key_of(&seed(1))]);
}

/// A seed staged by a recovery cut short before it was kept is no
/// recovery: the hub's next start deletes it and keeps its keys.
#[tokio::test]
async fn a_seed_staged_for_no_recovery_kept_is_deleted() {
    let (identity, _) = hub().await;
    identity
        .stage_seed(SeedFile::HubKey, &seed(9))
        .await
        .unwrap();
    identity
        .stage_seed(SeedFile::RecoverySeed, &seed(10))
        .await
        .unwrap();
    finish_recovery(identity.as_ref(), &FakeSigning)
        .await
        .unwrap();
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert!(
        identity
            .seed(SeedFile::RecoverySeed)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(identity.recovery_key().await, Ok(Some(key_of(&seed(2)))));
    for file in [SeedFile::HubKey, SeedFile::RecoverySeed] {
        assert!(
            identity.staged_seed(file).await.unwrap().is_none(),
            "{file:?}"
        );
    }
}

/// A recovery cut short once it was kept is finished by the next
/// `hub-recover` before it stages its own seeds, so the next recovery
/// follows it, from the recovery seed it handed over to.
#[tokio::test]
async fn a_later_recovery_finishes_one_cut_short_first() {
    let (identity, recovery) = hub().await;
    identity.refuse_promote(Some(IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::KeptNotFinished(HubPairingError::Identity(
            IdentityError::Damaged {
                file: KeyFile::HubKey,
            }
        )))
    );
    identity.refuse_promote(None);
    let first = identity.recoveries().await.unwrap().last().unwrap().clone();
    let handed_over = identity
        .staged_seed(SeedFile::RecoverySeed)
        .await
        .unwrap()
        .unwrap();
    let kit = recovery.recover(handed_over, user()).await.unwrap().kit;
    let kept = identity.recoveries().await.unwrap();
    let numbers: Vec<u32> = kept.as_slice().iter().map(|kept| kept.number).collect();
    assert_eq!(numbers, [1, 2]);
    let second = kept.last().unwrap();
    assert_eq!(second.old_recovery_key, first.new_recovery_key);
    assert_eq!(kit.recovery_number, 2);
    assert_eq!(
        hub_seed(&identity)
            .await
            .map(|bytes| key_of(&SigningSeed::from_bytes(bytes))),
        Some(second.new_hub_key)
    );
    assert_eq!(
        identity.recovery_key().await,
        Ok(Some(second.new_recovery_key))
    );
    for file in [SeedFile::HubKey, SeedFile::RecoverySeed] {
        assert!(
            identity.staged_seed(file).await.unwrap().is_none(),
            "{file:?}"
        );
    }
}

/// A recovery cut short once it was kept is finished by the next one,
/// which then checks its seed against the recovery key it handed over to.
#[tokio::test]
async fn a_recovery_finishes_one_cut_short_before_it_checks_the_seed() {
    let (identity, recovery) = hub().await;
    identity.refuse_promote(Some(IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    assert!(recovery.recover(seed(2), user()).await.is_err());
    identity.refuse_promote(None);
    let first = identity.recoveries().await.unwrap().last().unwrap().clone();
    let refused = recovery.recover(seed(2), user()).await;
    assert_eq!(
        refused.err(),
        Some(RecoverRefused::WrongSeed {
            seed: Fingerprint::of_key(&key_of(&seed(2))),
            kept: Fingerprint::of_key(&first.new_recovery_key),
        })
    );
    assert_eq!(
        hub_seed(&identity)
            .await
            .map(|bytes| key_of(&SigningSeed::from_bytes(bytes))),
        Some(first.new_hub_key)
    );
}

#[tokio::test]
async fn a_hub_with_no_recovery_key_is_refused() {
    let identity = Arc::new(InMemoryIdentity::default());
    let recovery = HubRecovery::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(InMemoryKitViews::default()),
        Arc::new(SeededRandom::new(7)),
        Arc::new(here().with_recorded("here")),
    );
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::NoRecoveryKey)
    );
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
}

/// A clock before 1970 makes no statement, and changes nothing.
#[tokio::test]
async fn a_clock_before_the_epoch_is_refused() {
    let (identity, recovery) = hub_at(Timestamp::from_second(-1).unwrap()).await;
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::ClockBeforeEpoch)
    );
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
}

/// A hub whose recovery number is at the most it holds can't be recovered
/// again, and is left as it is.
#[tokio::test]
async fn the_last_recovery_number_is_refused() {
    let (identity, recovery) = hub().await;
    let signature = domain::fleet::Signature::from_bytes([1; 64]).unwrap();
    let last = Recovery {
        number: u32::MAX,
        made_at: EpochSeconds::from_seconds(1),
        old_recovery_key: key_of(&seed(4)),
        new_recovery_key: key_of(&seed(2)),
        new_hub_key: key_of(&seed(1)),
        handover_signature: signature,
        rotation_signature: signature,
    };
    let kept = HubRecoveries::default().with(last, None).unwrap();
    identity.write_recoveries(&kept).await.unwrap();
    assert_eq!(
        recovery.recover(seed(2), user()).await.err(),
        Some(RecoverRefused::NumberExhausted)
    );
    assert_eq!(identity.recoveries().await, Ok(kept));
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
}

/// A view of the new kit that can't be recorded shows no kit, and the
/// recovery isn't made.
#[tokio::test]
async fn a_kit_whose_view_cant_be_recorded_makes_no_recovery() {
    let identity = Arc::new(InMemoryIdentity::default());
    identity.keep_seed(SeedFile::HubKey, seed(1)).await.unwrap();
    identity.keep_recovery_key(key_of(&seed(2))).await.unwrap();
    let views = Arc::new(InMemoryKitViews::default());
    views.refuse_writes(Some(crate::ports::KitViewsError::Damaged));
    let recovery = HubRecovery::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        views,
        Arc::new(SeededRandom::new(7)),
        Arc::new(here().with_recorded("here")),
    );
    assert!(matches!(
        recovery.recover(seed(2), user()).await,
        Err(RecoverRefused::Hub(HubPairingError::KitViews(_)))
    ));
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
}

mod kit;

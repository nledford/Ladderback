//! `hub-recover` onto an empty data folder from the Recovery Kit (§16,
//! decision 185): what counts as empty, the number's room, the checks
//! before anything changes, and the hold written before the recovery is
//! kept.

use domain::fleet::{
    AgentRecord, AgentStatus, Hostname, HubRecoveries, RecoveryHold, TypedFingerprint,
};
use domain::{AgentId, Uuid};

use super::*;
use crate::fakes::InMemoryAgentRegistry;

/// An empty data folder: no key file and no database, on a machine whose
/// folder records no identifier.
fn empty_folder() -> (Arc<InMemoryIdentity>, Arc<FakeThisMachine>, HubRecovery) {
    let identity = Arc::new(InMemoryIdentity::default());
    let machine = Arc::new(here());
    let recovery = HubRecovery::new(
        identity.clone(),
        Arc::new(FakeSigning),
        Arc::new(FakeClock::new(the_time())),
        Arc::new(InMemoryKitViews::default()),
        Arc::new(SeededRandom::new(7)),
        machine.clone(),
    );
    (identity, machine, recovery)
}

/// The kit of the recovery key of seed 9, which shows `number`, its
/// fingerprint typed as the person types it.
fn kit(number: u32) -> KitClaim {
    KitClaim {
        number,
        fingerprint: typed(&Fingerprint::of_key(&key_of(&seed(9))).to_string()),
    }
}

/// `text` typed from the kit as the fingerprint.
fn typed(text: &str) -> KitFingerprint {
    KitFingerprint::Typed(TypedFingerprint::parse(text).unwrap())
}

fn agent() -> AgentRecord {
    AgentRecord {
        agent_id: AgentId::from_uuid(Uuid::from_u128(1)),
        key: key_of(&seed(30)),
        hostname: Hostname::parse("laptop").unwrap(),
        status: AgentStatus::Approved { at: the_time() },
        counter: 1,
        last_seen: the_time(),
        zone: None,
        version: None,
    }
}

/// Fails unless the data folder holds no recovery, no hold and no hub key,
/// and records no identifier.
async fn nothing_kept(identity: &InMemoryIdentity, machine: &FakeThisMachine) {
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
    assert_eq!(identity.recovery_hold().await, Ok(None));
    assert_eq!(hub_seed(identity).await, None);
    assert_eq!(identity.recovery_key().await, Ok(None));
    assert_eq!(recorded(machine), None);
}

/// The number a kit's recovery takes is one above the kit's, while at
/// least [`MIN_NUMBERS_LEFT`] stay above it; one that leaves fewer, or
/// none at all, is refused, naming the highest number taken.
#[test]
fn a_kits_number_must_leave_room_above_its_recovery() {
    let most = u32::MAX - MIN_NUMBERS_LEFT - 1;
    assert_eq!(kit_recovery_number(0), Ok(1));
    assert_eq!(kit_recovery_number(2), Ok(3));
    assert_eq!(kit_recovery_number(most), Ok(u32::MAX - MIN_NUMBERS_LEFT));
    for typed in [most + 1, most + 2, u32::MAX - 1, u32::MAX] {
        assert_eq!(
            kit_recovery_number(typed),
            Err(RecoverRefused::NumberTooHigh { most }),
            "{typed}"
        );
    }
}

/// A folder with no key file and no database is empty; one with a hub's
/// keys and a registry never used holds unused keys; one whose registry
/// was used, or that keeps a recovery, is used (decision 185, "What
/// counts as empty").
#[tokio::test]
async fn what_the_data_folder_holds_decides_the_path() {
    let (_, _, recovery) = empty_folder();
    assert_eq!(recovery.folder().await, Ok(Folder::Empty));

    let (_, recovery) = hub().await;
    let registry = Arc::new(InMemoryAgentRegistry::new());
    let recovery = recovery.with_registry(registry.clone());
    assert_eq!(
        recovery.folder().await,
        Ok(Folder::Unused {
            recovery_key: Fingerprint::of_key(&key_of(&seed(2)))
        })
    );
    registry.hold(agent());
    assert_eq!(recovery.folder().await, Ok(Folder::Used));

    let (_, _, recovery) = empty_folder();
    let registry = Arc::new(InMemoryAgentRegistry::new());
    registry.hold(agent());
    let recovery = recovery.with_registry(registry);
    assert_eq!(recovery.folder().await, Ok(Folder::Used), "no key file");

    let (identity, _, recovery) = empty_folder();
    let address = domain::fleet::HubAddress::parse("https://hub.example:9898").unwrap();
    let pin = domain::fleet::HubPin::new(
        key_of(&seed(40)),
        domain::fleet::TokenTls::Ca,
        key_of(&seed(41)),
        address,
    );
    identity.write_pin(&pin).await.unwrap();
    assert_eq!(
        recovery.folder().await,
        Ok(Folder::Used),
        "a paired machine's"
    );

    let (identity_once, once) = hub().await;
    once.recover(seed(2), user()).await.unwrap();
    assert!(identity_once.recoveries().await.unwrap().last().is_some());
    assert_eq!(once.folder().await, Ok(Folder::Used), "a kept recovery");
}

/// On an empty data folder the recovery takes the kit's number plus one,
/// is signed by the seed's recovery key, writes a hold of 7 days and an
/// hour that hasn't run, made at the recovery, puts new keys in place and
/// records this machine.
#[tokio::test]
async fn a_recovery_from_the_kit_takes_its_number_plus_one_and_holds() {
    let (identity, machine, recovery) = empty_folder();
    let recovered = recovery
        .old_hub_gone()
        .recover_from_kit(seed(9), kit(2), user())
        .await
        .unwrap();
    assert_eq!(recovered.kit.recovery_number, 3);
    assert_eq!(recovered.machine, MachineRecorded::Recorded);
    assert_eq!(recorded(&machine).as_deref(), Some("here"));
    let kept = identity.recoveries().await.unwrap();
    let last = kept.last().expect("a recovery kept");
    assert_eq!(last.number, 3);
    assert_eq!(last.old_recovery_key, key_of(&seed(9)));
    assert_eq!(
        identity.recovery_key().await,
        Ok(Some(last.new_recovery_key))
    );
    let hub_key = hub_seed(&identity).await.expect("a hub key");
    assert_eq!(key_of(&SigningSeed::from_bytes(hub_key)), last.new_hub_key);
    assert_eq!(
        identity.recovery_hold().await,
        Ok(Some(RecoveryHold::new(the_time())))
    );
}

/// A hub that started on the new disk and was never used has its unused
/// keys replaced by the kit's recovery.
#[tokio::test]
async fn a_recovery_from_the_kit_replaces_an_unused_hubs_keys() {
    let (identity, recovery) = hub().await;
    let recovery = recovery
        .with_registry(Arc::new(InMemoryAgentRegistry::new()))
        .old_hub_gone();
    let recovered = recovery
        .recover_from_kit(seed(9), kit(2), user())
        .await
        .unwrap();
    assert_eq!(recovered.kit.recovery_number, 3);
    assert_ne!(hub_seed(&identity).await, Some([1; 32]), "a new hub key");
    let last = identity
        .recoveries()
        .await
        .unwrap()
        .last()
        .cloned()
        .unwrap();
    assert_eq!(
        identity.recovery_key().await,
        Ok(Some(last.new_recovery_key))
    );
    assert_ne!(last.new_recovery_key, key_of(&seed(2)));
}

/// The kit's path asks, always, whether the old hub is stopped or gone:
/// without it nothing changes, even on an empty data folder that records
/// no machine (decision 185, item 1).
#[tokio::test]
async fn a_recovery_from_the_kit_waits_for_the_old_hub_said_gone() {
    let (identity, machine, recovery) = empty_folder();
    assert_eq!(
        recovery
            .recover_from_kit(seed(9), kit(2), user())
            .await
            .err(),
        Some(RecoverRefused::OldHubNotGone)
    );
    nothing_kept(&identity, &machine).await;
}

/// A fingerprint typed from the kit that isn't the seed's key's changes
/// nothing, and the refusal names the seed's; one typed in small letters
/// without hyphens is the same fingerprint.
#[tokio::test]
async fn a_fingerprint_that_isnt_the_seeds_changes_nothing() {
    let (identity, machine, recovery) = empty_folder();
    let claim = KitClaim {
        number: 2,
        fingerprint: typed(&Fingerprint::of_key(&key_of(&seed(8))).to_string()),
    };
    assert_eq!(
        recovery
            .old_hub_gone()
            .recover_from_kit(seed(9), claim, user())
            .await
            .err(),
        Some(RecoverRefused::FingerprintMismatch {
            seed: Fingerprint::of_key(&key_of(&seed(9)))
        })
    );
    nothing_kept(&identity, &machine).await;

    let (_, _, recovery) = empty_folder();
    let small = Fingerprint::of_key(&key_of(&seed(9)))
        .to_string()
        .to_lowercase()
        .replace('-', "");
    let claim = KitClaim {
        number: 2,
        fingerprint: typed(&small),
    };
    assert!(
        recovery
            .old_hub_gone()
            .recover_from_kit(seed(9), claim, user())
            .await
            .is_ok()
    );
}

/// A fingerprint the person confirmed at the terminal goes ahead.
#[tokio::test]
async fn a_fingerprint_confirmed_at_the_terminal_goes_ahead() {
    let (_, _, recovery) = empty_folder();
    let claim = KitClaim {
        number: 0,
        fingerprint: KitFingerprint::Confirmed,
    };
    let recovered = recovery
        .old_hub_gone()
        .recover_from_kit(seed(9), claim, user())
        .await
        .unwrap();
    assert_eq!(recovered.kit.recovery_number, 1);
}

/// A number that leaves too little room above it changes nothing.
#[tokio::test]
async fn a_number_too_high_changes_nothing() {
    let (identity, machine, recovery) = empty_folder();
    assert_eq!(
        recovery
            .old_hub_gone()
            .recover_from_kit(seed(9), kit(u32::MAX), user())
            .await
            .err(),
        Some(RecoverRefused::NumberTooHigh {
            most: u32::MAX - MIN_NUMBERS_LEFT - 1
        })
    );
    nothing_kept(&identity, &machine).await;
}

/// A data folder whose registry was used doesn't take the kit's path: its
/// keys and recoveries are as they were.
#[tokio::test]
async fn a_used_folder_is_refused_the_kits_path() {
    let (identity, recovery) = hub().await;
    let registry = Arc::new(InMemoryAgentRegistry::new());
    registry.hold(agent());
    let refused = recovery
        .with_registry(registry)
        .old_hub_gone()
        .recover_from_kit(seed(9), kit(2), user())
        .await;
    assert_eq!(refused.err(), Some(RecoverRefused::FolderUsed));
    assert_eq!(hub_seed(&identity).await, Some([1; 32]));
    assert_eq!(identity.recovery_key().await, Ok(Some(key_of(&seed(2)))));
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
    assert_eq!(identity.recovery_hold().await, Ok(None));
}

/// A recovery cut short after it was kept is finished before the kit's
/// path checks the folder, which is then used: the refusal says the
/// earlier recovery is now complete, not that nothing changed.
#[tokio::test]
async fn a_recovery_cut_short_is_finished_and_said_so() {
    let (identity, recovery) = hub().await;
    identity.refuse_promote(Some(IdentityError::Damaged {
        file: KeyFile::HubKey,
    }));
    assert!(matches!(
        recovery.recover(seed(2), user()).await,
        Err(RecoverRefused::KeptNotFinished(_))
    ));
    identity.refuse_promote(None);
    let first = identity.recoveries().await.unwrap().last().unwrap().clone();
    let refused = recovery
        .old_hub_gone()
        .recover_from_kit(seed(9), kit(2), user())
        .await;
    assert_eq!(refused.err(), Some(RecoverRefused::EarlierRecoveryFinished));
    assert_eq!(
        identity.recovery_key().await,
        Ok(Some(first.new_recovery_key))
    );
    for file in [SeedFile::HubKey, SeedFile::RecoverySeed] {
        assert!(
            identity.staged_seed(file).await.unwrap().is_none(),
            "{file:?}"
        );
    }
}

/// A used data folder with no recovery to finish is refused as used,
/// with nothing changed.
#[tokio::test]
async fn a_used_folder_with_nothing_to_finish_is_refused_as_used() {
    let (identity, recovery) = hub().await;
    recovery.recover(seed(2), user()).await.unwrap();
    let kept = identity.recoveries().await.unwrap();
    let key = identity.recovery_key().await.unwrap();
    let refused = recovery
        .old_hub_gone()
        .recover_from_kit(seed(9), kit(2), user())
        .await;
    assert_eq!(refused.err(), Some(RecoverRefused::FolderUsed));
    assert_eq!(identity.recoveries().await, Ok(kept));
    assert_eq!(identity.recovery_key().await, Ok(key));
}

/// A used data folder takes the stored key's path, which needs a recovery
/// key: the folder holds one, or keeps a recovery whose new key becomes
/// one once it is finished. One with neither, as a paired machine's, is
/// refused before the seed is read (decision 185).
#[tokio::test]
async fn a_folder_holds_a_recovery_key_or_a_recovery_that_makes_one() {
    let (_, _, recovery) = empty_folder();
    assert_eq!(recovery.holds_recovery_key().await, Ok(false));

    let (identity, recovery) = hub().await;
    assert_eq!(recovery.holds_recovery_key().await, Ok(true));
    recovery.recover(seed(2), user()).await.unwrap();
    let (kept_only, _, recovery) = empty_folder();
    kept_only
        .write_recoveries(&identity.recoveries().await.unwrap())
        .await
        .unwrap();
    assert_eq!(
        recovery.holds_recovery_key().await,
        Ok(true),
        "a kept recovery alone"
    );
}

/// The hold is written before the recovery is kept: a hold that can't be
/// written keeps no recovery and records no machine, and its staged seeds
/// are deleted by the next recovery (I1; decision 185).
#[tokio::test]
async fn a_hold_that_cant_be_written_keeps_no_recovery() {
    let (identity, machine, recovery) = empty_folder();
    identity.refuse_hold(Some(IdentityError::Unavailable {
        file: KeyFile::HubRecoveryHold,
        detail: "the disk is full".to_owned(),
    }));
    let refused = recovery
        .old_hub_gone()
        .recover_from_kit(seed(9), kit(2), user())
        .await;
    assert!(
        matches!(
            refused,
            Err(RecoverRefused::Hub(HubPairingError::Identity(
                IdentityError::Unavailable { .. }
            )))
        ),
        "{refused:?}"
    );
    identity.refuse_hold(None);
    nothing_kept(&identity, &machine).await;
}

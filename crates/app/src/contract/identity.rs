//! The `Identity` port's contract (§7.1; §16, decision 120, "The hub key"
//! and "A copied data folder"): what the hub and its agents rely on of
//! their key files, whichever implementation keeps them. The real adapter's
//! own tests add what only files have: permissions, the text on disk, a
//! damaged file, a second process.

use domain::fleet::{
    ConnectionCounter, EpochSeconds, Fingerprint, HubAddress, HubPin, HubRecoveries, PublicKey,
    Recovery, RecoveryHold, SeedFile, Signature, SigningSeed, TlsKey, TokenTls,
};

use crate::ports::{Identity, IdentityError};

/// `fresh` keeps no key file yet.
pub async fn run(fresh: &dyn Identity) {
    nothing_is_kept_at_first(fresh).await;
    a_seed_once_kept_is_never_replaced(fresh).await;
    each_seed_file_is_its_own(fresh).await;
    a_forgotten_recovery_seed_is_gone(fresh).await;
    a_recovery_key_once_kept_is_never_replaced(fresh).await;
    a_tls_key_once_kept_is_never_replaced(fresh).await;
    a_pin_is_replaced_whole(fresh).await;
    a_pin_keeps_its_recovery_lines(fresh).await;
    a_forgotten_pin_is_gone(fresh).await;
    each_attempt_takes_the_next_counter(fresh).await;
    one_attempt_holds_the_counter_at_a_time(fresh).await;
    a_new_agent_key_replaces_the_kept_one(fresh).await;
    a_staged_seed_waits_beside_its_file(fresh).await;
    a_recovery_replaces_the_recovery_key(fresh).await;
    recoveries_are_replaced_whole(fresh).await;
    a_recovery_hold_is_replaced_whole(fresh).await;
}

fn seed(byte: u8) -> SigningSeed {
    SigningSeed::from_bytes([byte; 32])
}

/// A new agent key replaces the one kept, each time, and leaves the other
/// seeds as they are.
async fn a_new_agent_key_replaces_the_kept_one(identity: &dyn Identity) {
    let hub = exposed(&identity.seed(SeedFile::HubKey).await);
    let recovery = exposed(&identity.seed(SeedFile::RecoverySeed).await);
    assert_eq!(
        exposed(&identity.seed(SeedFile::AgentKey).await),
        Some([1; 32])
    );
    for byte in [6, 7] {
        assert_eq!(identity.renew_agent_key(seed(byte)).await, Ok(()));
        assert_eq!(
            exposed(&identity.seed(SeedFile::AgentKey).await),
            Some([byte; 32]),
            "the new agent key is the one kept"
        );
    }
    assert_eq!(exposed(&identity.seed(SeedFile::HubKey).await), hub);
    assert_eq!(
        exposed(&identity.seed(SeedFile::RecoverySeed).await),
        recovery
    );
}

/// RFC 8032 §7.1's keys of tests 1 and 2; `None`, after a failed
/// assertion, if the domain refuses one.
fn keys() -> Option<(PublicKey, PublicKey)> {
    let first =
        PublicKey::from_hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let second =
        PublicKey::from_hex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c");
    assert!(
        first.is_ok() && second.is_ok(),
        "RFC 8032's keys: {first:?}, {second:?}"
    );
    first.ok().zip(second.ok())
}

fn tls_key(byte: u8) -> Option<TlsKey> {
    let key = TlsKey::from_der(vec![byte; 138]);
    assert!(key.is_ok(), "a TLS key of 138 bytes");
    key.ok()
}

fn pin(generation: u64) -> Option<HubPin> {
    let address = HubAddress::parse("https://hub.example:9898");
    assert!(address.is_ok(), "a hub address");
    let ((hub_key, recovery_key), address) = keys().zip(address.ok())?;
    let mut pin = HubPin::new(
        hub_key,
        TokenTls::Pinned(Fingerprint::from_digest([0x5a; 32])),
        recovery_key,
        address,
    );
    pin.generation = generation;
    Some(pin)
}

/// The seed's bytes, or `None` for no seed, and after a failed assertion
/// for an error.
fn exposed(seed: &Result<Option<SigningSeed>, IdentityError>) -> Option<[u8; 32]> {
    assert!(seed.is_ok(), "the seed couldn't be read: {seed:?}");
    seed.as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map(|seed| *seed.expose())
}

async fn nothing_is_kept_at_first(fresh: &dyn Identity) {
    for file in SeedFile::ALL {
        assert_eq!(exposed(&fresh.seed(file).await), None, "{file:?}");
    }
    assert_eq!(fresh.recovery_key().await, Ok(None));
    assert!(matches!(fresh.tls_key().await, Ok(None)));
    assert_eq!(fresh.pin().await, Ok(None));
}

async fn a_seed_once_kept_is_never_replaced(identity: &dyn Identity) {
    let kept = identity.keep_seed(SeedFile::AgentKey, seed(1)).await;
    assert_eq!(kept.map(|seed| *seed.expose()), Ok([1; 32]));
    assert_eq!(
        exposed(&identity.seed(SeedFile::AgentKey).await),
        Some([1; 32])
    );
    let again = identity.keep_seed(SeedFile::AgentKey, seed(2)).await;
    assert_eq!(
        again.map(|seed| *seed.expose()),
        Ok([1; 32]),
        "the seed found is answered, not the one given"
    );
    assert_eq!(
        exposed(&identity.seed(SeedFile::AgentKey).await),
        Some([1; 32]),
        "and it is still the one kept"
    );
}

async fn each_seed_file_is_its_own(identity: &dyn Identity) {
    let hub = identity.keep_seed(SeedFile::HubKey, seed(3)).await;
    assert_eq!(hub.map(|seed| *seed.expose()), Ok([3; 32]));
    assert_eq!(
        identity.recovery_seed_made().await,
        Ok(None),
        "keeping another key makes no recovery seed"
    );
    let recovery = identity.keep_seed(SeedFile::RecoverySeed, seed(4)).await;
    assert_eq!(recovery.map(|seed| *seed.expose()), Ok([4; 32]));
    for (file, byte) in [
        (SeedFile::AgentKey, 1),
        (SeedFile::HubKey, 3),
        (SeedFile::RecoverySeed, 4),
    ] {
        assert_eq!(
            exposed(&identity.seed(file).await),
            Some([byte; 32]),
            "{file:?}"
        );
    }
}

/// A kept recovery seed tells when it was kept, and a forgotten one
/// doesn't, as the Recovery Kit's 7 days in a browser count from it.
async fn a_forgotten_recovery_seed_is_gone(identity: &dyn Identity) {
    assert!(
        matches!(identity.recovery_seed_made().await, Ok(Some(_))),
        "a kept recovery seed tells when it was made"
    );
    assert_eq!(identity.forget_recovery_seed().await, Ok(()));
    assert_eq!(exposed(&identity.seed(SeedFile::RecoverySeed).await), None);
    assert_eq!(identity.recovery_seed_made().await, Ok(None));
    assert_eq!(
        identity.forget_recovery_seed().await,
        Ok(()),
        "forgetting none is done"
    );
    for (file, byte) in [(SeedFile::AgentKey, 1), (SeedFile::HubKey, 3)] {
        assert_eq!(
            exposed(&identity.seed(file).await),
            Some([byte; 32]),
            "{file:?}"
        );
    }
    let new = identity.keep_seed(SeedFile::RecoverySeed, seed(5)).await;
    assert_eq!(
        new.map(|seed| *seed.expose()),
        Ok([5; 32]),
        "a recovery's new seed is kept in its place"
    );
    assert!(
        matches!(identity.recovery_seed_made().await, Ok(Some(_))),
        "a new recovery seed tells when it was made"
    );
}

async fn a_recovery_key_once_kept_is_never_replaced(identity: &dyn Identity) {
    let Some((first, second)) = keys() else {
        return;
    };
    assert_eq!(identity.keep_recovery_key(second).await, Ok(second));
    assert_eq!(identity.recovery_key().await, Ok(Some(second)));
    assert_eq!(identity.keep_recovery_key(first).await, Ok(second));
    assert_eq!(identity.recovery_key().await, Ok(Some(second)));
}

async fn a_tls_key_once_kept_is_never_replaced(identity: &dyn Identity) {
    let (Some(first), Some(second)) = (tls_key(0x30), tls_key(0x31)) else {
        return;
    };
    let kept = identity.keep_tls_key(first).await;
    assert_eq!(kept.map(|key| key.der().to_vec()), Ok(vec![0x30; 138]));
    let again = identity.keep_tls_key(second).await;
    assert_eq!(again.map(|key| key.der().to_vec()), Ok(vec![0x30; 138]));
    let read = identity.tls_key().await;
    assert_eq!(
        read.map(|key| key.map(|key| key.der().to_vec())),
        Ok(Some(vec![0x30; 138]))
    );
}

async fn a_pin_is_replaced_whole(identity: &dyn Identity) {
    let (Some(first), Some(second)) = (pin(1), pin(2)) else {
        return;
    };
    assert_eq!(identity.write_pin(&first).await, Ok(()));
    assert_eq!(identity.pin().await, Ok(Some(first)));
    assert_eq!(identity.write_pin(&second).await, Ok(()));
    assert_eq!(identity.pin().await, Ok(Some(second)));
}

/// A pin that keeps the recovery key it followed from, a forked recovery
/// and the mark that the fork was told reads back with all three (decision
/// 212).
async fn a_pin_keeps_its_recovery_lines(identity: &dyn Identity) {
    let (Some(mut pin), Some((first, second))) = (pin(4), keys()) else {
        return;
    };
    let signature = Signature::from_bytes([0; 64]);
    assert!(signature.is_ok(), "a signature");
    let Ok(signature) = signature else {
        return;
    };
    let followed = pin.follow(domain::fleet::Followed {
        number: 3,
        hub_key: second,
        recovery_key: first,
        from: second,
    });
    let other = Recovery {
        number: 3,
        made_at: EpochSeconds::from_seconds(1_700_000_000),
        old_recovery_key: second,
        new_recovery_key: second,
        new_hub_key: first,
        handover_signature: signature,
        rotation_signature: signature,
    };
    let seen = domain::Timestamp::from_second(1_800_000_000);
    assert!(seen.is_ok(), "a time");
    let Ok(seen) = seen else {
        return;
    };
    let forked = pin.keep_fork(other, seen);
    assert_eq!((followed, forked), (Ok(()), Ok(true)));
    let id = pin.fork_id();
    assert!(id.is_some(), "the fork's identity");
    let Some(id) = id else {
        return;
    };
    assert_eq!(pin.mark_fork_told(id), Ok(true));
    assert_eq!(identity.write_pin(&pin).await, Ok(()));
    let read = identity.pin().await;
    assert_eq!(read, Ok(Some(pin)));
    let kept = read.ok().flatten();
    assert_eq!(
        kept.as_ref().and_then(HubPin::followed_from),
        Some(second),
        "the key followed from reads back"
    );
    assert!(
        kept.as_ref().and_then(HubPin::fork).is_some(),
        "the forked recovery reads back"
    );
    assert_eq!(
        kept.as_ref().and_then(HubPin::fork_to_tell),
        None,
        "the fork told reads back"
    );
}

/// A machine that leaves its hub forgets the pin and nothing else: it
/// pairs again under the agent key it kept (decision 169).
async fn a_forgotten_pin_is_gone(identity: &dyn Identity) {
    let Some(kept) = pin(3) else {
        return;
    };
    assert_eq!(identity.write_pin(&kept).await, Ok(()));
    let recovery_key = identity.recovery_key().await;
    assert_eq!(identity.forget_pin().await, Ok(()));
    assert_eq!(identity.pin().await, Ok(None));
    assert_eq!(
        identity.forget_pin().await,
        Ok(()),
        "forgetting none is done"
    );
    assert_eq!(
        exposed(&identity.seed(SeedFile::AgentKey).await),
        Some([1; 32]),
        "the agent key stays"
    );
    assert_eq!(identity.recovery_key().await, recovery_key);
    assert_eq!(
        identity.write_pin(&kept).await,
        Ok(()),
        "a pin is kept again"
    );
    assert_eq!(identity.pin().await, Ok(Some(kept)));
}

async fn each_attempt_takes_the_next_counter(identity: &dyn Identity) {
    let mut counters = Vec::new();
    for _ in 0..3 {
        let attempt = identity.begin_attempt().await;
        assert!(attempt.is_ok(), "an attempt starts: {attempt:?}");
        counters.extend(attempt.map(|attempt| attempt.counter()));
    }
    assert_eq!(
        counters,
        [1, 2, 3].map(ConnectionCounter::new),
        "with no counter kept, the first attempt is 1"
    );
}

async fn one_attempt_holds_the_counter_at_a_time(identity: &dyn Identity) {
    let first = identity.begin_attempt().await;
    assert_eq!(
        first.as_ref().map(|attempt| attempt.counter()).ok(),
        Some(ConnectionCounter::new(4))
    );
    assert_eq!(
        identity
            .begin_attempt()
            .await
            .map(|attempt| attempt.counter()),
        Err(IdentityError::AttemptInFlight),
        "a second attempt is refused while the first runs"
    );
    drop(first);
    assert_eq!(
        identity
            .begin_attempt()
            .await
            .map(|attempt| attempt.counter()),
        Ok(ConnectionCounter::new(5)),
        "the refused attempt took no counter"
    );
}

/// A recovery's new seeds wait beside their files, changing nothing, until
/// each is put in its place; a staged seed may be staged again or deleted.
async fn a_staged_seed_waits_beside_its_file(identity: &dyn Identity) {
    let hub = exposed(&identity.seed(SeedFile::HubKey).await);
    let recovery = exposed(&identity.seed(SeedFile::RecoverySeed).await);
    let agent = exposed(&identity.seed(SeedFile::AgentKey).await);
    assert_eq!(exposed(&identity.staged_seed(SeedFile::HubKey).await), None);
    assert_eq!(
        identity.promote_seed(SeedFile::HubKey).await,
        Ok(()),
        "putting none in place is done"
    );
    assert_eq!(exposed(&identity.seed(SeedFile::HubKey).await), hub);
    for byte in [8, 9] {
        assert_eq!(
            identity.stage_seed(SeedFile::HubKey, &seed(byte)).await,
            Ok(())
        );
        assert_eq!(
            exposed(&identity.staged_seed(SeedFile::HubKey).await),
            Some([byte; 32]),
            "the seed staged last is the one staged"
        );
    }
    assert_eq!(
        exposed(&identity.seed(SeedFile::HubKey).await),
        hub,
        "a staged seed leaves its file as it is"
    );
    each_staged_seed_is_its_own(identity, recovery).await;
    a_staged_seed_takes_its_files_place(identity).await;
    assert_eq!(exposed(&identity.seed(SeedFile::AgentKey).await), agent);
}

/// A seed staged beside one file leaves another's as it is, and is
/// deleted alone.
async fn each_staged_seed_is_its_own(identity: &dyn Identity, recovery: Option<[u8; 32]>) {
    assert_eq!(
        identity.stage_seed(SeedFile::RecoverySeed, &seed(10)).await,
        Ok(())
    );
    assert_eq!(
        exposed(&identity.staged_seed(SeedFile::HubKey).await),
        Some([9; 32]),
        "each file's staged seed is its own"
    );
    assert_eq!(
        identity.discard_staged_seed(SeedFile::RecoverySeed).await,
        Ok(())
    );
    assert_eq!(
        exposed(&identity.staged_seed(SeedFile::RecoverySeed).await),
        None
    );
    assert_eq!(
        identity.discard_staged_seed(SeedFile::RecoverySeed).await,
        Ok(()),
        "deleting none is done"
    );
    assert_eq!(
        exposed(&identity.seed(SeedFile::RecoverySeed).await),
        recovery
    );
}

/// A staged seed takes its file's place, and a recovery seed's file is
/// made again, telling when.
async fn a_staged_seed_takes_its_files_place(identity: &dyn Identity) {
    assert_eq!(identity.promote_seed(SeedFile::HubKey).await, Ok(()));
    assert_eq!(
        exposed(&identity.seed(SeedFile::HubKey).await),
        Some([9; 32]),
        "the staged seed is put in place"
    );
    assert_eq!(exposed(&identity.staged_seed(SeedFile::HubKey).await), None);
    assert_eq!(identity.forget_recovery_seed().await, Ok(()));
    assert_eq!(
        identity.stage_seed(SeedFile::RecoverySeed, &seed(11)).await,
        Ok(())
    );
    assert_eq!(identity.recovery_seed_made().await, Ok(None));
    assert_eq!(identity.promote_seed(SeedFile::RecoverySeed).await, Ok(()));
    assert_eq!(
        exposed(&identity.seed(SeedFile::RecoverySeed).await),
        Some([11; 32]),
        "a confirmed seed's file is made again by a recovery"
    );
    assert!(
        matches!(identity.recovery_seed_made().await, Ok(Some(_))),
        "the new recovery seed tells when it was made"
    );
}

/// A recovery replaces the recovery key, which nothing else does.
async fn a_recovery_replaces_the_recovery_key(identity: &dyn Identity) {
    let Some((first, second)) = keys() else {
        return;
    };
    for key in [first, second] {
        assert_eq!(identity.replace_recovery_key(key).await, Ok(()));
        assert_eq!(identity.recovery_key().await, Ok(Some(key)));
    }
}

/// The recoveries are none at first, and each write replaces them whole.
async fn recoveries_are_replaced_whole(identity: &dyn Identity) {
    let (Some((first, second)), Ok(signature)) = (keys(), Signature::from_bytes([1; 64])) else {
        return;
    };
    assert_eq!(identity.recoveries().await, Ok(HubRecoveries::default()));
    let recovery = |number, old, new| Recovery {
        number,
        made_at: EpochSeconds::from_seconds(1_700_000_000),
        old_recovery_key: old,
        new_recovery_key: new,
        new_hub_key: first,
        handover_signature: signature,
        rotation_signature: signature,
    };
    let one = HubRecoveries::default().with(recovery(1, first, second), Some(second));
    let two = one
        .clone()
        .and_then(|one| one.with(recovery(2, second, first), None));
    assert!(
        one.is_ok() && two.is_ok(),
        "two recoveries that follow each other: {one:?}, {two:?}"
    );
    let (Ok(one), Ok(two)) = (one, two) else {
        return;
    };
    for kept in [&one, &two, &one] {
        assert_eq!(identity.write_recoveries(kept).await, Ok(()));
        assert_eq!(identity.recoveries().await.as_ref(), Ok(kept));
    }
}

/// There is no recovery hold at first, and each write replaces it whole
/// (decision 185).
async fn a_recovery_hold_is_replaced_whole(identity: &dyn Identity) {
    assert_eq!(identity.recovery_hold().await, Ok(None));
    let Ok(at) = domain::Timestamp::from_second(1_800_000_000) else {
        return;
    };
    let made = RecoveryHold::new(at);
    let run = made.ran(domain::SignedDuration::from_secs(3_600));
    for kept in [made, run, made] {
        assert_eq!(identity.write_recovery_hold(&kept).await, Ok(()));
        assert_eq!(identity.recovery_hold().await, Ok(Some(kept)));
    }
}

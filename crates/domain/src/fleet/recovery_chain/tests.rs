use proptest::prelude::*;

use super::*;
use crate::fleet::keys::{KEY_BYTES, SIGNATURE_BYTES};
use crate::fleet::signed::EpochSeconds;

/// A key no other index makes.
fn key(index: u8) -> PublicKey {
    let mut bytes = [index.wrapping_add(2); KEY_BYTES];
    bytes[KEY_BYTES - 1] &= 0x3f;
    PublicKey::from_bytes(bytes).unwrap()
}

/// A stand-in for Ed25519: the signer's key, then a hash of the bytes, so
/// a signature verifies only under its key and over its bytes.
fn sign(key: &PublicKey, bytes: &SignedBytes) -> Signature {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes.as_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let mut signature = [0; SIGNATURE_BYTES];
    signature[..KEY_BYTES].copy_from_slice(key.as_bytes());
    signature[KEY_BYTES..KEY_BYTES + 8].copy_from_slice(&hash.to_le_bytes());
    Signature::from_bytes(signature).unwrap()
}

/// A signature no key here makes.
fn blank() -> Signature {
    Signature::from_bytes([0; SIGNATURE_BYTES]).unwrap()
}

fn verifies(key: &PublicKey, bytes: &SignedBytes, signature: &Signature) -> bool {
    sign(key, bytes) == *signature
}

/// The recovery key the recovery numbered `number` hands over to; the one
/// before the first is `recovery_key(0)`.
fn recovery_key(number: u32) -> PublicKey {
    key(u8::try_from(number % 100).unwrap())
}

fn hub_key(number: u32) -> PublicKey {
    key(100 + u8::try_from(number % 100).unwrap())
}

/// The recovery numbered `number`, from the recovery key of the one before
/// to its own, both statements signed by the key before.
fn recovery(number: u32) -> Recovery {
    let old = recovery_key(number - 1);
    let mut recovery = Recovery {
        number,
        made_at: EpochSeconds::from_seconds(1_700_000_000 + u64::from(number)),
        old_recovery_key: old,
        new_recovery_key: recovery_key(number),
        new_hub_key: hub_key(number),
        handover_signature: blank(),
        rotation_signature: blank(),
    };
    recovery.handover_signature = sign(&old, &recovery.handover().to_bytes());
    recovery.rotation_signature = sign(&old, &recovery.rotation().to_bytes());
    recovery
}

fn chain(numbers: std::ops::RangeInclusive<u32>) -> Vec<Recovery> {
    numbers.map(recovery).collect()
}

/// The recovery numbered `number`, from the recovery key `old` to its own,
/// both statements signed by `signer`: as a hub rebuilt from a Recovery Kit
/// on an empty data folder signs it, under the number typed from the kit
/// plus one (decision 185).
fn recovery_signed(number: u32, old: PublicKey, signer: PublicKey) -> Recovery {
    let mut recovery = Recovery {
        old_recovery_key: old,
        ..recovery(number)
    };
    recovery.handover_signature = sign(&signer, &recovery.handover().to_bytes());
    recovery.rotation_signature = sign(&signer, &recovery.rotation().to_bytes());
    recovery
}

/// The recovery numbered `number`, signed by the recovery key `old`.
fn recovery_from(number: u32, old: PublicKey) -> Recovery {
    recovery_signed(number, old, old)
}

/// What a machine follows of a chain whose last recovery is `number`,
/// signed by the recovery key of the one before.
fn followed(number: u32) -> Option<Followed> {
    followed_from(number, recovery_key(number - 1))
}

/// What a machine follows of a list whose last recovery is `number`,
/// signed by `from`.
fn followed_from(number: u32, from: PublicKey) -> Option<Followed> {
    Some(Followed {
        number,
        hub_key: hub_key(number),
        recovery_key: recovery_key(number),
        from,
    })
}

/// What a machine that followed recovery `number`, or paired before any,
/// follows of `recoveries`.
fn follow(number: u32, recoveries: &[Recovery]) -> Result<Option<Followed>, ChainRefused> {
    follow_recoveries(recovery_key(number), number, recoveries, verifies)
}

#[test]
fn a_hub_never_recovered_leaves_the_pin_as_it_is() {
    assert_eq!(follow(0, &[]), Ok(None));
}

#[test]
fn a_machine_follows_the_highest_recovery_above_its_number() {
    assert_eq!(follow(0, &chain(1..=1)), Ok(followed(1)));
    assert_eq!(follow(0, &chain(1..=3)), Ok(followed(3)));
    assert_eq!(follow(2, &chain(1..=5)), Ok(followed(5)));
}

#[test]
fn recoveries_at_or_below_the_machines_number_are_passed_over() {
    assert_eq!(follow(3, &chain(1..=3)), Ok(None));
    // Their signatures aren't checked: the machine followed them already.
    let mut recoveries = chain(1..=4);
    for passed in &mut recoveries[..3] {
        passed.rotation_signature = blank();
        passed.handover_signature = blank();
    }
    assert_eq!(follow(3, &recoveries), Ok(followed(4)));
}

#[test]
fn a_machine_paired_after_a_recovery_follows_from_the_key_it_pinned() {
    // Paired after recovery 2, it pins recovery 2's key, its number still 0.
    let pinned = recovery_key(2);
    let follows = |recoveries: &[Recovery]| follow_recoveries(pinned, 0, recoveries, verifies);
    assert_eq!(follows(&chain(1..=2)), Ok(None));
    assert_eq!(follows(&chain(1..=4)), Ok(followed(4)));
    assert_eq!(follows(&chain(2..=3)), Ok(followed(3)));
}

#[test]
fn a_machine_paired_after_recoveries_the_hub_no_longer_keeps_follows_from_its_key() {
    // Paired after recovery 1, its number still 0, while recoveries 2 to 9
    // pushed recovery 1 out of the 8 the hub keeps.
    assert_eq!(
        follow_recoveries(recovery_key(1), 0, &chain(2..=9), verifies),
        Ok(followed(9))
    );
    // The first rotation must still be signed by the key it pinned.
    assert_eq!(
        follow_recoveries(recovery_key(1), 0, &chain(3..=9), verifies),
        Err(ChainRefused::Signature)
    );
}

#[test]
fn a_machine_follows_a_recovery_numbered_above_the_next_from_the_key_it_pins() {
    // A kit's number typed too high: recovery 5 signed by recovery 2's key
    // costs a machine at 2 nothing (decisions 120 and 185).
    assert_eq!(
        follow(2, &[recovery_from(5, recovery_key(2))]),
        Ok(followed_from(5, recovery_key(2)))
    );
    // The chain on from it is followed as any other.
    let recoveries = [recovery_from(5, recovery_key(2)), recovery(6), recovery(7)];
    assert_eq!(follow(2, &recoveries), Ok(followed(7)));
    // A number missing inside the list is still a gap.
    let recoveries = [recovery_from(5, recovery_key(2)), recovery(7)];
    assert_eq!(follow(2, &recoveries), Err(ChainRefused::Gap));
}

#[test]
fn a_first_recovery_above_the_next_that_the_pinned_key_didnt_sign_is_refused() {
    // Signed by the key of the recovery the machine hasn't seen: the
    // number alone proves nothing (I1).
    assert_eq!(follow(1, &chain(3..=3)), Err(ChainRefused::Signature));
    assert_eq!(follow(2, &chain(4..=6)), Err(ChainRefused::Signature));
    // Naming the pinned key as the one before, but signed by another.
    assert_eq!(
        follow(2, &[recovery_signed(5, recovery_key(2), key(99))]),
        Err(ChainRefused::Signature)
    );
    // Signed by a key the machine followed from before its pin: the old
    // kit's seed, used again after the machine followed a recovery.
    assert_eq!(
        follow(2, &[recovery_from(5, recovery_key(1))]),
        Err(ChainRefused::Signature)
    );
}

#[test]
fn recoveries_at_or_below_the_machines_number_are_passed_over_by_number_alone() {
    // A hub restored from a copy older than the machine's recovery 5: none
    // of its recoveries hands over to the key the machine pins.
    assert_eq!(
        follow_recoveries(recovery_key(5), 5, &chain(1..=4), verifies),
        Ok(None)
    );
}

#[test]
fn a_number_missing_between_two_recoveries_is_a_gap() {
    let recoveries = [recovery(1), recovery(3)];
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Gap));
    // Below the machine's number too: the list isn't the hub's.
    assert_eq!(
        follow(5, &[recovery(1), recovery(3)]),
        Err(ChainRefused::Gap)
    );
}

#[test]
fn a_list_out_of_order_is_refused() {
    assert_eq!(
        follow(0, &[recovery(2), recovery(1)]),
        Err(ChainRefused::Reordered)
    );
    assert_eq!(
        follow(0, &[recovery(1), recovery(1)]),
        Err(ChainRefused::Reordered)
    );
    assert_eq!(
        follow(9, &[recovery(2), recovery(1)]),
        Err(ChainRefused::Reordered)
    );
}

#[test]
fn a_rotation_not_signed_by_the_key_before_is_refused() {
    let mut recoveries = chain(1..=3);
    recoveries[1].rotation_signature = sign(&key(99), &recoveries[1].rotation().to_bytes());
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
    // Nor by the handover's signature in its place.
    let mut recoveries = chain(1..=3);
    recoveries[1].rotation_signature = recoveries[1].handover_signature;
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
}

#[test]
fn a_chain_that_doesnt_start_at_the_pinned_key_is_refused() {
    // Recovery 1 from another key, signed by it: the pin's key never
    // signed it.
    let mut first = recovery(1);
    first.old_recovery_key = key(99);
    first.rotation_signature = sign(&key(99), &first.rotation().to_bytes());
    first.handover_signature = sign(&key(99), &first.handover().to_bytes());
    assert_eq!(follow(0, &[first]), Err(ChainRefused::Signature));
}

#[test]
fn a_link_naming_another_key_before_is_refused_even_signed_by_the_right_one() {
    let mut recoveries = chain(1..=2);
    let second = &mut recoveries[1];
    second.old_recovery_key = key(99);
    second.rotation_signature = sign(&recovery_key(1), &second.rotation().to_bytes());
    second.handover_signature = sign(&recovery_key(1), &second.handover().to_bytes());
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
}

#[test]
fn the_highest_recoverys_handover_must_be_signed_by_its_recovery_key() {
    let mut recoveries = chain(1..=2);
    recoveries[1].handover_signature = sign(&recovery_key(0), &recoveries[1].handover().to_bytes());
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
    let mut recoveries = chain(1..=2);
    recoveries[1].handover_signature = recoveries[1].rotation_signature;
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
}

#[test]
fn only_the_highest_recoverys_handover_is_followed() {
    // An earlier handover is superseded, so it isn't checked.
    let mut recoveries = chain(1..=2);
    recoveries[0].handover_signature = blank();
    assert_eq!(follow(0, &recoveries), Ok(followed(2)));
}

#[test]
fn a_number_changed_after_signing_is_refused() {
    let mut recoveries = chain(1..=1);
    let signed_for_five = Recovery {
        number: 5,
        ..recoveries[0].clone()
    };
    recoveries[0].rotation_signature =
        sign(&recovery_key(0), &signed_for_five.rotation().to_bytes());
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
}

#[test]
fn a_hub_key_changed_after_signing_is_refused() {
    let mut recoveries = chain(1..=1);
    recoveries[0].new_hub_key = key(99);
    assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
}

#[test]
fn a_machine_at_the_highest_number_follows_nothing() {
    let mut last = recovery(1);
    last.number = u32::MAX;
    assert_eq!(
        follow_recoveries(recovery_key(1), u32::MAX, &[last], verifies),
        Ok(None)
    );
}

/// A recovery numbered `number` from the recovery key `from`, signed by it,
/// that hands over to keys no other recovery here makes: the second
/// recovery from one Recovery Kit.
fn forked(number: u32, from: PublicKey) -> Recovery {
    let index = u8::try_from(number % 20).unwrap();
    let mut recovery = Recovery {
        number,
        made_at: EpochSeconds::from_seconds(1_800_000_000 + u64::from(number)),
        old_recovery_key: from,
        new_recovery_key: key(200 + index),
        new_hub_key: key(220 + index),
        handover_signature: blank(),
        rotation_signature: blank(),
    };
    recovery.handover_signature = sign(&from, &recovery.handover().to_bytes());
    recovery.rotation_signature = sign(&from, &recovery.rotation().to_bytes());
    recovery
}

/// The fork a machine that followed recovery 3 from recovery 2's key finds
/// in `recoveries`.
fn fork_of_three(recoveries: &[Recovery]) -> Option<Recovery> {
    fork_against(recovery_key(2), recovery_key(3), recoveries, verifies)
}

#[test]
fn a_second_recovery_from_the_key_followed_from_is_a_fork_at_any_number() {
    // At the machine's own number, below it and above it: the number
    // proves nothing, the rotation the kit's key signed does.
    for number in [3, 2, 7] {
        let other = forked(number, recovery_key(2));
        assert_eq!(
            fork_of_three(&[recovery(1), recovery(2), other.clone()]),
            Some(other),
            "{number}"
        );
    }
}

#[test]
fn the_recovery_the_machine_followed_is_no_fork() {
    assert_eq!(fork_of_three(&chain(1..=3)), None);
    // Nor are the recoveries after it, signed by later keys.
    assert_eq!(fork_of_three(&chain(1..=5)), None);
    assert_eq!(fork_of_three(&[]), None);
}

#[test]
fn a_fork_whose_rotation_the_key_followed_from_didnt_sign_is_no_fork() {
    let mut other = forked(7, recovery_key(2));
    other.rotation_signature = sign(&key(99), &other.rotation().to_bytes());
    assert_eq!(fork_of_three(&[other]), None);
    // Nor one signed by an earlier kit than the one followed from.
    assert_eq!(fork_of_three(&[forked(7, recovery_key(1))]), None);
    // Nor one naming the key followed from, signed by another.
    let mut named = forked(7, recovery_key(2));
    named.rotation_signature = sign(&recovery_key(1), &named.rotation().to_bytes());
    assert_eq!(fork_of_three(&[named]), None);
}

/// A fork's handover names the other hub's key, which the person stops or
/// keeps by: one whose handover the key followed from didn't sign, as
/// when someone swapped in another hub key, proves nothing (decision 212).
#[test]
fn a_fork_whose_handover_was_tampered_with_is_no_fork() {
    let mut swapped = forked(7, recovery_key(2));
    swapped.new_hub_key = key(99);
    assert_eq!(fork_of_three(std::slice::from_ref(&swapped)), None);
    assert_eq!(between(&chain(3..=3), &[swapped]), None);
    let mut resigned = forked(7, recovery_key(2));
    resigned.handover_signature = sign(&key(99), &resigned.handover().to_bytes());
    assert_eq!(fork_of_three(std::slice::from_ref(&resigned)), None);
    assert_eq!(between(&chain(3..=3), &[resigned]), None);
}

/// What one probe finds of `ours` and `theirs`, both followed from
/// recovery 2's key.
fn between(ours: &[Recovery], theirs: &[Recovery]) -> Option<Recovery> {
    fork_between(recovery_key(2), ours, theirs, verifies)
}

#[test]
fn two_hubs_recovered_from_one_kit_are_a_fork_whichever_is_higher() {
    let other = forked(9, recovery_key(2));
    assert_eq!(
        between(&chain(3..=3), std::slice::from_ref(&other)),
        Some(other.clone())
    );
    assert_eq!(
        between(std::slice::from_ref(&other), &chain(3..=3)),
        Some(recovery(3))
    );
    // Below the other's number too.
    let low = forked(3, recovery_key(2));
    assert_eq!(
        between(&chain(3..=4), std::slice::from_ref(&low)),
        Some(low)
    );
}

#[test]
fn two_hubs_that_part_after_a_shared_recovery_are_a_fork() {
    let other = forked(4, recovery_key(3));
    assert_eq!(
        between(&chain(3..=4), &[recovery(3), other.clone()]),
        Some(other)
    );
}

#[test]
fn an_old_hub_that_ran_on_after_a_recovery_is_no_fork() {
    // One list holds the key the other reaches: the higher number wins.
    assert_eq!(between(&chain(3..=3), &chain(3..=4)), None);
    assert_eq!(between(&chain(3..=4), &chain(3..=3)), None);
    assert_eq!(between(&chain(3..=4), &chain(3..=4)), None);
}

#[test]
fn a_fork_between_two_hubs_needs_a_rotation_a_trusted_key_signed() {
    let mut other = forked(9, recovery_key(2));
    other.rotation_signature = sign(&key(99), &other.rotation().to_bytes());
    assert_eq!(between(&chain(3..=3), &[other]), None);
    // Signed by a key neither the pin nor the other list reaches.
    assert_eq!(between(&chain(3..=3), &[forked(9, key(98))]), None);
}

proptest! {
    /// From any point of a chain, a machine follows its last recovery, or
    /// nothing when it holds that one already: by its number, or, paired
    /// after that recovery, by the recovery key it pinned under number 0.
    #[test]
    fn a_machine_follows_a_chain_from_any_point(
        first in 1_u32..50,
        length in 1_u32..=8,
        at in 0_u32..10,
        paired_after in any::<bool>(),
    ) {
        let last = first + length - 1;
        let number = (first - 1 + at).min(last);
        let recoveries = chain(first..=last);
        let expected = if number < last { followed(last) } else { None };
        let pinned_number = if paired_after { 0 } else { number };
        prop_assert_eq!(
            follow_recoveries(recovery_key(number), pinned_number, &recoveries, verifies),
            Ok(expected)
        );
    }

    /// A machine follows a first recovery any distance above its number,
    /// signed by the recovery key it pins, and the chain on from it; the
    /// same list signed from any other key follows nothing.
    #[test]
    fn a_machine_follows_a_chain_that_starts_any_distance_above_its_number(
        number in 0_u32..50,
        above in 1_u32..40,
        length in 1_u32..=8,
        by_pinned in any::<bool>(),
    ) {
        let first = number + above;
        let last = first + length - 1;
        let signer = if by_pinned { recovery_key(number) } else { key(99) };
        let recoveries: Vec<Recovery> =
            std::iter::once(recovery_signed(first, recovery_key(number), signer))
                .chain((first + 1..=last).map(recovery))
                .collect();
        let from = if length == 1 { recovery_key(number) } else { recovery_key(last - 1) };
        let expected = if by_pinned {
            Ok(followed_from(last, from))
        } else {
            Err(ChainRefused::Signature)
        };
        prop_assert_eq!(follow(number, &recoveries), expected);
    }

    /// Any signature the machine checks, made by another key, refuses the
    /// whole chain.
    #[test]
    fn any_bad_signature_above_the_machines_number_refuses_the_chain(
        length in 1_u32..=8,
        at in 0_u32..8,
        handover in any::<bool>(),
    ) {
        let mut recoveries = chain(1..=length);
        if handover {
            // Only the last handover is checked.
            let last = recoveries.last_mut().unwrap();
            last.handover_signature = sign(&key(99), &last.handover().to_bytes());
        } else {
            let forged = &mut recoveries[usize::try_from(at % length).unwrap()];
            forged.rotation_signature = sign(&key(99), &forged.rotation().to_bytes());
        }
        prop_assert_eq!(follow(0, &recoveries), Err(ChainRefused::Signature));
    }

    /// Two recoveries swapped refuse the chain, wherever the machine
    /// stands.
    #[test]
    fn a_swapped_pair_refuses_the_chain(
        length in 2_u32..=8,
        at in 0_u32..7,
        number in 0_u32..10,
    ) {
        let mut recoveries = chain(1..=length);
        let index = usize::try_from(at % (length - 1)).unwrap();
        recoveries.swap(index, index + 1);
        prop_assert_eq!(follow(number, &recoveries), Err(ChainRefused::Reordered));
    }
}

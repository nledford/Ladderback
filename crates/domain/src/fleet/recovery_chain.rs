//! A machine's check of the hub's recoveries (§16, decisions 120,
//! "Rotation, recovery and the handover chain", and 203): the chain runs
//! from the recovery key the machine pinned, each `recovery-rotation`
//! signed by the recovery key before it, and the machine follows the
//! `recovery-handover` of the highest recovery above the number it holds,
//! signed by that recovery's own recovery key. The check is pure: the
//! signatures are checked by the caller's `verifies`, so no key or library
//! reaches the domain.

use super::keys::{PublicKey, Signature};
use super::recovery::Recovery;
use super::signed::SignedBytes;

/// What a machine follows of a hub's recoveries: the hub key and the
/// recovery key the highest recovery above its pin hands over to, under
/// that recovery's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Followed {
    /// The recovery number the machine holds from now on.
    pub number: u32,
    /// The hub key every message of the hub is checked against from now on.
    pub hub_key: PublicKey,
    /// The recovery key the next recovery must be signed by.
    pub recovery_key: PublicKey,
}

/// Why a machine follows none of a hub's recoveries, and keeps its pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainRefused {
    /// A recovery's number is at or below the one before it.
    Reordered,
    /// A number is missing between two recoveries of the list.
    Gap,
    /// A statement isn't signed by the recovery key it must be signed by.
    ///
    /// This includes a fork: a recovery whose rotation verifies under the
    /// recovery key the machine followed *from*, but whose new recovery key
    /// isn't the one it pinned, at any number. That is signed evidence of a
    /// second recovery from one Recovery Kit, not a forged signature; slice
    /// 5f (#2023) splits it into its own refusal.
    Signature,
}

/// What a machine that pins `recovery_key` and holds the recovery number
/// `number` follows of `recoveries`, the hub's list, oldest first: `None`
/// when no recovery above its number is left to follow. `verifies` says
/// whether a signature was made over the bytes by the holder of the key.
///
/// The list's numbers must rise by one. A recovery at or below `number` is
/// passed over, and so is every recovery up to the last that hands over to
/// the pinned recovery key: a machine paired after a recovery pins the key
/// that recovery handed over to while its number stays 0 (decision 137).
/// The first recovery after them may be any number above the machine's:
/// its rotation, signed by the pinned key, proves where the machine stands,
/// whether it paired after recoveries the hub no longer keeps, or the hub
/// was rebuilt from its Recovery Kit under a number typed above the kit's
/// (decisions 120 and 185). Each recovery's rotation must be signed by the
/// recovery key before it, and the last one's handover by its own
/// recovery key.
pub fn follow_recoveries(
    recovery_key: PublicKey,
    number: u32,
    recoveries: &[Recovery],
    verifies: impl Fn(&PublicKey, &SignedBytes, &Signature) -> bool,
) -> Result<Option<Followed>, ChainRefused> {
    if recoveries
        .windows(2)
        .any(|pair| matches!(pair, [before, after] if after.number <= before.number))
    {
        return Err(ChainRefused::Reordered);
    }
    if recoveries.windows(2).any(|pair| {
        matches!(pair, [before, after] if before.number.checked_add(1) != Some(after.number))
    }) {
        return Err(ChainRefused::Gap);
    }
    // Passed over: every recovery up to the last the machine holds already,
    // by its number or by the recovery key it pinned.
    let passed = recoveries
        .iter()
        .rposition(|recovery| {
            recovery.number <= number || recovery.new_recovery_key == recovery_key
        })
        .map_or(0, |at| at + 1);
    let (_, to_follow) = recoveries.split_at(passed);
    let Some(last) = to_follow.last() else {
        return Ok(None);
    };
    let mut key = recovery_key;
    for recovery in to_follow {
        if recovery.old_recovery_key != key
            || !verifies(
                &key,
                &recovery.rotation().to_bytes(),
                &recovery.rotation_signature,
            )
        {
            return Err(ChainRefused::Signature);
        }
        key = recovery.new_recovery_key;
    }
    if !verifies(
        &last.old_recovery_key,
        &last.handover().to_bytes(),
        &last.handover_signature,
    ) {
        return Err(ChainRefused::Signature);
    }
    Ok(Some(Followed {
        number: last.number,
        hub_key: last.new_hub_key,
        recovery_key: last.new_recovery_key,
    }))
}

#[cfg(test)]
mod tests;

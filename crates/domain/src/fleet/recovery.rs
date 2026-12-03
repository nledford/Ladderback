//! A recovery of the hub with its recovery seed, and the recoveries the hub
//! keeps (§16, decisions 120, "Rotation, recovery and the handover chain",
//! and 137, "Recovery is the move when the old hub is gone"). Each recovery
//! is two statements the old recovery key signs: a `recovery-handover` to
//! the new hub key and a `recovery-rotation` to the new recovery key, both
//! carrying the recovery number, which rises by one at each recovery. The
//! hub keeps them, public, in `hub-recoveries`, at most
//! [`MAX_RECOVERIES`], oldest first, one line each.

use std::fmt::Write as _;

use super::keys::{KEY_BYTES, PublicKey, SIGNATURE_BYTES, Signature, decode_hex32, lower_hex};
use super::signed::{EpochSeconds, SignedMessage};

/// The most recoveries the hub keeps, and sends a machine: the oldest goes
/// first.
pub const MAX_RECOVERIES: usize = 8;

/// The most bytes `hub-recoveries` may have: [`MAX_RECOVERIES`] lines, each
/// three keys, two signatures and two numbers in hex and decimal.
pub const MAX_RECOVERIES_BYTES: usize = MAX_RECOVERIES * 512;

/// One recovery: the old recovery key handed the hub to `new_hub_key` and
/// itself over to `new_recovery_key`, under `number`, at `made_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// The recovery number: one above the recovery before it, 1 on a hub's
    /// first.
    pub number: u32,
    /// When the hub signed it, on its own clock. No machine checks it.
    pub made_at: EpochSeconds,
    /// The recovery key that signed both statements.
    pub old_recovery_key: PublicKey,
    /// The recovery key that signs the next recovery.
    pub new_recovery_key: PublicKey,
    /// The hub key every machine follows to.
    pub new_hub_key: PublicKey,
    /// The old recovery key's signature of [`Recovery::handover`].
    pub handover_signature: Signature,
    /// The old recovery key's signature of [`Recovery::rotation`].
    pub rotation_signature: Signature,
}

impl Recovery {
    /// The `recovery-handover` its old recovery key signs: the hub key is
    /// now `new_hub_key`.
    pub const fn handover(&self) -> SignedMessage<'static> {
        todo!()
    }

    /// The `recovery-rotation` its old recovery key signs: the recovery key
    /// is now `new_recovery_key`.
    pub const fn rotation(&self) -> SignedMessage<'static> {
        todo!()
    }

    /// Its line in `hub-recoveries`: the number, the time, the three keys
    /// and the two signatures, in hex, separated by one space.
    fn line(&self) -> String {
        todo!()
    }

    /// The recovery a line of `hub-recoveries` holds, or `None`.
    fn parse_line(line: &str) -> Option<Self> {
        todo!()
    }
}

/// A decimal number of at most 20 digits, none of them a sign.
fn decimal(text: &str) -> Option<u64> {
        todo!()
    }

/// A signature as 128 lower-case hex digits.
fn signature(text: &str) -> Option<Signature> {
        todo!()
    }

/// Why a recovery can't follow the ones kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryRefused {
    /// Its number isn't one above the last one kept, or 1 with none kept.
    Number,
    /// Its old recovery key isn't the last one's new recovery key.
    Chain,
}

/// The recoveries the hub keeps, oldest first: at most [`MAX_RECOVERIES`],
/// each numbered one above the one before and signed by the recovery key
/// the one before handed over to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubRecoveries(Vec<Recovery>);

impl HubRecoveries {
    /// The recoveries, oldest first.
    pub fn as_slice(&self) -> &[Recovery] {
        &self.0
    }

    /// The latest recovery, or `None` on a hub never recovered.
    pub fn last(&self) -> Option<&Recovery> {
        todo!()
    }

    /// The number the next recovery takes: one above the last, 1 on a hub
    /// never recovered; `None` past the most a number holds.
    pub fn next_number(&self) -> Option<u32> {
        todo!()
    }

    /// The recoveries with `recovery` after them, the oldest let go of past
    /// [`MAX_RECOVERIES`]. The first one kept may start anywhere: the
    /// number of a recovery onto an empty data folder comes from the
    /// Recovery Kit (decision 185).
    pub fn with(&self, recovery: Recovery) -> Result<Self, RecoveryRefused> {
        todo!()
    }

    /// The text of `hub-recoveries`: one line each, oldest first.
    pub fn to_text(&self) -> String {
        todo!()
    }

    /// The recoveries `hub-recoveries` holds, or `None` for text that isn't
    /// one: a line that isn't a recovery, more than [`MAX_RECOVERIES`], or
    /// recoveries that don't follow each other.
    pub fn parse(text: &str) -> Option<Self> {
        todo!()
    }
}

#[cfg(test)]
mod tests;

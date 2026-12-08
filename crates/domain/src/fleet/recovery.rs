//! A recovery of the hub with its recovery seed, and the recoveries the hub
//! keeps (§16, decisions 120, "Rotation, recovery and the handover chain",
//! and 137, "Recovery is the move when the old hub is gone"). Each recovery
//! is two statements the old recovery key signs: a `recovery-handover` to
//! the new hub key and a `recovery-rotation` to the new recovery key, both
//! carrying the recovery number, which rises by one at each recovery. The
//! hub keeps them, public, in `hub-recoveries`, at most
//! [`MAX_RECOVERIES`], oldest first, one line each, with the hub key each
//! recovery replaced where the hub could read it: the floors that key
//! signed still prove a lease for a while (decision 194).

use std::fmt::Write as _;

use super::keys::{KEY_BYTES, PublicKey, SIGNATURE_BYTES, Signature, decode_hex32, lower_hex};
use super::signed::{EpochSeconds, SignedMessage};

/// The most recoveries the hub keeps, and sends a machine: the oldest goes
/// first.
pub const MAX_RECOVERIES: usize = 8;

/// The most bytes `hub-recoveries` may have: [`MAX_RECOVERIES`] lines, each
/// four keys, two signatures and two numbers in hex and decimal.
pub const MAX_RECOVERIES_BYTES: usize = MAX_RECOVERIES * 640;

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
        SignedMessage::RecoveryHandover {
            recovery_key: self.old_recovery_key,
            new_hub_key: self.new_hub_key,
            recovery_number: self.number,
            made_at: self.made_at,
        }
    }

    /// The `recovery-rotation` its old recovery key signs: the recovery key
    /// is now `new_recovery_key`.
    pub const fn rotation(&self) -> SignedMessage<'static> {
        SignedMessage::RecoveryRotation {
            old_recovery_key: self.old_recovery_key,
            new_recovery_key: self.new_recovery_key,
            recovery_number: self.number,
            made_at: self.made_at,
        }
    }

    /// Its line in `hub-recoveries`: the number, the time, the three keys,
    /// the two signatures and `old_hub_key` where the hub kept it, in hex,
    /// separated by one space.
    pub(super) fn line(&self, old_hub_key: Option<&PublicKey>) -> String {
        let old_hub_key = old_hub_key.map_or_else(String::new, |key| format!(" {}", key.to_hex()));
        format!(
            "{} {} {} {} {} {} {}{old_hub_key}\n",
            self.number,
            self.made_at.seconds(),
            self.old_recovery_key.to_hex(),
            self.new_recovery_key.to_hex(),
            self.new_hub_key.to_hex(),
            lower_hex(self.handover_signature.as_bytes()),
            lower_hex(self.rotation_signature.as_bytes()),
        )
    }

    /// The recovery a line of `hub-recoveries` holds, with the hub key it
    /// replaced where the line keeps one, or `None`.
    pub(super) fn parse_line(line: &str) -> Option<(Self, Option<PublicKey>)> {
        let mut fields = line.split(' ');
        let mut next = || fields.next();
        let number = u32::try_from(decimal(next()?)?).ok()?;
        let made_at = EpochSeconds::from_seconds(decimal(next()?)?);
        let old_recovery_key = PublicKey::from_hex(next()?).ok()?;
        let new_recovery_key = PublicKey::from_hex(next()?).ok()?;
        let new_hub_key = PublicKey::from_hex(next()?).ok()?;
        let handover_signature = signature(next()?)?;
        let rotation_signature = signature(next()?)?;
        let old_hub_key = match next() {
            Some(text) => Some(PublicKey::from_hex(text).ok()?),
            None => None,
        };
        if next().is_some() {
            return None;
        }
        let recovery = Self {
            number,
            made_at,
            old_recovery_key,
            new_recovery_key,
            new_hub_key,
            handover_signature,
            rotation_signature,
        };
        Some((recovery, old_hub_key))
    }
}

/// A decimal number, its digits alone: no sign, and none past what a `u64`
/// holds.
fn decimal(text: &str) -> Option<u64> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A signature as 128 lower-case hex digits.
fn signature(text: &str) -> Option<Signature> {
    let (first, second) = (text.get(..KEY_BYTES * 2)?, text.get(KEY_BYTES * 2..)?);
    let mut low = [0; KEY_BYTES];
    let mut high = [0; KEY_BYTES];
    if !(decode_hex32(first, &mut low) && decode_hex32(second, &mut high)) {
        return None;
    }
    let mut bytes = [0; SIGNATURE_BYTES];
    bytes.get_mut(..KEY_BYTES)?.copy_from_slice(&low);
    bytes.get_mut(KEY_BYTES..)?.copy_from_slice(&high);
    Signature::from_bytes(bytes).ok()
}

/// Why a recovery can't follow the ones kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryRefused {
    /// Its number isn't one above the last one kept, or 1 with none kept.
    Number,
    /// Its old recovery key isn't the last one's new recovery key, or the
    /// hub key it replaced isn't the last one's new hub key.
    Chain,
}

/// The recoveries the hub keeps, oldest first: at most [`MAX_RECOVERIES`],
/// each numbered one above the one before and signed by the recovery key
/// the one before handed over to, each with the hub key it replaced where
/// the hub could read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubRecoveries {
    recoveries: Vec<Recovery>,
    /// The hub key each recovery replaced, beside it: `None` where its
    /// `hub-key` was lost or couldn't be read. Kept by the hub alone; a
    /// machine follows a recovery from its pinned recovery key, never
    /// from this.
    old_hub_keys: Vec<Option<PublicKey>>,
}

impl HubRecoveries {
    /// The recoveries, oldest first.
    pub fn as_slice(&self) -> &[Recovery] {
        &self.recoveries
    }

    /// The latest recovery, or `None` on a hub never recovered.
    pub fn last(&self) -> Option<&Recovery> {
        self.recoveries.last()
    }

    /// The number the next recovery takes: one above the last, 1 on a hub
    /// never recovered; `None` past the most a number holds.
    pub fn next_number(&self) -> Option<u32> {
        self.last()
            .map_or(Some(1), |last| last.number.checked_add(1))
    }

    /// Each hub key a kept recovery replaced, oldest first, with when that
    /// recovery was made: the first one's where it was kept, then each
    /// later one's, which the recovery before handed over to. The current
    /// key, the last one's new key, isn't among them. Floors these keys
    /// signed still prove a lease for a while (decision 194).
    pub fn replaced_hub_keys(&self) -> impl Iterator<Item = (&PublicKey, EpochSeconds)> {
        std::iter::once(self.old_hub_keys.first().and_then(Option::as_ref))
            .chain(
                self.recoveries
                    .iter()
                    .map(|recovery| Some(&recovery.new_hub_key)),
            )
            .zip(&self.recoveries)
            .filter_map(|(key, recovery)| key.map(|key| (key, recovery.made_at)))
    }

    /// The recoveries with `recovery` after them, which replaced the hub
    /// key `old_hub_key` where the hub could read it, the oldest let go of
    /// past [`MAX_RECOVERIES`]. The first one kept may start anywhere: the
    /// number of a recovery onto an empty data folder comes from the
    /// Recovery Kit (decision 185).
    pub fn with(
        &self,
        recovery: Recovery,
        old_hub_key: Option<PublicKey>,
    ) -> Result<Self, RecoveryRefused> {
        if let Some(last) = self.last() {
            if Some(recovery.number) != last.number.checked_add(1) {
                return Err(RecoveryRefused::Number);
            }
            if recovery.old_recovery_key != last.new_recovery_key
                || old_hub_key.is_some_and(|key| key != last.new_hub_key)
            {
                return Err(RecoveryRefused::Chain);
            }
        }
        let skip = (self.recoveries.len() + 1).saturating_sub(MAX_RECOVERIES);
        Ok(Self {
            recoveries: kept_after(&self.recoveries, skip, recovery),
            old_hub_keys: kept_after(&self.old_hub_keys, skip, old_hub_key),
        })
    }

    /// The text of `hub-recoveries`: one line each, oldest first.
    pub fn to_text(&self) -> String {
        self.recoveries.iter().zip(&self.old_hub_keys).fold(
            String::new(),
            |mut text, (recovery, old_hub_key)| {
                // Writing to a `String` can't fail.
                let _ = write!(text, "{}", recovery.line(old_hub_key.as_ref()));
                text
            },
        )
    }

    /// The recoveries `hub-recoveries` holds, or `None` for text that isn't
    /// one: a line that isn't a recovery, more than [`MAX_RECOVERIES`], or
    /// recoveries that don't follow each other.
    pub fn parse(text: &str) -> Option<Self> {
        let body = text.strip_suffix('\n').unwrap_or(text);
        if body.is_empty() {
            return Some(Self::default());
        }
        let mut kept = Self::default();
        for (count, line) in body.split('\n').enumerate() {
            if count >= MAX_RECOVERIES {
                return None;
            }
            let (recovery, old_hub_key) = Recovery::parse_line(line)?;
            kept = kept.with(recovery, old_hub_key).ok()?;
        }
        Some(kept)
    }
}

/// `all` past its first `skip`, then `last`.
fn kept_after<T: Clone>(all: &[T], skip: usize, last: T) -> Vec<T> {
    all.iter().skip(skip).cloned().chain([last]).collect()
}

#[cfg(test)]
mod tests;

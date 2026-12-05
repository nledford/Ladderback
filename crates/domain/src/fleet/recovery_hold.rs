//! The recovery hold (technical design §7.3; §16, decision 185): after a
//! hub is recovered onto an empty data folder from its Recovery Kit, it
//! grants no lease, moves no owner and runs no maintenance of its own until
//! [`HOLD`] has run on its monotonic clock, so every lease the dead hub
//! granted has lapsed on the machine that held it first (I1). The hold is
//! kept in the `hub-recovery-hold` file as `name = value` lines: when the
//! recovery was made (`recovered-at`, Unix seconds) and how long the hold
//! has run so far (`held-for`, whole seconds). The file stays after the
//! hold has run, so its history can still be read. Rules only: the time
//! run is counted, and the file read and written, elsewhere.

use crate::maintenance::START_WINDOW;
use crate::{SignedDuration, Timestamp};

/// How long the hold runs: a lease's life and the grace past it, the start
/// window's length, so a lease the dead hub renewed just before it stopped
/// has stopped binding first (decisions 147 and 185).
pub const HOLD: SignedDuration = START_WINDOW;

/// The most bytes the hold's file may have; two short lines take far fewer.
pub const MAX_HOLD_BYTES: usize = 256;

const RECOVERED_AT: &str = "recovered-at";
const HELD_FOR: &str = "held-for";

/// A recovery hold: when the recovery was made, and how long the hold has
/// run since, in whole seconds of the hub's monotonic time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryHold {
    recovered_at: Timestamp,
    held_for: SignedDuration,
}

/// Text that isn't a hold's file. The file is left as it is, and holds every
/// grant while it can't be read (decision 185).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRefused {
    /// More than [`MAX_HOLD_BYTES`].
    TooLong,
    /// The line, counted from 1, isn't one this file holds: not
    /// `name = value`, a name it doesn't know, one named twice, or a value
    /// that isn't a whole number of seconds at or after 0.
    Malformed { line: usize },
    /// A line the file must hold is missing.
    Missing { name: &'static str },
}

impl RecoveryHold {
    /// The hold of a recovery made at `recovered_at`, which hasn't run yet.
    pub const fn new(recovered_at: Timestamp) -> Self {
        Self {
            recovered_at,
            held_for: SignedDuration::ZERO,
        }
    }

    /// When the recovery was made.
    pub const fn recovered_at(&self) -> Timestamp {
        self.recovered_at
    }

    /// How long the hold has run, in whole seconds.
    pub const fn held_for(&self) -> SignedDuration {
        self.held_for
    }

    /// The hold once `more` has run on top: a negative `more` adds nothing,
    /// and the sum stops at the most a duration holds. Only whole seconds
    /// count, so a part of a second is never added.
    #[must_use]
    pub fn ran(self, more: SignedDuration) -> Self {
        let more = SignedDuration::from_secs(more.as_secs().max(0));
        Self {
            held_for: SignedDuration::from_secs(self.held_for.saturating_add(more).as_secs()),
            ..self
        }
    }

    /// Whether the hold has run its [`HOLD`]: the hub grants again.
    pub fn has_ended(&self) -> bool {
        self.held_for >= HOLD
    }

    /// How long the hold still runs: none once it has ended.
    pub fn left(&self) -> SignedDuration {
        HOLD.saturating_sub(self.held_for).max(SignedDuration::ZERO)
    }

    /// The hold from its file's text: `recovered-at` and `held-for`, each
    /// once, in any order, blank lines left out. Anything else refuses it.
    pub fn parse(text: &str) -> Result<Self, HoldRefused> {
        if text.len() > MAX_HOLD_BYTES {
            return Err(HoldRefused::TooLong);
        }
        let mut recovered_at = None;
        let mut held_for = None;
        for (index, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim().is_empty() {
                continue;
            }
            let malformed = HoldRefused::Malformed { line: index + 1 };
            let (name, value) = line.split_once('=').ok_or(malformed)?;
            let seconds = seconds(value.trim()).ok_or(malformed)?;
            let slot = match name.trim() {
                RECOVERED_AT => &mut recovered_at,
                HELD_FOR => &mut held_for,
                _ => return Err(malformed),
            };
            if slot.replace(seconds).is_some() {
                return Err(malformed);
            }
        }
        let recovered_at = recovered_at.ok_or(HoldRefused::Missing { name: RECOVERED_AT })?;
        let held_for = held_for.ok_or(HoldRefused::Missing { name: HELD_FOR })?;
        Ok(Self {
            recovered_at: Timestamp::from_second(recovered_at).map_err(|_| {
                HoldRefused::Malformed {
                    line: line_of(text, RECOVERED_AT),
                }
            })?,
            held_for: SignedDuration::from_secs(held_for),
        })
    }

    /// The file's text: `recovered-at`, then `held-for`, each ended by a
    /// line break.
    pub fn to_text(&self) -> String {
        format!(
            "{RECOVERED_AT} = {}\n{HELD_FOR} = {}\n",
            self.recovered_at.as_second(),
            self.held_for.as_secs()
        )
    }
}

/// A whole number of seconds at or after 0, in decimal digits alone.
fn seconds(value: &str) -> Option<i64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// The line, counted from 1, that names `name`.
fn line_of(text: &str, name: &str) -> usize {
    text.split('\n')
        .position(|line| {
            line.split_once('=')
                .is_some_and(|(found, _)| found.trim() == name)
        })
        .map_or(0, |index| index + 1)
}

#[cfg(test)]
mod tests;

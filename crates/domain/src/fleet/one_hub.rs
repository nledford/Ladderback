//! One hub per machine (I10; §7.1, §7.3; §16, decisions 120, 169 and 207):
//! a machine reports to at most one hub at a time, and a hub reports to no
//! other hub. The rule only: reading the pin and the hub setting is the
//! caller's.

/// What a machine knows of its pin of a hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinPresence {
    /// It pins no hub.
    Unpaired,
    /// It pins a hub, and reports to it.
    Paired,
    /// Its pin can't be read, so it can't tell whether it is paired.
    Unreadable,
}

/// Why a machine may not both serve as a hub and be paired with one (I10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneHubRefused {
    /// It pins a hub, or a pairing would leave it pinning one.
    Paired,
    /// Its pin can't be read, so it may be paired.
    PinUnreadable,
}

/// Whether a machine that `serves_as_hub` may be paired as `pin` says: a
/// machine that serves as no hub may, and a hub only while it pins none.
/// A pairing asks with [`PinPresence::Paired`], the state it would leave.
/// The machine leaves its hub with `ladderback unpair` first (decision 169).
pub fn decide_one_hub(serves_as_hub: bool, pin: PinPresence) -> Result<(), OneHubRefused> {
    match (serves_as_hub, pin) {
        (false, _) | (true, PinPresence::Unpaired) => Ok(()),
        (true, PinPresence::Paired) => Err(OneHubRefused::Paired),
        (true, PinPresence::Unreadable) => Err(OneHubRefused::PinUnreadable),
    }
}

#[cfg(test)]
mod tests;

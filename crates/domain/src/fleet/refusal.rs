//! A machine's connection its hub refused because the two builds don't
//! read each other's frames (#2031): which builds they were, and which side
//! a person upgrades. The hub decides it where a frame doesn't read, from
//! the build the machine's `Connect` named and its own.

use std::cmp::Ordering;

use crate::Timestamp;

use super::MachineVersion;

/// Two builds that don't read each other's frames: the hub's own, and the
/// one the machine's `Connect` named, none from a build older than the
/// check (or one whose `Connect` didn't name a build that reads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionMismatch {
    pub hub: Option<MachineVersion>,
    pub machine: Option<MachineVersion>,
}

/// Which side runs the older build, so which a person upgrades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Older {
    /// The machine runs an older release than the hub.
    Machine,
    /// The hub runs an older release than the machine.
    Hub,
    /// The same release in another build, or a version that doesn't read
    /// as SemVer: neither is older by release.
    AnotherBuild,
    /// The machine named no build: it is older than this check.
    BeforeTheCheck,
}

impl VersionMismatch {
    /// The mismatch between the `hub`'s build and the `machine`'s, none
    /// when both named the same build: a frame that doesn't read between
    /// two of the same build is a fault, not a skew.
    pub fn between(hub: Option<MachineVersion>, machine: Option<MachineVersion>) -> Option<Self> {
        if hub.is_some() && hub == machine {
            return None;
        }
        Some(Self { hub, machine })
    }

    /// Which side runs the older build.
    pub fn older(&self) -> Older {
        let Some(machine) = &self.machine else {
            return Older::BeforeTheCheck;
        };
        match self.hub.as_ref().and_then(|hub| machine.against(hub)) {
            Some(Ordering::Less) => Older::Machine,
            Some(Ordering::Greater) => Older::Hub,
            Some(Ordering::Equal) | None => Older::AnotherBuild,
        }
    }
}

/// A machine's connection the hub refused while it said who it was, at
/// `at` on the hub's clock, and the builds that didn't read each other's
/// frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedConnection {
    pub at: Timestamp,
    pub mismatch: VersionMismatch,
}

#[cfg(test)]
mod tests;

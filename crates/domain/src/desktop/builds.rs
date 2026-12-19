//! Whether the tray and the daemon are builds that read each other
//! (§3.1 "Build"; decision 242, "Version skew is a state too, read
//! first"). Between releases the API changes in place, so only the same
//! build reads the other; from 1.0, a release reads an older tray's minor.

use std::cmp::Ordering;

use crate::updates::Version;

/// The fewest hex digits of a commit compared: as many as `git`'s short
/// hash, so two hashes that share fewer are never taken for one commit.
pub const SHORTEST_COMMIT: usize = 7;

/// The most hex digits a commit has: a SHA-256 object name.
pub const LONGEST_COMMIT: usize = 64;

/// The commit a build came from, as its hex digits: between
/// [`SHORTEST_COMMIT`] and [`LONGEST_COMMIT`] of them, kept in lowercase.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Commit(String);

/// The text isn't a commit's hash this reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidCommit;

impl Commit {
    /// The commit `text` names: hex digits, in either case, as many as
    /// [`SHORTEST_COMMIT`] to [`LONGEST_COMMIT`].
    pub fn parse(text: &str) -> Result<Self, InvalidCommit> {
        let length = (SHORTEST_COMMIT..=LONGEST_COMMIT).contains(&text.len());
        if !length || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(InvalidCommit);
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    /// Whether the two name one commit: the shorter hash is the start of
    /// the longer.
    pub fn is(&self, other: &Self) -> bool {
        self.0.starts_with(&other.0) || other.0.starts_with(&self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A build (§3.1): its version, the commit it came from when it knows it,
/// whether tracked files had changes (dirty), and whether the commit is
/// its version's release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub version: Version,
    pub commit: Option<Commit>,
    pub dirty: bool,
    pub release: bool,
}

/// Which side of a different build is older, so which a person updates
/// or restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Older {
    /// The daemon runs an older version than the tray.
    Daemon,
    /// The tray is an older version than the daemon.
    Tray,
    /// Another build of the same version: neither is older, as
    /// `fleet::Older::AnotherBuild` says of a machine and its hub.
    AnotherBuild,
}

/// Whether the `tray`'s build reads the `daemon`'s: `None` when it does,
/// else which side is older.
///
/// - Both clean release builds: before 1.0 (either version's major is 0),
///   or when either is a prerelease, the versions are equal; from 1.0 the
///   majors are equal and the daemon's minor is at least the tray's, since
///   a tray may use what its minor added. A release is read by its version
///   alone, so its commit isn't compared, and a release stamped with none
///   still reads by its version.
/// - Otherwise the two are the same build: the same commit, compared over
///   the shorter hash, and the same dirty. A build with no commit matches
///   none.
pub fn skew(tray: &Build, daemon: &Build) -> Option<Older> {
    let clean_releases = tray.release && daemon.release && !tray.dirty && !daemon.dirty;
    let reads = if clean_releases {
        let (tray, daemon) = (&tray.version, &daemon.version);
        tray.major() == daemon.major()
            && if tray.major() == 0 || tray.is_prerelease() || daemon.is_prerelease() {
                tray == daemon
            } else {
                daemon.minor() >= tray.minor()
            }
    } else {
        tray.dirty == daemon.dirty
            && matches!((&tray.commit, &daemon.commit), (Some(ours), Some(its)) if ours.is(its))
    };
    if reads {
        return None;
    }
    Some(match tray.version.cmp(&daemon.version) {
        Ordering::Less => Older::Tray,
        Ordering::Greater => Older::Daemon,
        Ordering::Equal => Older::AnotherBuild,
    })
}

#[cfg(test)]
mod tests;

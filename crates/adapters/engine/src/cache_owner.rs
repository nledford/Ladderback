//! Which data folders use a repository's cache (technical design §4.1, §16
//! decisions 61 and 250; #2535).
//!
//! Several Ladderbacks of one user can share one cache folder: the cache
//! folder comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from
//! the data folder. Each data folder therefore claims the repository caches
//! its workers use, with a file in the repository's folder of the cache
//! (`<repository ID>/owners/<claim>`) that holds the data folder's agent ID,
//! its identity on disk (`<device>:<inode>`) and its path, and tidying the
//! cache at start removes a repository's cache
//! only once no other data folder claims it: none that still exists, and
//! none that renewed its claim in the last 30 days.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::cache_lock::create_private_dir;

/// The folder in a repository's folder of the cache that holds the claims
/// on its cache, one file for each data folder.
pub(crate) const CLAIMS: &str = "owners";

/// How long a claim whose data folder this one can't see keeps its cache
/// after its last renewal, and a cache no data folder claims after a start
/// first finds it so (§16 decision 250).
pub(crate) const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The data folder a daemon runs on, as the claims on the repository
/// caches it uses name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheOwner {
    /// The data folder's path, its links resolved.
    folder: PathBuf,
    /// The agent ID the data folder holds.
    agent: String,
    /// The folder's device and inode, `<device>:<inode>`, as its claims
    /// hold them. Empty where they can't be read.
    identity: String,
    /// What tells the folder apart from a copy at the same path, as a
    /// copied volume in another container: its inode, which a rename keeps.
    /// The device isn't, since its number can change across a reboot or a
    /// remount.
    inode: String,
    /// The name of its claim in a repository's claims: the 64-bit FNV-1a
    /// hash of its agent ID, inode and path, in 16 lowercase hex digits.
    /// Two data folders whose hashes were the same would share a claim.
    name: String,
}

/// The claims on one repository's cache, as the data folder that tidies
/// sees them.
#[derive(Debug, Default)]
pub(crate) struct Claims {
    /// This data folder's own claims: the one it makes, and those it made
    /// at a path that now leads to it.
    pub(crate) mine: Vec<PathBuf>,
    /// The claims of data folders that are gone: moved or removed, and not
    /// renewed for 30 days.
    pub(crate) gone: Vec<PathBuf>,
    /// Whether another data folder claims it, or a claim that can't be read
    /// may be one's.
    pub(crate) others: bool,
}

impl CacheOwner {
    /// The owner the data folder `data_dir` is, which holds the agent ID
    /// `agent`: the same folder, reached through a link or not, is the same
    /// owner, and another at the same path, as in another container, or a
    /// copy put in its place, isn't.
    pub fn of_data_folder(data_dir: &Path, agent: &str) -> Self {
        let folder = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
        let identity = identity_of(&folder);
        let inode = inode_of(identity.as_bytes()).to_vec();
        let mut named = agent.as_bytes().to_vec();
        named.push(0);
        named.extend_from_slice(&inode);
        named.push(0);
        named.extend_from_slice(folder.as_os_str().as_encoded_bytes());
        let name = format!("{:016x}", fnv1a(&named));
        Self {
            folder,
            agent: agent.to_owned(),
            identity,
            inode: String::from_utf8_lossy(&inode).into_owned(),
            name,
        }
    }

    /// Claims the cache of the repository whose folder in the cache folder
    /// is `repository_dir`, making the folders it needs, 0700, or renews
    /// the claim already there.
    ///
    /// # Errors
    ///
    /// The OS's reason when the claim can't be written, or the claims'
    /// folder is a link or a file.
    pub fn claim(&self, repository_dir: &Path) -> io::Result<()> {
        self.claim_after(repository_dir, || {})
    }

    /// [`Self::claim`], with `between` run after the claims' folder is
    /// made and before the claim is written.
    fn claim_after(&self, repository_dir: &Path, between: impl FnOnce()) -> io::Result<()> {
        let claims = repository_dir.join(CLAIMS);
        create_private_dir(&claims)?;
        between();
        // Another data folder's start may have removed the cache meanwhile:
        // once more, the claims' folder made again.
        self.write_claim(&claims).or_else(|_| {
            create_private_dir(&claims)?;
            self.write_claim(&claims)
        })
    }

    /// Writes or renews this data folder's claim in the claims' folder
    /// `claims`.
    fn write_claim(&self, claims: &Path) -> io::Result<()> {
        self.write_claim_between(claims, || {})
    }

    /// [`Self::write_claim`], with `between` run once the claim is staged
    /// and before it is named as a claim.
    fn write_claim_between(&self, claims: &Path, between: impl FnOnce()) -> io::Result<()> {
        // Nothing is written through a link named as the claims' folder.
        if !fs::symlink_metadata(claims)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is not a folder", claims.display()),
            ));
        }
        let mut held = self.agent.as_bytes().to_vec();
        held.push(b'\n');
        held.extend_from_slice(self.identity.as_bytes());
        held.push(b'\n');
        held.extend_from_slice(self.folder.as_os_str().as_encoded_bytes());
        let claim = claims.join(&self.name);
        // One that holds what this data folder would write is renewed;
        // one that doesn't, as one cut short, is written again.
        if fs::symlink_metadata(&claim).is_ok_and(|claimed| claimed.is_file())
            && read_claim(&claim).is_ok_and(|found| found == held)
        {
            return unfollowed()
                .write(true)
                .open(&claim)?
                .set_modified(SystemTime::now());
        }
        // Written whole before it is named as a claim, so that no tidying
        // reads half a claim and takes it for another data folder's; each
        // write stages its own file, made new, never through a link.
        let staged = claims.join(format!(
            "{}.{}.{}.partial",
            self.name,
            std::process::id(),
            STAGED.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = unfollowed().write(true).create_new(true).open(&staged)?;
        let written = file.write_all(&held).and_then(|()| {
            drop(file);
            between();
            fs::rename(&staged, &claim)
        });
        if written.is_err() {
            // Nothing staged is left behind; it was this write's own.
            fs::remove_file(&staged).ok();
        }
        written
    }

    /// The claims on the cache of the repository whose folder is
    /// `repository_dir`, at `now`. A claims' folder that isn't there, or is
    /// a link, holds none; a file in it not named as a claim, or not a
    /// regular file, is none.
    ///
    /// # Errors
    ///
    /// The OS's reason when the claims' folder can't be read.
    pub(crate) fn claims(&self, repository_dir: &Path, now: SystemTime) -> io::Result<Claims> {
        let folder = repository_dir.join(CLAIMS);
        let mut claims = Claims::default();
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(claims),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(claims),
            Err(error) => return Err(error),
        }
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let is_claim = entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry.file_name().to_str().is_some_and(is_claim_name);
            if !is_claim {
                continue;
            }
            if entry.file_name() == OsStr::new(&self.name) {
                claims.mine.push(entry.path());
                continue;
            }
            let held = read_claim(&entry.path()).ok();
            let Some(Held {
                agent,
                identity,
                path,
            }) = held.as_deref().and_then(Held::parse)
            else {
                // What no data folder's claim holds may still be some
                // data folder's.
                claims.others = true;
                continue;
            };
            if agent == self.agent.as_bytes()
                && inode_of(identity) == self.inode.as_bytes()
                && fs::canonicalize(path).is_ok_and(|folder| folder == self.folder)
            {
                // Made by this folder at a path that now leads to it, as an
                // old path linked to the folder moved from it.
                claims.mine.push(entry.path());
            } else if is_gone(path) && renewed_before(&entry.path(), now) {
                claims.gone.push(entry.path());
            } else {
                // A data folder that is there, one that can't be looked at,
                // or one this one can't see that renewed its claim lately:
                // it may run a daemon that uses this cache.
                claims.others = true;
            }
        }
        Ok(claims)
    }
}

/// What a claim holds: an agent ID, an identity and a path, a line each,
/// the path's line the rest of the claim.
struct Held<'a> {
    agent: &'a [u8],
    identity: &'a [u8],
    path: &'a Path,
}

impl<'a> Held<'a> {
    fn parse(held: &'a [u8]) -> Option<Self> {
        let (agent, rest) = line(held)?;
        let (identity, path) = line(rest)?;
        Some(Self {
            agent,
            identity,
            path: path_of(path)?,
        })
    }
}

/// The inode in an identity, `<device>:<inode>`: what follows its last
/// colon.
fn inode_of(identity: &[u8]) -> &[u8] {
    identity
        .rsplit(|byte| *byte == b':')
        .next()
        .unwrap_or(identity)
}

/// The bytes before the first line break in `held`, and those after it.
fn line(held: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = held.iter().position(|byte| *byte == b'\n')?;
    Some((held.get(..at)?, held.get(at.checked_add(1)?..)?))
}

/// The device and inode of the folder `folder`, `<dev>:<ino>`.
#[cfg(unix)]
fn identity_of(folder: &Path) -> String {
    use std::os::unix::fs::MetadataExt;

    fs::metadata(folder)
        .map(|found| format!("{}:{}", found.dev(), found.ino()))
        .unwrap_or_default()
}

/// No identity: Ladderback targets macOS and Linux.
#[cfg(not(unix))]
fn identity_of_other(_folder: &Path) -> String {
    String::new()
}

#[cfg(not(unix))]
use identity_of_other as identity_of;

/// Whether the claim at `claim` was last renewed more than [`KEPT_FOR`]
/// before `now`. A claim whose date can't be read wasn't.
pub(crate) fn renewed_before(claim: &Path, now: SystemTime) -> bool {
    fs::symlink_metadata(claim)
        .and_then(|claim| claim.modified())
        .ok()
        .and_then(|renewed| now.duration_since(renewed).ok())
        .is_some_and(|since| since > KEPT_FOR)
}

/// The most of a claim that is read: 256 bytes for an agent ID's line and
/// Linux's `PATH_MAX`, 4096, past macOS's. A path that long is one the OS
/// refuses to look at, so a claim cut there never counts as a data folder
/// that is gone.
const LONGEST_CLAIM: u64 = 4352;

/// How many claims this process has staged: each its own file.
static STAGED: AtomicU64 = AtomicU64::new(0);

/// Options that open a file only as itself, never through a link, private
/// to its user when they make it.
fn unfollowed() -> fs::OpenOptions {
    let mut options = fs::File::options();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options
            .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
            .mode(0o600);
    }
    options
}

/// What the claim at `path` holds, up to [`LONGEST_CLAIM`] bytes.
fn read_claim(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;

    let mut held = Vec::new();
    fs::File::open(path)?
        .take(LONGEST_CLAIM)
        .read_to_end(&mut held)?;
    Ok(held)
}

/// Whether `name` is one a claim has: 16 lowercase hex digits.
fn is_claim_name(name: &str) -> bool {
    name.len() == 16
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether the data folder a claim names by its path, `path`, is gone.
fn is_gone(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// The path a claim holds, as its data folder wrote it.
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> Option<&Path> {
    use std::os::unix::ffi::OsStrExt;

    (!bytes.is_empty()).then(|| Path::new(OsStr::from_bytes(bytes)))
}

/// The path a claim holds, as far as it is UTF-8: Ladderback targets macOS
/// and Linux.
#[cfg(not(unix))]
fn path_of_other(bytes: &[u8]) -> Option<&Path> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|path| !path.is_empty())
        .map(Path::new)
}

#[cfg(not(unix))]
use path_of_other as path_of;

/// The 64-bit FNV-1a hash of `bytes`: stable across builds and platforms,
/// unlike the standard library's hasher, so a claim keeps its name.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another data folder's start removes the claims' folder of a cache
    /// it removes, between this one making that folder and writing its
    /// claim in it: the claim is written all the same.
    #[test]
    fn a_claims_folder_removed_while_a_claim_is_made_is_made_again() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let owner = CacheOwner::of_data_folder(&folder, "agent");
        let repository = scratch.path().join("cache").join("ab".repeat(32));

        owner
            .claim_after(&repository, || {
                fs::remove_dir_all(&repository).unwrap();
            })
            .unwrap();

        let claims: Vec<_> = fs::read_dir(repository.join(CLAIMS))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(claims, [OsStr::new(&owner.name)]);
    }

    /// What it holds, as this data folder writes it.
    fn held_by(owner: &CacheOwner) -> Vec<u8> {
        let mut held = format!("{}\n{}\n", owner.agent, owner.identity).into_bytes();
        held.extend_from_slice(owner.folder.as_os_str().as_encoded_bytes());
        held
    }

    /// A link put where a claim used to be staged leads nowhere the claim
    /// is written: what it points to is left as it was.
    #[cfg(unix)]
    #[test]
    fn a_link_where_a_claim_is_staged_is_never_followed() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let owner = CacheOwner::of_data_folder(&folder, "agent");
        let claims = scratch
            .path()
            .join("cache")
            .join("ab".repeat(32))
            .join(CLAIMS);
        fs::create_dir_all(&claims).unwrap();
        let outside = scratch.path().join("outside");
        fs::write(&outside, b"untouched").unwrap();
        std::os::unix::fs::symlink(&outside, claims.join(format!("{}.partial", owner.name)))
            .unwrap();

        owner.claim(claims.parent().unwrap()).unwrap();

        assert_eq!(fs::read(&outside).unwrap(), b"untouched");
        assert_eq!(fs::read(claims.join(&owner.name)).unwrap(), held_by(&owner));
    }

    /// Two claims written at once for one repository, as by a start and a
    /// worker taking a slot, each stage their own: both succeed, and the
    /// claim is whole.
    #[test]
    fn two_claims_written_at_once_leave_one_whole_claim() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let owner = CacheOwner::of_data_folder(&folder, "agent");
        let claims = scratch
            .path()
            .join("cache")
            .join("ab".repeat(32))
            .join(CLAIMS);
        fs::create_dir_all(&claims).unwrap();
        let mut second = None;

        let first = owner.write_claim_between(&claims, || {
            second = Some(owner.write_claim(&claims));
        });

        assert!(first.is_ok(), "{first:?}");
        assert!(matches!(second, Some(Ok(()))), "{second:?}");
        assert_eq!(fs::read(claims.join(&owner.name)).unwrap(), held_by(&owner));
        let left: Vec<_> = fs::read_dir(&claims)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, [OsStr::new(&owner.name)], "nothing staged is left");
    }

    /// A claim this data folder's name has that doesn't hold what it would
    /// write, as one cut short, is written again whole.
    #[test]
    fn a_malformed_claim_is_written_again_whole() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("data");
        fs::create_dir_all(&folder).unwrap();
        let owner = CacheOwner::of_data_folder(&folder, "agent");
        let repository = scratch.path().join("cache").join("ab".repeat(32));
        fs::create_dir_all(repository.join(CLAIMS)).unwrap();
        fs::write(repository.join(CLAIMS).join(&owner.name), b"age").unwrap();

        owner.claim(&repository).unwrap();

        assert_eq!(
            fs::read(repository.join(CLAIMS).join(&owner.name)).unwrap(),
            held_by(&owner)
        );
    }

    /// A claim's name lasts across builds: the one a data folder's path
    /// gets is FNV-1a's, checked against the algorithm's published
    /// vectors.
    #[test]
    fn a_claims_name_is_the_fnv1a_hash_of_the_path() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }
}

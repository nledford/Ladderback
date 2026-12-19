//! Which data folders use a repository's cache (technical design §4.1, §16
//! decisions 61 and 250; #2535).
//!
//! Several Ladderbacks of one user can share one cache folder: the cache
//! folder comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from
//! the data folder. Each data folder therefore claims the repository caches
//! its workers use, with a file in the repository's folder of the cache
//! (`<repository ID>/owners/<claim>`) that holds the data folder's path, and
//! tidying the cache at start removes a repository's cache only once no data
//! folder that still exists claims it.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cache_lock::create_private_dir;

/// The folder in a repository's folder of the cache that holds the claims
/// on its cache, one file for each data folder.
pub(crate) const CLAIMS: &str = "owners";

/// The data folder a daemon runs on, as the claims on the repository
/// caches it uses name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheOwner {
    /// The data folder's path, its links resolved.
    folder: PathBuf,
    /// The name of its claim in a repository's claims: the 64-bit FNV-1a
    /// hash of its path, in 16 lowercase hex digits. Two data folders whose
    /// paths had the same hash would share a claim.
    name: String,
}

/// The claims on one repository's cache, as the data folder that tidies
/// sees them.
#[derive(Debug, Default)]
pub(crate) struct Claims {
    /// This data folder's own claim.
    pub(crate) mine: Option<PathBuf>,
    /// The claims of data folders that are gone: moved, or removed.
    pub(crate) gone: Vec<PathBuf>,
    /// Whether another data folder that still exists claims it, or one
    /// whose claim can't be read may.
    pub(crate) others: bool,
}

impl CacheOwner {
    /// The owner the data folder `data_dir` is: the same folder, reached
    /// through a link or not, is the same owner.
    pub fn of_data_folder(data_dir: &Path, agent: &str) -> Self {
        let _ = agent;
        let folder = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
        let name = format!("{:016x}", fnv1a(folder.as_os_str().as_encoded_bytes()));
        Self { folder, name }
    }

    /// Claims the cache of the repository whose folder in the cache folder
    /// is `repository_dir`, making the folders it needs, 0700. A claim
    /// already there is left as it is.
    ///
    /// # Errors
    ///
    /// The OS's reason when the claim can't be written, or the claims'
    /// folder is a link or a file.
    pub fn claim(&self, repository_dir: &Path) -> io::Result<()> {
        let claims = repository_dir.join(CLAIMS);
        create_private_dir(&claims)?;
        // Nothing is written through a link named as the claims' folder.
        if !fs::symlink_metadata(&claims)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is not a folder", claims.display()),
            ));
        }
        let claim = claims.join(&self.name);
        if fs::symlink_metadata(&claim).is_ok_and(|claimed| claimed.is_file()) {
            return Ok(());
        }
        // Written whole before it is named as a claim, so that no tidying
        // reads half a path, takes it for a data folder that is gone and
        // removes a cache in use.
        let partial = claims.join(format!("{}.partial", self.name));
        fs::write(&partial, self.folder.as_os_str().as_encoded_bytes())?;
        fs::rename(&partial, &claim)
    }

    /// [`Self::claim`], with `between` run after the claims' folder is
    /// made and before the claim is written.
    fn claim_after(&self, repository_dir: &Path, between: impl FnOnce()) -> io::Result<()> {
        let _ = (repository_dir, between);
        todo!()
    }

    /// The claims on the cache of the repository whose folder is
    /// `repository_dir`. A claims' folder that isn't there, or is a link,
    /// holds none; a file in it not named as a claim, or not a regular
    /// file, is none.
    ///
    /// # Errors
    ///
    /// The OS's reason when the claims' folder can't be read.
    pub(crate) fn claims(&self, repository_dir: &Path) -> io::Result<Claims> {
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
                claims.mine = Some(entry.path());
                continue;
            }
            match read_claim(&entry.path()) {
                Ok(path) if is_gone(&path) => claims.gone.push(entry.path()),
                // A data folder that is there, or one that can't be looked
                // at: it may run a daemon that uses this cache.
                _ => claims.others = true,
            }
        }
        Ok(claims)
    }
}

/// The most of a claim that is read: Linux's `PATH_MAX`, past macOS's. A
/// path that long is one the OS refuses to look at, so a claim cut there
/// never counts as a data folder that is gone.
const LONGEST_PATH: u64 = 4096;

/// What the claim at `path` holds, up to [`LONGEST_PATH`] bytes.
fn read_claim(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;

    let mut held = Vec::new();
    fs::File::open(path)?
        .take(LONGEST_PATH)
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
fn is_gone(path: &[u8]) -> bool {
    path_of(path).is_some_and(|path| {
        matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
    })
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
fn path_of(bytes: &[u8]) -> Option<&Path> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|path| !path.is_empty())
        .map(Path::new)
}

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

//! Which data folders use a repository's cache (technical design §4.1, §16
//! decisions 61 and 250; #2535).
//!
//! Several Ladderbacks of one user can share one cache folder: the cache
//! folder comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from
//! the data folder. Each data folder therefore claims the repository caches
//! its workers use, and tidying the cache at start removes a repository's
//! cache only once no data folder that still exists claims it.

use std::io;
use std::path::{Path, PathBuf};

/// The data folder a daemon runs on, as the claims on the repository
/// caches it uses name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheOwner {
    /// The data folder's path, its links resolved.
    folder: PathBuf,
    /// The name of its claim in a repository's `owners` folder.
    name: String,
}

impl CacheOwner {
    /// The owner the data folder `data_dir` is.
    pub fn of_data_folder(data_dir: &Path) -> Self {
        let _ = data_dir;
        todo!()
    }

    /// Claims the cache of the repository whose folder in the cache folder
    /// is `repository_dir`, making the folders it needs.
    ///
    /// # Errors
    ///
    /// The OS's reason when the claim can't be written.
    pub fn claim(&self, repository_dir: &Path) -> io::Result<()> {
        let _ = (repository_dir, &self.folder, &self.name);
        todo!()
    }
}

/// The 64-bit FNV-1a hash of `bytes`: stable across builds and platforms,
/// unlike the standard library's hasher, so a claim keeps its name.
fn fnv1a(bytes: &[u8]) -> u64 {
    let _ = bytes;
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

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

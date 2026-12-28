//! The operating-system user this process runs as, by name: who ran
//! `ladderback recovery-kit`, as `hub.recovery_kit_viewed` names them
//! (§11; §16, decision 120, "The recovery key"); and the accounts and
//! groups the proxy socket names (§10.1, decision 214).

/// The name of the user this process runs as, or `None` when the system
/// gives none. On Unix it is the effective user's entry in the user
/// database, never `USER`, which any caller can set.
#[cfg(unix)]
pub fn name() -> Option<String> {
    nix::unistd::User::from_uid(nix::unistd::geteuid())
        .ok()
        .flatten()
        .map(|user| user.name)
}

/// The name of the user this process runs as, or `None` when the system
/// gives none.
#[cfg(not(unix))]
pub fn name_other() -> Option<String> {
    std::env::var("USERNAME").ok()
}

/// The effective user ID this process runs as, for naming a path only this
/// user can reach without a user-database lookup.
#[cfg(unix)]
pub fn current_uid() -> u32 {
    nix::unistd::geteuid().as_raw()
}

/// The effective user ID this process runs as, for naming a path only this
/// user can reach without a user-database lookup.
#[cfg(not(unix))]
pub fn current_uid_other() -> u32 {
    0
}

/// Whether the user this process runs as owns `folder`: only the data
/// folder's owner may show or confirm the hub's Recovery Kit (decision
/// 121, "The Recovery Kit"). On Unix the folder's owner is compared with
/// the effective user, never with a name any caller can set.
#[cfg(unix)]
pub fn owns(folder: &std::path::Path) -> std::io::Result<bool> {
    owned_by(folder, nix::unistd::geteuid().as_raw())
}

/// Whether the user this process runs as owns `folder`. Outside Unix the
/// data folder lies in the user's own profile, which only its user and the
/// system's administrators reach.
#[cfg(not(unix))]
pub fn owns_other(_folder: &std::path::Path) -> std::io::Result<bool> {
    Ok(true)
}

#[cfg(not(unix))]
pub use current_uid_other as current_uid;
#[cfg(not(unix))]
pub use name_other as name;
#[cfg(not(unix))]
pub use owns_other as owns;

/// The user ID of the account `name` in the user database, or `None` when
/// it has no such account.
#[cfg(unix)]
pub fn user_id(name: &str) -> std::io::Result<Option<u32>> {
    Ok(nix::unistd::User::from_name(name)
        .map_err(std::io::Error::from)?
        .map(|user| user.uid.as_raw()))
}

/// The group ID of the group `name` in the group database, or `None` when
/// it has no such group.
#[cfg(unix)]
pub fn group_id(name: &str) -> std::io::Result<Option<u32>> {
    Ok(nix::unistd::Group::from_name(name)
        .map_err(std::io::Error::from)?
        .map(|group| group.gid.as_raw()))
}

/// Whether the user numbered `uid` owns `folder`.
#[cfg(unix)]
fn owned_by(folder: &std::path::Path, uid: u32) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(std::fs::metadata(folder)?.uid() == uid)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_user_who_made_a_folder_owns_it() {
        let folder = tempfile::tempdir().unwrap();
        let me = nix::unistd::geteuid().as_raw();
        assert!(owned_by(folder.path(), me).unwrap());
        assert!(owns(folder.path()).unwrap());
    }

    #[test]
    fn another_user_doesnt_own_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let other = nix::unistd::geteuid().as_raw().wrapping_add(1);
        assert!(!owned_by(folder.path(), other).unwrap());
        // The root folder is root's: it is this process's only when it
        // runs as root.
        assert_eq!(
            owns(std::path::Path::new("/")).unwrap(),
            nix::unistd::geteuid().is_root()
        );
    }

    #[test]
    fn an_account_and_a_group_are_found_by_name() {
        let me = nix::unistd::User::from_uid(nix::unistd::geteuid())
            .unwrap()
            .unwrap();
        assert_eq!(user_id(&me.name).unwrap(), Some(me.uid.as_raw()));
        let group = nix::unistd::Group::from_gid(me.gid).unwrap().unwrap();
        assert_eq!(group_id(&group.name).unwrap(), Some(me.gid.as_raw()));
    }

    #[test]
    fn an_account_or_a_group_that_isnt_there_is_none() {
        assert_eq!(user_id("ladderback-no-such-account").unwrap(), None);
        assert_eq!(group_id("ladderback-no-such-group").unwrap(), None);
    }

    #[test]
    fn a_folder_that_isnt_there_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert!(owns(&folder.path().join("gone")).is_err());
    }
}

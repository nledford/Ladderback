//! The operating-system user this process runs as, by name: who ran
//! `ladderback recovery-kit`, as `hub.recovery_kit_viewed` names them
//! (§11; §16, decision 120, "The recovery key").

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
pub fn name() -> Option<String> {
    std::env::var("USERNAME").ok()
}

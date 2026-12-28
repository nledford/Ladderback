use super::*;

/// A data folder another process holds, or a lock that couldn't be taken, as
/// the message for whoever started the daemon.
/// The folder of the prunes' deletion holds in `data_dir`, made owner-only
/// if it isn't there. One that can't be made is logged: each prune then
/// can't take its hold, and deletes nothing.
pub(super) fn deletion_holds(data_dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::DirBuilderExt as _;

    let holds = data_dir.join(domain::fleet::DELETION_HOLDS);
    if let Err(error) = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&holds)
    {
        log::warn!(
            "the folder of the prunes' deletion holds can't be made, so no prune will delete: \
             {error}"
        );
    }
    holds
}

pub(crate) fn lock_refused(data_dir: &std::path::Path, error: LockError) -> Refused {
    let [named, unnamed] = DATA_DIR_IN_USE;
    match error {
        LockError::InUse { holder: Some(pid) } => Refused {
            message: named,
            args: vec![("path", text(data_dir.display())), ("pid", text(pid))],
        },
        LockError::InUse { holder: None } => Refused {
            message: unnamed,
            args: vec![("path", text(data_dir.display()))],
        },
        LockError::Unavailable { detail } => Refused {
            message: msg::CLI_CANNOT_LOCK_DATA_DIR,
            args: vec![
                ("path", text(data_dir.join(LOCK_FILE).display())),
                ("detail", text(detail)),
            ],
        },
    }
}

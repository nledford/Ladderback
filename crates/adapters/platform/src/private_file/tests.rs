use std::fs;
use std::io::Write as _;

use super::*;

#[test]
fn the_new_file_holds_what_is_written_and_only_its_owner_can_read_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kit.txt");
    create_new(&path).unwrap().write_all(b"canary kit").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "canary kit");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the mode is {mode:o}");
    }
}

#[test]
fn a_file_already_there_is_left_as_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kit.txt");
    fs::write(&path, "kept").unwrap();
    let refused = create_new(&path).map(|_| ()).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&path).unwrap(), "kept");
}

#[cfg(unix)]
#[test]
fn a_link_already_there_is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("elsewhere");
    let path = folder.path().join("kit.txt");
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let refused = create_new(&path).map(|_| ()).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert!(!target.exists(), "the link's target was made");
}

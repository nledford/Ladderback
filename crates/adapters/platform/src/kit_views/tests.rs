use super::*;

fn view(way: KitWay) -> KitView {
    KitView {
        act: KitAct::Viewed,
        way,
        at: Timestamp::from_second(1_800_000_000).unwrap(),
        viewer: KitViewer::OsUser(OsUserName::parse("admin").unwrap()),
        peer: Some(IpAddr::from([0x2001, 0xdb8, 0, 0, 0, 0, 0, 7])),
    }
}

#[tokio::test]
async fn the_file_meets_the_kit_views_contract() {
    let data = tempfile::tempdir().unwrap();
    app::contract::kit_views::run(&FileKitViews::in_data_dir(data.path())).await;
}

/// The command records a view in its own process, and the daemon finds it:
/// each reads the file, never a copy of its own.
#[tokio::test]
async fn a_view_recorded_by_another_process_is_found() {
    let data = tempfile::tempdir().unwrap();
    let command = FileKitViews::in_data_dir(data.path());
    let daemon = FileKitViews::in_data_dir(data.path());
    command.record(view(KitWay::Command)).await.unwrap();
    assert_eq!(daemon.untold().await, Ok(vec![view(KitWay::Command)]));
}

/// A child another thread starts holds a copy of every descriptor of the
/// process until its `exec` (decision 58), the lock file's too, and the copy
/// shares the open file description that holds the lock: views let go of
/// meanwhile must still leave the lock free, as a duplicate here stands in
/// for the copy.
#[test]
fn views_let_go_of_free_their_lock_while_a_duplicate_is_open() {
    let data = tempfile::tempdir().unwrap();
    let held = Held {
        folder: data.path().to_owned(),
        _lock: locked(data.path()).unwrap(),
    };
    let _duplicate = held._lock.try_clone().unwrap();
    drop(held);
    let lock_file = File::open(data.path().join(LOCK_FILE)).unwrap();
    assert!(
        lock_file.try_lock().is_ok(),
        "the views' lock stayed held through the duplicate"
    );
}

/// A user named `admin` is still the user, not the signed-in admin.
#[tokio::test]
async fn a_user_named_admin_is_read_back_as_that_user() {
    let data = tempfile::tempdir().unwrap();
    let views = FileKitViews::in_data_dir(data.path());
    views.record(view(KitWay::Command)).await.unwrap();
    assert_eq!(views.last().await, Ok(Some(view(KitWay::Command))));
}

#[tokio::test]
async fn a_file_that_holds_no_views_is_damaged_and_left_as_it_is() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join(VIEWS_FILE);
    for text in [
        "untold page 2027-01-15T08:00:00Z - admin extra\n",
        "untold page 2027-01-15T08:00:00Z - admin confirmed again\n",
        "seen page 2027-01-15T08:00:00Z - admin\n",
        "untold page yesterday - admin\n",
        "untold page 2027-01-15T08:00:00Z 300.1.1.1 admin\n",
        "untold page 2027-01-15T08:00:00Z - nick\n",
        "untold glance 2027-01-15T08:00:00Z - admin\n",
    ] {
        fs::write(&path, text).unwrap();
        let views = FileKitViews::in_data_dir(data.path());
        assert_eq!(views.last().await, Err(KitViewsError::Damaged), "{text}");
        assert_eq!(
            views.record(view(KitWay::Page)).await,
            Err(KitViewsError::Damaged)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    fs::write(&path, "x".repeat(MAX_FILE_BYTES + 1)).unwrap();
    let views = FileKitViews::in_data_dir(data.path());
    assert_eq!(views.untold().await, Err(KitViewsError::Damaged));
}

#[tokio::test]
async fn the_file_holds_one_line_per_view_and_is_its_owners_alone() {
    let data = tempfile::tempdir().unwrap();
    let views = FileKitViews::in_data_dir(data.path());
    views
        .record(KitView {
            act: KitAct::Viewed,
            way: KitWay::Page,
            at: Timestamp::from_second(1_800_000_000).unwrap(),
            viewer: KitViewer::Admin,
            peer: Some(IpAddr::from([192, 0, 2, 7])),
        })
        .await
        .unwrap();
    let path = data.path().join(VIEWS_FILE);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "untold page 2027-01-15T08:00:00Z 192.0.2.7 admin\n"
    );
    views.told(&views.untold().await.unwrap()).await.unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "told page 2027-01-15T08:00:00Z 192.0.2.7 admin\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [path, data.path().join(LOCK_FILE)] {
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{}", path.display());
        }
    }
}

/// A confirmation is a line of its own that ends in `confirmed`, read back
/// as one, and the view before it stays the last once it is told.
#[tokio::test]
async fn a_confirmation_is_a_line_that_ends_in_confirmed() {
    let data = tempfile::tempdir().unwrap();
    let views = FileKitViews::in_data_dir(data.path());
    let confirmed = KitView {
        act: KitAct::Confirmed,
        ..view(KitWay::Command)
    };
    views.record(view(KitWay::Page)).await.unwrap();
    views.record(confirmed.clone()).await.unwrap();
    views.told(&[view(KitWay::Page)]).await.unwrap();
    let path = data.path().join(VIEWS_FILE);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "told page 2027-01-15T08:00:00Z 2001:db8::7 user:admin\n\
         untold command 2027-01-15T08:00:00Z 2001:db8::7 user:admin confirmed\n"
    );
    assert_eq!(views.untold().await, Ok(vec![confirmed.clone()]));
    views.told(&[confirmed]).await.unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "told page 2027-01-15T08:00:00Z 2001:db8::7 user:admin\n"
    );
    assert_eq!(views.last().await, Ok(Some(view(KitWay::Page))));
}

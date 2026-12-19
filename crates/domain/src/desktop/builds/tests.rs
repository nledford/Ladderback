use super::*;

fn commit(text: &str) -> Commit {
    Commit::parse(text).unwrap()
}

/// A build as `0.6.0` (a clean release), `0.6.0+3f937cf` (a clean build
/// between releases), `0.6.0+3f937cf.dirty`, or `0.6.0+` (no commit).
fn build(text: &str) -> Build {
    let (version, rest) = text
        .split_once('+')
        .map_or((text, None), |(v, r)| (v, Some(r)));
    let version = Version::parse(version).unwrap();
    match rest {
        None => Build {
            version,
            commit: Some(commit("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")),
            dirty: false,
            release: true,
        },
        Some("") => Build {
            version,
            commit: None,
            dirty: false,
            release: false,
        },
        Some(rest) => {
            let (hash, dirty) = rest
                .strip_suffix(".dirty")
                .map_or((rest, false), |hash| (hash, true));
            Build {
                version,
                commit: Some(commit(hash)),
                dirty,
                release: false,
            }
        }
    }
}

fn released(version: &str, hash: &str, dirty: bool) -> Build {
    Build {
        version: Version::parse(version).unwrap(),
        commit: Some(commit(hash)),
        dirty,
        release: true,
    }
}

#[test]
fn a_commit_is_seven_to_sixty_four_hex_digits() {
    assert_eq!(commit("3f937cf").as_str(), "3f937cf");
    assert!(Commit::parse(&"a".repeat(40)).is_ok());
    assert!(Commit::parse(&"a".repeat(LONGEST_COMMIT)).is_ok());
    assert_eq!(Commit::parse("3f937c"), Err(InvalidCommit));
    assert_eq!(
        Commit::parse(&"a".repeat(LONGEST_COMMIT + 1)),
        Err(InvalidCommit)
    );
    assert_eq!(Commit::parse(""), Err(InvalidCommit));
    assert_eq!(Commit::parse("3f937cg"), Err(InvalidCommit));
    assert_eq!(Commit::parse("3f937c-"), Err(InvalidCommit));
}

#[test]
fn a_commit_is_kept_in_lowercase() {
    assert_eq!(commit("3F937CF").as_str(), "3f937cf");
    assert!(commit("3F937CF").is(&commit("3f937cf")));
}

#[test]
fn two_hashes_name_one_commit_when_the_shorter_starts_the_longer() {
    let long = commit("3f937cf0123456789abcdef0123456789abcdef0");
    assert!(commit("3f937cf").is(&long));
    assert!(long.is(&commit("3f937cf")));
    assert!(long.is(&long));
    assert!(!commit("3f937ce").is(&long));
    assert!(!long.is(&commit("3f937ce")));
    assert!(!commit("3f937cf1").is(&long));
}

#[test]
fn before_one_point_oh_clean_releases_read_each_other_only_at_one_version() {
    assert_eq!(skew(&build("0.6.0"), &build("0.6.0")), None);
    assert_eq!(skew(&build("0.6.0"), &build("0.5.0")), Some(Older::Daemon));
    assert_eq!(skew(&build("0.5.0"), &build("0.6.0")), Some(Older::Tray));
    assert_eq!(skew(&build("0.6.1"), &build("0.6.0")), Some(Older::Daemon));
    assert_eq!(skew(&build("0.6.0"), &build("0.6.1")), Some(Older::Tray));
    assert_eq!(
        skew(&build("0.6.0"), &build("0.6.0-rc.1")),
        Some(Older::Daemon)
    );
    assert_eq!(skew(&build("0.9.0"), &build("1.0.0")), Some(Older::Tray));
    assert_eq!(skew(&build("1.0.0"), &build("0.9.0")), Some(Older::Daemon));
}

#[test]
fn from_one_point_oh_a_daemon_reads_a_tray_of_its_major_and_no_newer_minor() {
    assert_eq!(skew(&build("1.2.0"), &build("1.2.0")), None);
    assert_eq!(skew(&build("1.2.0"), &build("1.3.0")), None);
    assert_eq!(skew(&build("1.2.3"), &build("1.2.0")), None);
    assert_eq!(skew(&build("1.2.0"), &build("1.2.3")), None);
    assert_eq!(skew(&build("1.3.0"), &build("1.2.5")), Some(Older::Daemon));
    assert_eq!(skew(&build("1.2.0"), &build("2.0.0")), Some(Older::Tray));
    assert_eq!(skew(&build("2.0.0"), &build("1.9.0")), Some(Older::Daemon));
}

#[test]
fn from_one_point_oh_a_prerelease_reads_only_its_own_version() {
    assert_eq!(skew(&build("1.3.0-rc.1"), &build("1.3.0-rc.1")), None);
    assert_eq!(
        skew(&build("1.3.0"), &build("1.3.0-rc.1")),
        Some(Older::Daemon),
        "the daemon runs a prerelease"
    );
    assert_eq!(
        skew(&build("1.3.0-rc.1"), &build("1.3.0")),
        Some(Older::Tray),
        "the tray is a prerelease"
    );
    assert_eq!(
        skew(&build("1.2.0"), &build("1.3.0-rc.1")),
        Some(Older::Tray),
        "a later minor's prerelease"
    );
}

#[test]
fn a_build_between_releases_reads_only_the_same_build() {
    assert_eq!(skew(&build("0.6.0+3f937cf"), &build("0.6.0+3f937cf")), None);
    assert_eq!(
        skew(
            &build("0.6.0+3f937cf"),
            &build("0.6.0+3f937cf0123456789abcdef0123456789abcdef0")
        ),
        None,
        "compared over the shorter hash"
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf.dirty"), &build("0.6.0+3f937cf.dirty")),
        None,
        "two dirty builds at one commit match"
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf"), &build("0.6.0+1234567")),
        Some(Older::AnotherBuild)
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf"), &build("0.6.0+3f937cf.dirty")),
        Some(Older::AnotherBuild)
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf.dirty"), &build("0.6.0+3f937cf")),
        Some(Older::AnotherBuild)
    );
    assert_eq!(
        skew(&build("0.7.0+3f937cf"), &build("0.6.0+1234567")),
        Some(Older::Daemon)
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf"), &build("0.7.0+1234567")),
        Some(Older::Tray)
    );
}

#[test]
fn a_build_with_no_commit_matches_none() {
    assert_eq!(
        skew(&build("0.6.0+"), &build("0.6.0+")),
        Some(Older::AnotherBuild)
    );
    assert_eq!(
        skew(&build("0.6.0+"), &build("0.6.0+3f937cf")),
        Some(Older::AnotherBuild)
    );
    assert_eq!(
        skew(&build("0.6.0+3f937cf"), &build("0.6.0+")),
        Some(Older::AnotherBuild)
    );
}

#[test]
fn a_release_is_read_by_version_only_when_both_are_clean_releases() {
    let release = released("1.2.0", "aaaaaaa", false);
    let other_commit = |dirty, is_release| Build {
        commit: Some(commit("bbbbbbb")),
        dirty,
        release: is_release,
        ..release.clone()
    };
    assert_eq!(skew(&release, &other_commit(false, true)), None);
    assert_eq!(
        skew(&release, &other_commit(false, false)),
        Some(Older::AnotherBuild),
        "the daemon isn't its version's release"
    );
    assert_eq!(
        skew(&other_commit(false, false), &release),
        Some(Older::AnotherBuild),
        "the tray isn't its version's release"
    );
    assert_eq!(
        skew(&release, &other_commit(true, true)),
        Some(Older::AnotherBuild),
        "the daemon's tree had changes"
    );
    assert_eq!(
        skew(&other_commit(true, true), &release),
        Some(Older::AnotherBuild),
        "the tray's tree had changes"
    );
    assert_eq!(
        skew(
            &released("1.2.0", "aaaaaaa", true),
            &released("1.2.0", "aaaaaaa", true)
        ),
        None,
        "a dirty release build is matched as the same build"
    );
}

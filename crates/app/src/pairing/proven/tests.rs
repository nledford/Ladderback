use super::*;

fn version(text: &str) -> MachineVersion {
    MachineVersion::parse(text).unwrap()
}

fn named(text: &str) -> HubBuild {
    HubBuild::Named(version(text))
}

/// The hub key the `Challenge` proved.
fn hub_key() -> domain::fleet::PublicKey {
    domain::fleet::PublicKey::from_bytes([7; 32]).unwrap()
}

/// The builds of a connection whose hub's `Challenge` named `hub` and
/// whose machine runs `machine`.
fn builds(hub: HubBuild, machine: Option<&str>) -> ProvenBuilds {
    ProvenBuilds {
        hub_key: hub_key(),
        hub,
        machine: machine.map(version),
    }
}

fn closed(reason: &str) -> LinkError {
    LinkError::Closed {
        reason: Some(reason.to_owned()),
    }
}

fn mismatch(hub: HubBuild, machine: &str) -> Option<BuildMismatch> {
    Some(BuildMismatch {
        hub_key: hub_key(),
        hub,
        machine: version(machine),
    })
}

/// The hub's close `version-mismatch` names the hub's release; the build
/// the `Challenge` named isn't what the close said, so the close's is the
/// one told (#2031).
#[test]
fn the_hubs_close_names_the_hubs_release() {
    let proven = builds(named("0.7.0"), Some("0.6.0"));
    assert_eq!(
        proven.refused(&closed("version-mismatch 0.7.1")),
        mismatch(named("0.7.1"), "0.6.0")
    );
    // The hub decided the builds differ, though its release is this
    // machine's: two builds of one release.
    assert_eq!(
        builds(named("0.6.0"), Some("0.6.0+3f937cf")).refused(&closed("version-mismatch 0.6.0")),
        mismatch(named("0.6.0"), "0.6.0+3f937cf")
    );
}

/// A close `version-mismatch` that names no build, or one that doesn't
/// read (over 64 bytes, not ASCII, `none`, after two spaces), is still a
/// mismatch, with the build the `Challenge` named; with none named there
/// either, the hub's build is unknown (#2031).
#[test]
fn a_close_naming_no_readable_build_falls_back_to_the_challenges() {
    let longest = format!("0.7.0+{}", "a".repeat(58));
    assert_eq!(longest.len(), 64);
    assert_eq!(
        builds(named("0.7.0"), Some("0.6.0"))
            .refused(&closed(&format!("version-mismatch {longest}"))),
        mismatch(named(&longest), "0.6.0")
    );
    for reason in [
        "version-mismatch".to_owned(),
        format!("version-mismatch {longest}a"),
        "version-mismatch 0.7.0\u{e9}".to_owned(),
        "version-mismatch none".to_owned(),
        "version-mismatch  0.7.1".to_owned(),
        "version-mismatch 0.7.1 0.8.0".to_owned(),
    ] {
        assert_eq!(
            builds(named("0.7.0"), Some("0.6.0")).refused(&closed(&reason)),
            mismatch(named("0.7.0"), "0.6.0"),
            "{reason}"
        );
        for challenge in [HubBuild::Unnamed, HubBuild::Unknown] {
            assert_eq!(
                builds(challenge, Some("0.6.0")).refused(&closed(&reason)),
                mismatch(HubBuild::Unknown, "0.6.0"),
                "{reason}"
            );
        }
    }
}

/// A close that isn't `version-mismatch`, and any other failure of the
/// link, are no mismatch: the connection ended (#2031).
#[test]
fn any_other_close_is_no_mismatch() {
    let proven = builds(named("0.7.0"), Some("0.6.0"));
    for error in [
        LinkError::Closed { reason: None },
        closed("protocol-error"),
        closed("version-mismatch-2 0.7.0"),
        closed("version-mismatch0.7.0"),
        LinkError::PinMismatch,
        LinkError::Unreachable {
            detail: "refused".to_owned(),
        },
    ] {
        assert_eq!(proven.refused(&error), None, "{error:?}");
    }
}

/// What the hub sent that isn't a frame of this build's shows a mismatch
/// with the build the `Challenge` named, or with a hub that named none,
/// a release from before builds were named, or an unknown one (#2031).
#[test]
fn a_frame_that_doesnt_read_is_a_mismatch_with_the_challenges_build() {
    assert_eq!(
        builds(named("0.7.0"), Some("0.8.0")).refused(&LinkError::Unreadable),
        mismatch(named("0.7.0"), "0.8.0")
    );
    for hub in [HubBuild::Unnamed, HubBuild::Unknown] {
        assert_eq!(
            builds(hub.clone(), Some("0.8.0")).unreadable(),
            mismatch(hub, "0.8.0")
        );
    }
}

/// Two builds of one release are two builds: a frame that doesn't read
/// between them is a mismatch (#2031).
#[test]
fn a_frame_from_another_build_of_this_release_is_a_mismatch() {
    assert_eq!(
        builds(named("0.8.0"), Some("0.8.0+3f937cf")).unreadable(),
        mismatch(named("0.8.0"), "0.8.0+3f937cf")
    );
}

/// A frame that doesn't read from a hub of this machine's very build is a
/// fault, not a skew, and a machine whose build doesn't read as a version
/// can't name its own: neither is told as a mismatch (#2031).
#[test]
fn a_frame_from_this_build_or_to_a_build_with_no_version_is_no_mismatch() {
    assert_eq!(builds(named("0.8.0"), Some("0.8.0")).unreadable(), None);
    let unnamed = builds(named("0.7.0"), None);
    assert_eq!(unnamed.unreadable(), None);
    assert_eq!(unnamed.refused(&closed("version-mismatch 0.7.0")), None);
}

/// A hub's build is one shaped like a version, but `none`, which a message
/// reads as none named (#2031).
#[test]
fn a_hubs_build_named_none_is_unknown() {
    assert_eq!(HubBuild::of("none"), HubBuild::Unknown);
    assert_eq!(HubBuild::of("0.7.0 beta"), HubBuild::Unknown);
    assert_eq!(HubBuild::of("0.7.0"), named("0.7.0"));
}

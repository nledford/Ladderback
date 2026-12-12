use super::{Older, VersionMismatch};
use crate::fleet::MachineVersion;

fn version(text: &str) -> Option<MachineVersion> {
    Some(MachineVersion::parse(text).unwrap_or_else(|_| panic!("{text} is a version")))
}

fn older(hub: &str, machine: Option<&str>) -> Option<Older> {
    VersionMismatch::between(version(hub), machine.and_then(version)).map(|it| it.older())
}

#[test]
fn the_same_build_on_both_sides_is_no_mismatch() {
    assert_eq!(
        VersionMismatch::between(version("0.7.0+3f937cf"), version("0.7.0+3f937cf")),
        None
    );
}

#[test]
fn two_builds_that_differ_are_a_mismatch_naming_both() {
    assert_eq!(
        VersionMismatch::between(version("0.7.0"), version("0.6.0")),
        Some(VersionMismatch {
            hub: version("0.7.0"),
            machine: version("0.6.0"),
        })
    );
}

#[test]
fn a_machine_that_named_no_build_is_a_mismatch_from_before_the_check() {
    assert_eq!(older("0.7.0", None), Some(Older::BeforeTheCheck));
}

#[test]
fn a_hub_that_named_no_build_is_a_mismatch() {
    let mismatch = VersionMismatch::between(None, version("0.7.0"));
    assert_eq!(
        mismatch.map(|it| it.older()),
        Some(Older::AnotherBuild),
        "neither side can be called older"
    );
}

#[test]
fn the_older_release_is_the_side_to_upgrade() {
    assert_eq!(older("0.7.0", Some("0.6.0")), Some(Older::Machine));
    assert_eq!(older("0.6.0", Some("0.7.0")), Some(Older::Hub));
}

#[test]
fn two_builds_of_one_release_are_another_build() {
    assert_eq!(
        older("0.7.0+3f937cf", Some("0.7.0+a1b2c3d")),
        Some(Older::AnotherBuild)
    );
}

#[test]
fn a_version_that_does_not_read_as_semver_is_another_build() {
    assert_eq!(older("0.7.0", Some("nightly")), Some(Older::AnotherBuild));
}

use super::*;
use crate::planning::{GroupBy, Hooks, RepositorySettings};
use crate::secrets::{SecretRef, SecretValue};

fn entry(maintenance: Maintenance, id: Option<RepositoryId>) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: "/srv/demo/repo".to_owned(),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
            options: Default::default(),
            options_hot: Default::default(),
            options_cold: Default::default(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

/// Decision 231: only a machine that maintains the repository runs the
/// check that ends its condition; on any other, no check ends it yet, the
/// owner's included, until its maintenance is `local` there.
#[test]
fn only_a_repository_maintained_here_clears_here() {
    let alias = RepositoryAlias::parse("nas").unwrap();
    let id = RepositoryId::parse(&"a".repeat(64)).unwrap();
    let here = RepositoryAttention::of(
        &alias,
        &entry(Maintenance::Local, Some(id.clone())),
        RepositoryCondition::IndexIncomplete,
    );
    assert_eq!(
        here,
        RepositoryAttention {
            repository: alias.clone(),
            id: Some(id),
            condition: RepositoryCondition::IndexIncomplete,
            clears_here: true,
        }
    );
    for elsewhere in [Maintenance::Hub, Maintenance::None] {
        let attention = RepositoryAttention::of(
            &alias,
            &entry(elsewhere, None),
            RepositoryCondition::IndexIncomplete,
        );
        assert!(!attention.clears_here, "{elsewhere:?}");
        assert_eq!(attention.id, None);
    }
}

/// A hub reads each condition a machine relays by the name the machine
/// wrote, and no other name (#2235): a condition of a later release reads
/// as none, never as another.
#[test]
fn each_condition_reads_back_from_its_wire_name_and_no_other_name_reads() {
    // Each variant, its name and the one after it: a new variant fails to
    // compile here until it joins the walk, and then fails the round trip
    // until `from_wire_name` reads it.
    let step = |condition: RepositoryCondition| match condition {
        RepositoryCondition::IndexIncomplete => {
            ("index-incomplete", Some(RepositoryCondition::PacksMissing))
        }
        RepositoryCondition::PacksMissing => (
            "packs-missing",
            Some(RepositoryCondition::ResticWriting(ResticWriting {
                locks_unseen: false,
            })),
        ),
        RepositoryCondition::ResticWriting(_) => ("restic-writing", None),
    };
    let mut next = Some(RepositoryCondition::IndexIncomplete);
    while let Some(condition) = next {
        let (name, after) = step(condition);
        assert_eq!(condition.wire_name(), name);
        assert_eq!(RepositoryCondition::from_wire_name(name), Some(condition));
        next = after;
    }
    for name in ["", "unknown", "Index-Incomplete", "packs_missing"] {
        assert_eq!(RepositoryCondition::from_wire_name(name), None, "{name}");
    }
}

/// #2446: a machine's report has no place for whether restic's locks went
/// unseen, so its hub is told the general condition under the same name.
#[test]
fn a_hub_reads_restic_writing_whether_or_not_its_locks_went_unseen() {
    let unseen = RepositoryCondition::ResticWriting(ResticWriting { locks_unseen: true });
    assert_eq!(
        RepositoryCondition::from_wire_name(unseen.wire_name()),
        Some(RepositoryCondition::ResticWriting(ResticWriting {
            locks_unseen: false
        }))
    );
}

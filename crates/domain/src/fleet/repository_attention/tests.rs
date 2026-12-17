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

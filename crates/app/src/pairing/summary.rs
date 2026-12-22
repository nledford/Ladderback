//! What a machine tells its hub pairing changes on it (#2218).

use domain::fleet::PairingSummary;
use domain::planning::AgentConfig;

/// The summary `config` gives of what pairing changes on this machine:
/// repositories whose maintenance from it pauses, whether it takes its
/// hub's commands, and repositories its report to a hub leaves out.
pub fn pairing_summary(config: &AgentConfig) -> PairingSummary {
    let _ = config;
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::RepositoryAlias;
    use domain::planning::{
        AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::SecretRef;
    use domain::RepositoryId;

    fn alias(name: &str) -> RepositoryAlias {
        RepositoryAlias::parse(name).unwrap()
    }

    fn entry(
        id: Option<RepositoryId>,
        maintenance: domain::planning::Maintenance,
    ) -> RepositoryConfig {
        RepositoryConfig {
            locations: Default::default(),
            id,
            settings: RepositorySettings {
                repository: "/srv/demo".to_owned(),
                repo_hot: None,
                password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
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

    #[test]
    fn the_summary_names_what_pauses_commands_and_what_is_left_out() {
        let id = RepositoryId::parse(&"01".repeat(32)).unwrap();
        let repositories = [
            (alias("photos"), entry(Some(id), Maintenance::Local)),
            (alias("spare"), entry(None, Maintenance::Hub)),
        ]
        .into_iter()
        .collect();
        let config = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            repositories,
            vec![],
        )
        .unwrap();
        assert_eq!(
            pairing_summary(&config),
            PairingSummary::new(vec![alias("photos")], true, vec![alias("spare")])
        );
    }
}

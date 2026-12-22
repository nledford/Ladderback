//! What a machine tells its hub pairing changes on it (#2218), and what its
//! own pairing review says from its config (#2219).

use api::PairingSummaryDto;
use domain::fleet::PairingSummary;
use domain::maintenance::HeldLeases;
use domain::planning::{AgentConfig, HubCommands, Maintenance};

/// The summary `config` gives of what pairing changes on this machine:
/// repositories whose maintenance from it pauses, whether it takes its
/// hub's commands, and repositories its report to a hub leaves out.
///
/// A repository is left out when its entry records no ID, or when even a
/// hub that reads report pages would leave it out of the report.
pub fn pairing_summary(config: &AgentConfig) -> PairingSummary {
    let plan = crate::leases::report_plan(config, true, &HeldLeases::default());
    let mut pausing = Vec::new();
    let mut left_out = Vec::new();
    for (alias, entry) in config.repositories() {
        if entry.maintenance == Maintenance::Local {
            pausing.push(alias.clone());
        }
        if entry.id.as_ref().is_none_or(|id| plan.leaves_out(id)) {
            left_out.push(alias.clone());
        }
    }
    PairingSummary::new(
        pausing,
        config.agent().hub_commands == HubCommands::On,
        left_out,
    )
}

/// `summary` as the wire type the hub's page and a machine's pairing review
/// read (#2218, #2219).
pub fn pairing_summary_dto(summary: &PairingSummary) -> PairingSummaryDto {
    PairingSummaryDto {
        pausing: summary
            .pausing
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect(),
        pausing_more: summary.pausing_more,
        hub_commands: summary.hub_commands,
        left_out: summary
            .left_out
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect(),
        left_out_more: summary.left_out_more,
        consent: summary.consent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::RepositoryAlias;
    use domain::RepositoryId;
    use domain::planning::{
        AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::SecretRef;

    fn alias(name: &str) -> RepositoryAlias {
        RepositoryAlias::parse(name).unwrap()
    }

    fn entry(
        name: &str,
        id: Option<RepositoryId>,
        maintenance: domain::planning::Maintenance,
    ) -> RepositoryConfig {
        RepositoryConfig {
            locations: Default::default(),
            id,
            settings: RepositorySettings {
                repository: format!("/srv/{name}"),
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
            (
                alias("photos"),
                entry("photos", Some(id), Maintenance::Local),
            ),
            (alias("spare"), entry("spare", None, Maintenance::Hub)),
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

    #[test]
    fn the_summary_counts_the_repositories_past_a_pages_limit_and_obeying_no_hub_commands() {
        let repositories = (0..73_u8)
            .map(|n| {
                let id = RepositoryId::parse(&format!("{:02x}", n + 1).repeat(32)).unwrap();
                (
                    alias(&format!("repo-{n:02}")),
                    entry(&format!("repo-{n:02}"), Some(id), Maintenance::Local),
                )
            })
            .collect();
        let settings = AgentSettings {
            hub_commands: domain::planning::HubCommands::Off,
            ..AgentSettings::default()
        };
        let config = AgentConfig::new(settings, Hooks::default(), repositories, vec![]).unwrap();
        let summary = pairing_summary(&config);
        assert!(!summary.hub_commands);
        assert_eq!(
            summary.pausing,
            vec![
                alias("repo-00"),
                alias("repo-01"),
                alias("repo-02"),
                alias("repo-03")
            ]
        );
        assert_eq!(summary.pausing_more, 69);
        assert_eq!(summary.left_out, vec![alias("repo-72")]);
        assert_eq!(summary.left_out_more, 0);
    }
}

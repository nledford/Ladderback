//! What pairing changes on a machine, which it tells its hub (#2218) and
//! says itself before it pairs (#2219).

use api::PairingSummaryDto;
use domain::fleet::{FirstRepositories, PairingSummary};
use domain::maintenance::ReportPlan;
use domain::planning::{AgentConfig, HubCommands, Maintenance};

use crate::leases::MaintenanceLeases;
use crate::ports::ConfigStore;

/// The summary `config` gives of what pairing changes on this machine:
/// repositories whose maintenance from it is paused until its hub grants
/// it, whether pairing offers the hub its commands, and repositories its
/// report to a hub leaves out. A connection says the answer the pin keeps
/// in place of the one offered (decision 259).
///
/// A repository is left out when its entry records no ID, or when `plan`,
/// the [`report_plan`](crate::leases::report_plan) of `config` to a hub
/// that reads report pages, leaves it out.
pub fn pairing_summary(config: &AgentConfig, plan: &ReportPlan) -> PairingSummary {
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

/// The [`pairing_summary`] of this machine now, by its configuration and
/// the floors `leases` keeps, so what it says is left out is what its report
/// leaves out. None when either can't be read, rather than a guess a person
/// would act on.
pub(crate) async fn summary_now(
    config: &dyn ConfigStore,
    leases: &MaintenanceLeases,
) -> Option<PairingSummary> {
    let config = config.load().await.ok()?;
    let plan = leases.report_plan(&config, true).await.ok()?;
    Some(pairing_summary(&config, &plan))
}

/// `summary` as a page reads it, the hub's of a machine that waits or a
/// machine's own.
#[must_use]
pub fn pairing_summary_dto(summary: &PairingSummary) -> PairingSummaryDto {
    let names = |list: &FirstRepositories| {
        list.names()
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect()
    };
    PairingSummaryDto {
        pausing: names(&summary.pausing),
        pausing_more: summary.pausing.more(),
        hub_commands: summary.hub_commands,
        left_out: names(&summary.left_out),
        left_out_more: summary.left_out.more(),
        consent: summary.consent,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use domain::RepositoryAlias;
    use domain::RepositoryId;
    use domain::fleet::{SIGNATURE_BYTES, Signature};
    use domain::maintenance::{EpochFloor, FloorProof, HeldLeases, LeaseEpoch};
    use domain::planning::{
        AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::SecretRef;

    fn summary_of(config: &AgentConfig) -> PairingSummary {
        let plan = crate::leases::report_plan(config, true, &HeldLeases::default());
        pairing_summary(config, &plan)
    }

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

    /// A configuration that asks to maintain `photos` itself, and whose
    /// `spare` records no ID, so the report leaves it out.
    pub(in crate::pairing) fn photos_and_spare() -> AgentConfig {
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
        AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            repositories,
            vec![],
        )
        .unwrap()
    }

    /// 73 repositories given to the hub, `repo-00` to `repo-72`, which all
    /// fit the report's pages, and floors on each, with which the last
    /// doesn't.
    pub(in crate::pairing) fn filled_by_floors() -> (AgentConfig, HeldLeases) {
        let ids: Vec<_> = (0..73_u8)
            .map(|n| RepositoryId::parse(&format!("{:02x}", n + 1).repeat(32)).unwrap())
            .collect();
        let repositories = ids
            .iter()
            .enumerate()
            .map(|(n, id)| {
                let name = format!("repo-{n:02}");
                (
                    alias(&name),
                    entry(&name, Some(id.clone()), Maintenance::Hub),
                )
            })
            .collect();
        let config = AgentConfig::new(
            AgentSettings::default(),
            Hooks::default(),
            repositories,
            vec![],
        )
        .unwrap();
        let floor = EpochFloor {
            recovery_number: 0,
            generation: 1,
            epoch: LeaseEpoch::new(1).unwrap(),
        };
        let mut signature = [0; SIGNATURE_BYTES];
        signature[..domain::fleet::KEY_BYTES].fill(7);
        let proof = FloorProof {
            expires_at: domain::Timestamp::from_second(1_800_604_800).unwrap(),
            signature: Signature::from_bytes(signature).unwrap(),
        };
        let floors = HeldLeases::from_parts(
            [],
            ids.iter().map(|id| (id.clone(), floor)),
            ids.iter().map(|id| (id.clone(), proof)),
        );
        (config, floors)
    }

    #[test]
    fn the_summary_names_what_pauses_commands_and_what_is_left_out() {
        assert_eq!(
            summary_of(&photos_and_spare()),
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
        let summary = summary_of(&config);
        assert!(!summary.hub_commands);
        assert_eq!(
            summary.pausing.names(),
            ["repo-00", "repo-01", "repo-02", "repo-03"].map(alias)
        );
        assert_eq!(summary.pausing.more(), 69);
        assert_eq!(summary.left_out.names(), [alias("repo-72")]);
        assert_eq!(summary.left_out.more(), 0);
    }
}

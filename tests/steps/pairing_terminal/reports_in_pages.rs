//! The `@e2e` scenario of `features/fleet/reports_in_pages_e2e.feature`: a
//! real machine that maintains more repositories than one page of its
//! report holds sends its report in pages to a real hub, and holds a lease
//! on each (§7.2, §7.3; #2213).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use cucumber::{given, then};
use domain::planning::{
    AgentConfig, AgentSettings, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{RepositoryAlias, RepositoryId};
use futures::future::join_all;

use super::machine_root;
use crate::backup_steps::{Folders, PASSWORD, credentials, init, repository};
use crate::operations_steps::exchange_at;
use crate::{Agent, blocking};

/// How long the machine's listings of its repositories and its first
/// grants may take on a loaded runner.
const WITHIN: Duration = Duration::from_secs(60);

/// A new repository in `cold`, and its ID.
async fn new_repository(cold: std::path::PathBuf) -> RepositoryId {
    let folders = Folders { cold, hot: None };
    init(&folders).await;
    blocking(move || {
        let opened = repository(&folders)
            .open(&credentials())
            .expect("the scratch repository opens");
        RepositoryId::parse(opened.config().id.to_hex().as_str())
            .expect("rustic's IDs are 64 hex digits")
    })
    .await
}

#[given(expr = "the machine asks to maintain {int} real repositories itself")]
async fn maintains_real(agent: &mut Agent, count: usize) {
    let made = join_all((0..count).map(|n| {
        let cold = agent.scratch().join(format!("repo-{n}"));
        async move {
            let id = new_repository(cold.clone()).await;
            (cold, id)
        }
    }))
    .await;
    let repositories: BTreeMap<RepositoryAlias, RepositoryConfig> = made
        .into_iter()
        .enumerate()
        .map(|(n, (cold, id))| {
            let entry = RepositoryConfig {
                locations: Default::default(),
                id: Some(id),
                settings: RepositorySettings {
                    repository: cold.to_str().expect("a UTF-8 path").to_owned(),
                    repo_hot: None,
                    password: SecretRef::Inline(SecretValue::new(PASSWORD)),
                    options: BTreeMap::new(),
                    options_hot: BTreeMap::new(),
                    options_cold: BTreeMap::new(),
                },
                maintenance: Maintenance::Local,
                group_by: Default::default(),
                hooks: Default::default(),
                schedules: Default::default(),
            };
            (
                RepositoryAlias::parse(&format!("demo-{n}")).expect("an alias"),
                entry,
            )
        })
        .collect();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Default::default(),
        repositories,
        Vec::new(),
    )
    .expect("a valid configuration");
    let dir = testkit::daemon::config_dir(&machine_root(agent));
    std::fs::create_dir_all(&dir).expect("the config folder");
    app::ports::ConfigStore::save(
        &config_adapter::FileConfigStore::new(
            dir.join("config.toml"),
            std::sync::Arc::new(platform::SystemClock),
        ),
        &config,
    )
    .await
    .expect("the config saves");
}

#[then(expr = "the machine soon maintains each of its {int} repositories under a lease")]
async fn maintains_each(agent: &mut Agent, count: usize) {
    let address = agent
        .pairing_terminal
        .machine_address
        .expect("the machine's daemon serves");
    let deadline = Instant::now() + WITHIN;
    loop {
        let (status, body) =
            blocking(move || exchange_at(address, "GET", "/api/v1/repositories", "")).await;
        assert_eq!(status, 200, "{body}");
        let list: serde_json::Value = serde_json::from_str(&body).expect("the list is JSON");
        let rows = list["repositories"].as_array().cloned().unwrap_or_default();
        let maintained = rows
            .iter()
            .filter(|row| row["maintenance-standing"]["state"] == "maintaining")
            .count();
        if maintained == count {
            assert_eq!(rows.len(), count, "{body}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{maintained} of {count} maintained within {WITHIN:?}: {body}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

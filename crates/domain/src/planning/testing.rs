//! Test-only construction of a repository entry (technical design §3.1).
//!
//! Tests build `RepositoryConfig` through [`RepositoryConfig::test`] and its
//! setters, so adding a field changes only the production builders and this
//! test builder.

use std::collections::BTreeMap;

use super::{
    GroupBy, Hooks, Locations, Maintenance, MaintenanceSchedules, RepositoryConfig,
    RepositorySettings,
};
use crate::RepositoryId;
use crate::secrets::SecretRef;

impl RepositoryConfig {
    /// A repository entry with the defaults most tests mean: a local
    /// `/srv/demo` repository with its password in `DEMO_PASSWORD`, no
    /// locations after the first, no recorded ID, no maintenance, rustic's
    /// grouping, no hooks and no schedules.
    pub fn test() -> Self {
        Self {
            settings: RepositorySettings {
                repository: "/srv/demo".to_owned(),
                repo_hot: None,
                password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
                options: BTreeMap::new(),
                options_hot: BTreeMap::new(),
                options_cold: BTreeMap::new(),
            },
            locations: Locations::default(),
            id: None,
            maintenance: Maintenance::None,
            group_by: GroupBy::default(),
            hooks: Hooks::default(),
            schedules: MaintenanceSchedules::default(),
        }
    }

    /// This entry with `settings` instead.
    pub fn with_settings(mut self, settings: RepositorySettings) -> Self {
        self.settings = settings;
        self
    }

    /// This entry with `locations` after its first instead.
    pub fn with_locations(mut self, locations: Locations) -> Self {
        self.locations = locations;
        self
    }

    /// This entry with `id` as its recorded repository ID instead.
    pub fn with_id(mut self, id: Option<RepositoryId>) -> Self {
        self.id = id;
        self
    }

    /// This entry with `maintenance` as its maintenance owner instead.
    pub fn with_maintenance(mut self, maintenance: Maintenance) -> Self {
        self.maintenance = maintenance;
        self
    }

    /// This entry with `group_by` instead.
    pub fn with_group_by(mut self, group_by: GroupBy) -> Self {
        self.group_by = group_by;
        self
    }

    /// This entry with `hooks` instead.
    pub fn with_hooks(mut self, hooks: Hooks) -> Self {
        self.hooks = hooks;
        self
    }

    /// This entry with `schedules` instead.
    pub fn with_schedules(mut self, schedules: MaintenanceSchedules) -> Self {
        self.schedules = schedules;
        self
    }
}

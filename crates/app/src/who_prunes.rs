//! Who prunes the repository a backup writes to, judged as the backup takes
//! its turn, which its deadline follows (technical design §7.3, the
//! long-backup guard's first layer; I3; §16, decision 257; #2185).
//!
//! A backup takes the `keep-delete` of the repository's pruner only where
//! that pruner is this machine and nothing lets another prune it before the
//! deadline: the entry, read anew at the turn, asks this machine to
//! maintain it; the data folder wasn't copied; on a paired machine, it holds
//! the hub's lease and the backup leans on it, so no sync releases it while
//! the backup runs; on the hub, the hub holds its own lease in its registry;
//! and no listing showed another agent's recent snapshots in it. A lease
//! bounds the deadline from its end. Anywhere else the backup assumes
//! rustic's 23 hours, as every backup did before.

use std::sync::Arc;

use domain::execution::deadline::Pruner;
use domain::{AgentId, RepositoryId};

use crate::leases::{Leaning, MaintenanceLeases};
use crate::machine::MachineStanding;
use crate::others_snapshots::OthersSnapshots;
use crate::ownership::RepositoryOwners;
use crate::ports::{Clock, ConfigStore, SavedEntry};

/// What a backup's pruner is judged from.
pub struct WhoPrunes {
    config: Arc<dyn ConfigStore>,
    machine: Arc<MachineStanding>,
    leases: Arc<MaintenanceLeases>,
    others: Arc<OthersSnapshots>,
    agent: AgentId,
    clock: Arc<dyn Clock>,
    /// The hub's registry of maintenance owners, on the daemon that serves
    /// as the hub: its own backups count on its own lease there.
    hub: Option<Arc<RepositoryOwners>>,
}

/// A backup's pruner, and its lean on the lease it counts on, which it keeps
/// until it ends.
#[derive(Debug)]
pub struct Judged {
    pub pruner: Pruner,
    pub leaning: Option<Leaning>,
}

impl WhoPrunes {
    pub fn new(
        config: Arc<dyn ConfigStore>,
        machine: Arc<MachineStanding>,
        leases: Arc<MaintenanceLeases>,
        others: Arc<OthersSnapshots>,
        agent: AgentId,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            config,
            machine,
            leases,
            others,
            agent,
            clock,
            hub: None,
        }
    }

    /// On the daemon that serves as the hub, whose own backups count on the
    /// lease it holds in `owners` (decision 207).
    #[must_use]
    pub fn with_hub(self, owners: Arc<RepositoryOwners>) -> Self {
        Self {
            hub: Some(owners),
            ..self
        }
    }

    /// Who prunes the repository of `entry`, the entry the backup was made
    /// from, now: its entry is read anew, so a change made while the backup
    /// waited for its turn counts. `repository` is the ID the backup knows,
    /// for an entry that records none.
    pub async fn judge(
        &self,
        entry: Option<&SavedEntry>,
        repository: Option<&RepositoryId>,
    ) -> Judged {
        let _ = (
            entry,
            repository,
            &self.config,
            &self.machine,
            &self.leases,
            &self.others,
            &self.agent,
            &self.clock,
            &self.hub,
        );
        todo!()
    }
}

#[cfg(test)]
mod tests;

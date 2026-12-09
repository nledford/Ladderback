//! The claims the hub refused its machines (technical design §7.3; §16,
//! decision 210; #2046): the hub's watch tells its notification rules of
//! each, with `repo.claim_rejected`, once each time a claim enters a
//! refusal, and its dashboard shows each machine's. A repository goes by
//! the hub's own alias for it, else its short ID.

use std::collections::BTreeMap;

use domain::fleet::Hostname;
use domain::maintenance::{Lease, RefusedFor};
use domain::notifications::Event;
use domain::planning::AgentConfig;
use domain::{AgentId, RepositoryAlias, RepositoryId, Timestamp};

use super::HubPairing;
use crate::ownership::RepositoryOwners;
use crate::ports::{KeptRefusal, StoreError};

/// A machine's claim the hub refused, as its dashboard shows it (decision
/// 210): the repository by the hub's own alias for it, else its short ID,
/// and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedClaim {
    pub repository: RepositoryAlias,
    pub why: RefusedBecause,
}

/// Why the hub refused a machine's claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefusedBecause {
    /// The machine of this hostname holds the repository's lease: the
    /// hub's own when it does.
    HeldBy(Hostname),
    /// A machine the hub removed since holds the lease, which the hub
    /// keeps until it runs out, as that machine may still be maintaining
    /// the repository (I1): `until` it stops binding, while it still binds
    /// and that machine holds it.
    HeldByRemoved { until: Option<Timestamp> },
    /// Other machines use the repository, so only the hub may maintain it.
    Shared,
}

/// Each machine's hostname, read once a dashboard read or a watch: none
/// for one removed since.
type HolderSeen = BTreeMap<AgentId, Option<Hostname>>;

impl HubPairing {
    /// Each of `machines`' refused claims at `now`, by machine, in order of
    /// the repository's name: the caller read `machines` before this reads
    /// the refusals, the reverse of a removal's commit order, so a machine
    /// removed between the two shows none of the refusals its removal took.
    /// A refusal of a machine not in `machines` is dropped.
    pub(super) async fn refused_by_machine(
        &self,
        machines: &[AgentId],
        now: Timestamp,
    ) -> Result<BTreeMap<AgentId, Vec<RefusedClaim>>, StoreError> {
        let mut shown: BTreeMap<AgentId, Vec<RefusedClaim>> = BTreeMap::new();
        let Some(owners) = &self.owners else {
            return Ok(shown);
        };
        let mut refusals = owners.refusals().await?;
        refusals.retain(|refusal| machines.contains(&refusal.machine));
        if refusals.is_empty() {
            return Ok(shown);
        }
        let config = self.dashboard_config().await;
        let mut holders = HolderSeen::new();
        // The lease binding each repository a removed holder held, read
        // once a dashboard read.
        let mut leases: BTreeMap<RepositoryId, Option<Lease>> = BTreeMap::new();
        for refusal in refusals {
            let why = match refusal.refused_for {
                RefusedFor::Shared => RefusedBecause::Shared,
                RefusedFor::HeldBy(holder) => match name_of(owners, &mut holders, holder).await? {
                    Some(hostname) => RefusedBecause::HeldBy(hostname),
                    None => {
                        let lease = match leases.get(&refusal.repository) {
                            Some(lease) => *lease,
                            None => {
                                let lease = owners.binding_lease(&refusal.repository, now).await?;
                                leases.insert(refusal.repository.clone(), lease);
                                lease
                            }
                        };
                        RefusedBecause::HeldByRemoved {
                            until: lease
                                .filter(|lease| lease.holder == holder)
                                .map(|lease| lease.binds_until()),
                        }
                    }
                },
            };
            let repository = match &config {
                Some(config) => config.name_of(&refusal.repository),
                None => RepositoryAlias::of_short_id(&refusal.repository),
            };
            shown
                .entry(refusal.machine)
                .or_default()
                .push(RefusedClaim { repository, why });
        }
        for claims in shown.values_mut() {
            claims.sort_by(|a, b| a.repository.cmp(&b.repository));
        }
        Ok(shown)
    }

    /// The hub's own configuration, read once for a dashboard read: none
    /// when it has none or it can't be read, which names repositories by
    /// their short IDs rather than hide the machines.
    async fn dashboard_config(&self) -> Option<AgentConfig> {
        let config = self.config.as_ref()?;
        match config.load().await {
            Ok(config) => Some(config),
            Err(error) => {
                log::debug!("the dashboard names repositories by short ID: {error}");
                None
            }
        }
    }

    /// Each refused claim not yet told: none of a hub that keeps no owners.
    pub(super) async fn untold_refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        match &self.owners {
            Some(owners) => owners.untold_refusals().await,
            None => Ok(Vec::new()),
        }
    }

    /// The event that tells each of `untold` at the hub's now, with the
    /// refusal's number, naming the claimant by the hostname it paired
    /// under and the repository by the alias `config`, the hub's own
    /// configuration, gives it. A claimant removed since tells nothing; a
    /// holder removed since is named by none, as a repository another
    /// machine uses is.
    pub(super) async fn refusal_events(
        &self,
        untold: Vec<KeptRefusal>,
        config: &AgentConfig,
    ) -> Result<Vec<(u64, Event)>, StoreError> {
        let Some(owners) = &self.owners else {
            return Ok(Vec::new());
        };
        let now = self.clock.now();
        let mut events = Vec::with_capacity(untold.len());
        // Each machine's hostname, claimant or holder, read once a watch.
        let mut names = HolderSeen::new();
        for refusal in untold {
            // A removed machine's refusals go with it.
            let Some(claimant) = name_of(owners, &mut names, refusal.machine).await? else {
                continue;
            };
            let holder = match refusal.refused_for {
                RefusedFor::HeldBy(holder) => name_of(owners, &mut names, holder).await?,
                RefusedFor::Shared => None,
            };
            events.push((
                refusal.number,
                Event::machine_claim_rejected(
                    claimant,
                    config.name_of(&refusal.repository),
                    holder,
                    now,
                ),
            ));
        }
        Ok(events)
    }

    /// Marks told each refusal numbered in `told`.
    pub(super) async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        match &self.owners {
            Some(owners) => owners.refusals_told(told).await,
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;

/// The hostname of `machine`, read through `owners` only the first time
/// `seen` is asked for it: none for one removed since.
async fn name_of(
    owners: &RepositoryOwners,
    seen: &mut HolderSeen,
    machine: AgentId,
) -> Result<Option<Hostname>, StoreError> {
    if let Some(name) = seen.get(&machine) {
        return Ok(name.clone());
    }
    let name = owners.hostname(machine).await?;
    seen.insert(machine, name.clone());
    Ok(name)
}

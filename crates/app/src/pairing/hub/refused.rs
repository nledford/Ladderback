//! The claims the hub refused its machines (technical design §7.3; §16,
//! decision 210; #2046): the hub's watch tells its notification rules of
//! each, with `repo.claim_rejected`, once each time a claim enters a
//! refusal, and its dashboard shows each machine's. A repository goes by
//! the hub's own alias for it, else its short ID.

use domain::fleet::Hostname;
use domain::maintenance::RefusedFor;
use domain::notifications::Event;
use domain::planning::AgentConfig;
use domain::{RepositoryAlias, Timestamp};

use super::HubPairing;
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

impl HubPairing {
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
        for refusal in untold {
            // A removed machine's refusals go with it.
            let Some(claimant) = owners.hostname(refusal.machine).await? else {
                continue;
            };
            let holder = match refusal.refused_for {
                RefusedFor::HeldBy(holder) => owners.hostname(holder).await?,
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

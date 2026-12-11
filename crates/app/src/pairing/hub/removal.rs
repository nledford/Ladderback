//! An agent removed, or rejected while it waits, with its tombstone kept
//! (decision 154; §16, decisions 159 and 168), and the computer the hub
//! took under an agent's ID forgotten, the way back for a machine refused
//! as a second computer (decision 150).

use domain::AgentId;
use domain::fleet::{AgentRecord, Leaving, PublicKey, Removal, RemovalRefused};

use super::{HubPairing, HubPairingError, fleet, logged};

impl HubPairing {
    /// Removes the agent `agent_id` registered with `agent_key`, now, as
    /// `leaving` asks: rejected while pending, or removed, pending or
    /// approved. Keeps its tombstone, logs the removal, closes the agent's
    /// live connection, cancels its offline alert and tells the browsers
    /// (decision 154; §16, decisions 159 and 168).
    pub(super) async fn remove_now(
        &self,
        agent_id: AgentId,
        agent_key: PublicKey,
        leaving: Leaving,
    ) -> Result<Result<Removal, RemovalRefused>, HubPairingError> {
        // Held as a watch of the machines is, so a watch reads the machine
        // as approved and due no alert, or as removed.
        let _telling = self.presence.telling.lock().await;
        let removed = self
            .registry
            .remove(agent_id, agent_key, leaving, self.clock.now())
            .await?;
        if let Ok(tombstone) = &removed {
            log::info!("{}", logged::removed(tombstone));
            self.let_go(agent_id);
            self.tell(fleet::removed(tombstone)).await;
        }
        Ok(removed.map(Removal::Tombstoned))
    }

    /// A person at the hub forgets the computer it took under `agent`'s ID,
    /// so the next one to connect is taken in its place: the way back for a
    /// machine refused as a second computer (decision 150). Logged.
    pub async fn forget_machine(&self, agent: &AgentRecord) -> Result<(), HubPairingError> {
        if self.registry.forget_machine(agent.agent_id).await? {
            log::info!("{}", logged::forgot_machine(agent));
        }
        Ok(())
    }
}

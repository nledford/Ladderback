use std::sync::Arc;

use domain::AgentId;
use domain::fleet::{
    Connect, HubRoute, MachineVersion, MachineZone, PairingToken, PublicKey, RouteRefused,
};

use super::agent::{AgentHandshake, AgentPairing, AgentPairingError, PairedHub};
use super::machine::AskedName;
use super::proven::{BuildMismatch, ProvenBuilds};
use super::wire::{HubMessage, connect_frame, hub_message, hub_version, pair_frame};
use crate::ports::{HubConnector, LinkError};

/// `ladderback pair`'s use case (§16, decision 121): it checks the token's
/// address, connects, and carries [`AgentPairing`]'s messages to the hub and
/// the hub's back, one connection, one pairing.
pub struct PairWithHub {
    pairing: AgentPairing,
    connector: Arc<dyn HubConnector>,
    /// The machine's build, which its `Connect` names, so a hub that can't
    /// read its `Pair` says which side to upgrade (#2031).
    version: Option<MachineVersion>,
}

/// Why `pair` didn't pair. None carries anything of the token (I4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairFailure {
    /// The token's address can't be connected to; nothing was sent.
    Route(RouteRefused),
    /// The connection didn't open or ended.
    Link(LinkError),
    /// The hub sent a message out of turn, or one that doesn't read: the
    /// connection is treated as dropped, and nothing in it is acted on.
    OutOfTurn,
    /// Once the hub's `Challenge` proved the token's hub, the hub closed
    /// the connection `version-mismatch`, or sent a frame this build can't
    /// read: the two builds don't read each other's frames (#2031).
    VersionMismatch(BuildMismatch),
    Pairing(AgentPairingError),
}

impl From<LinkError> for PairFailure {
    fn from(error: LinkError) -> Self {
        Self::Link(error)
    }
}

impl From<AgentPairingError> for PairFailure {
    fn from(error: AgentPairingError) -> Self {
        Self::Pairing(error)
    }
}

impl PairWithHub {
    pub fn new(pairing: AgentPairing, connector: Arc<dyn HubConnector>) -> Self {
        Self {
            pairing,
            connector,
            version: None,
        }
    }

    /// This client, naming `version` as the machine's build: none when
    /// its build doesn't read as a version.
    #[must_use]
    pub fn with_version(self, version: Option<MachineVersion>) -> Self {
        Self { version, ..self }
    }

    /// What `pair` checks of `token` before anything is sent: the route to
    /// its hub, once its address is one this machine connects to and it
    /// pins no other hub. The machine's page shows the token's hub only
    /// once this holds (decision 193).
    pub async fn check(&self, token: &PairingToken) -> Result<HubRoute, PairFailure> {
        let route = HubRoute::of(token.address(), token.tls()).map_err(PairFailure::Route)?;
        self.pairing.pins_no_other(token).await?;
        Ok(route)
    }

    /// Pairs this machine, as `agent_id` under `hostname` in the machine
    /// zone `zone`, with the hub `token` names. The pin, the route and the
    /// hub's proof are checked before anything of the token leaves the
    /// machine. The pairing keeps its attempt from before it connects to
    /// its end, however it ends, renewed before each wait, so no prune
    /// starts deleting meanwhile (I1, #2215).
    pub async fn pair(
        &self,
        token: PairingToken,
        agent_id: AgentId,
        hostname: impl Into<AskedName> + Send,
        zone: Option<MachineZone>,
    ) -> Result<PairedHub, PairFailure> {
        let route = HubRoute::of(token.address(), token.tls()).map_err(PairFailure::Route)?;
        let hub_key = *token.hub_key();
        let (connect, handshake) = self
            .pairing
            .connect(token, agent_id, hostname, zone)
            .await?;
        let attempt = handshake.attempt();
        let paired = self.paired(route, hub_key, &connect, handshake).await;
        if paired.is_err() {
            // Taking the answer ended it already, if it came that far;
            // ending it again changes nothing.
            self.pairing.end_attempt(attempt).await;
        }
        paired
    }

    /// [`Self::pair`], the person letting the hub run commands or not
    /// (#2220).
    pub async fn pair_with_commands_consent(
        &self,
        token: PairingToken,
        agent_id: AgentId,
        hostname: impl Into<AskedName> + Send,
        zone: Option<MachineZone>,
        consent: bool,
    ) -> Result<PairedHub, PairFailure> {
        if consent {
            todo!("#2220: keep the consent as the pin is written")
        }
        self.pair(token, agent_id, hostname, zone).await
    }

    async fn paired(
        &self,
        route: HubRoute,
        hub_key: PublicKey,
        connect: &Connect,
        handshake: AgentHandshake,
    ) -> Result<PairedHub, PairFailure> {
        let mut link = self.connector.connect(&route).await?;
        // The `Connect` goes out, and the hub's `Challenge` is waited for.
        self.pairing.renew_attempt(&handshake).await?;
        link.send(&connect_frame(connect, self.version.as_ref()))
            .await?;
        let frame = link.receive().await?;
        let builds = ProvenBuilds {
            hub_key,
            hub: hub_version(&frame),
            machine: self.version.clone(),
        };
        let HubMessage::Challenge(challenge) = read(frame)? else {
            return Err(PairFailure::OutOfTurn);
        };
        let (pair, awaiting) = self
            .pairing
            .answer_challenge(handshake, &challenge, link.exporter())
            .await?;
        // The `Challenge` proved the token's hub: on a bound connection what
        // follows is the hub's; on an unbound one it rests on TLS or
        // loopback, and the builds are only shown (`proven`).
        link.send(&pair_frame(&pair)).await?;
        let frame = link.receive().await.map_err(|error| {
            builds
                .refused(&error)
                .map_or(PairFailure::Link(error), PairFailure::VersionMismatch)
        })?;
        let HubMessage::Answer(answer) = hub_message(&frame).map_err(|_| {
            builds
                .unreadable()
                .map_or(PairFailure::OutOfTurn, PairFailure::VersionMismatch)
        })?
        else {
            return Err(PairFailure::OutOfTurn);
        };
        Ok(self.pairing.take_answer(awaiting, &answer).await?)
    }
}

fn read(frame: api::sync::HubFrame) -> Result<HubMessage, PairFailure> {
    hub_message(&frame).map_err(|_| PairFailure::OutOfTurn)
}

#[cfg(test)]
mod tests;

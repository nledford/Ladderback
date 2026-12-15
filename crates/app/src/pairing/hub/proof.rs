//! The handshake on the hub's side: its `Challenge` to an agent's
//! `Connect`, and its signed answers to the agent's `Pair` and to a paired
//! agent's proof (§16, decision 120, "The handshake"; decisions 154 and
//! 203).

use domain::fleet::{
    Approval, Challenge, Connect, HANDSHAKES, KEY_BYTES, Nonce, Pair, PairAnswer, PairRefusal,
    PairRequest, Paired, Proof, ProofRefusal, ProofRequest, PublicKey, ShapesRead, SignedMessage,
    TokenId,
};

use super::{
    HubHandshake, HubKeys, HubPairing, HubPairingError, ProofAnswer, fleet, known, logged,
};

impl HubPairing {
    /// The hub's answer to `connect` on a session whose `tls-exporter`
    /// value is `exporter`: a fresh nonce and its proof over the
    /// connection.
    pub fn challenge(
        &self,
        keys: &HubKeys,
        connect: &Connect,
        exporter: Option<[u8; KEY_BYTES]>,
    ) -> Result<(Challenge, HubHandshake), HubPairingError> {
        let binding = connect
            .binding_kind
            .binding(exporter)
            .ok_or(HubPairingError::BindingUnavailable)?;
        let handshake = HubHandshake {
            agent_id: connect.agent_id,
            agent_nonce: connect.agent_nonce,
            hub_nonce: Nonce::from_bytes(self.random.token()?),
            kind: connect.binding_kind,
            binding,
        };
        let proof = SignedMessage::HubProof {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding,
            handshakes: HANDSHAKES,
        };
        let challenge = Challenge {
            hub_nonce: handshake.hub_nonce,
            hub_key: keys.key,
            hub_handshakes: HANDSHAKES,
            hub_proof: self.signing.sign(&keys.seed, &proof.to_bytes())?,
            recoveries: keys.recoveries.as_slice().to_vec(),
            reads: ShapesRead::OWN_HANDSHAKE,
        };
        Ok((challenge, handshake))
    }

    /// The hub's answer to `pair`: a signed `Paired` for a new agent, kept
    /// pending, for the same identity again, or for the same pairing
    /// again; a signed refusal for any other, which changes nothing. Both
    /// signatures are checked before the registry is asked.
    pub async fn pair(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        pair: &Pair,
    ) -> Result<PairAnswer, HubPairingError> {
        let message = SignedMessage::Pair {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_key: pair.agent_key,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            counter: pair.counter,
            hostname: &pair.hostname,
            zone: pair.zone.as_ref(),
        }
        .to_bytes();
        let authorized = self
            .signing
            .verify(&pair.pairing_key, &message, &pair.pairing_signature);
        let holds_its_key = self
            .signing
            .verify(&pair.agent_key, &message, &pair.agent_signature);
        if !(authorized && holds_its_key) {
            return self
                .refuse(keys, handshake, &PairRefusal::ProofRefused)
                .map(PairAnswer::Refused);
        }
        let request = PairRequest {
            pairing_key: pair.pairing_key,
            agent_id: handshake.agent_id,
            agent_key: pair.agent_key,
            hostname: pair.hostname.clone(),
            zone: known(pair.zone.as_ref()),
            counter: pair.counter,
            kind: handshake.kind,
            hub_key: keys.key,
        };
        self.drop_lapsed().await?;
        match self.registry.pair(&request, self.clock.now()).await? {
            Ok(pairing) => {
                log::info!("{}", logged::paired(&request, &pairing));
                let token = TokenId::of_pairing_key(&request.pairing_key);
                self.sittings()
                    .paired(&request.pairing_key, request.agent_id, request.agent_key);
                if let Some(event) = fleet::waiting(&pairing, token, self.clock.now()) {
                    self.tell(event).await;
                }
                let paired = SignedMessage::Paired {
                    hub_key: keys.key,
                    agent_id: handshake.agent_id,
                    agent_key: pair.agent_key,
                    recovery_key: keys.recovery_key,
                    agent_nonce: handshake.agent_nonce,
                    hub_nonce: handshake.hub_nonce,
                    binding: handshake.binding,
                };
                Ok(PairAnswer::Paired(Paired {
                    recovery_key: keys.recovery_key,
                    signature: self.signing.sign(&keys.seed, &paired.to_bytes())?,
                    hostname: Some(pairing.record().hostname.clone()),
                    approval: Some(Approval::of(pairing.record().status)),
                }))
            }
            Err(refusal) => self
                .refuse(keys, handshake, &refusal)
                .map(PairAnswer::Refused),
        }
    }

    /// The hub's answer to a paired agent's `proof`: the agent's record,
    /// seen now with the greater counter, when the proof holds under the
    /// key it registered for a binding kind it paired with; a signed
    /// `machine-removed` when a person removed the agent and the proof holds
    /// under the key its tombstone keeps (decision 154); one signed
    /// `proof-refused` for every other cause (decision 120, "The
    /// handshake"). The key the proof names is ignored: the registered key
    /// alone decides, and a proof that holds under it is taken whatever
    /// key it names (decision 203, item 4). Only for a machine the registry
    /// doesn't know and holds no tombstone of, while the hub's recovery from
    /// its Recovery Kit holds, is a proof that holds under the key it names
    /// answered `Waiting`: its `Hello` decides whether it waits (§16,
    /// decision 185).
    pub async fn prove(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        proof: &Proof,
    ) -> Result<ProofAnswer, HubPairingError> {
        let refused = |refusal: &PairRefusal| {
            self.refuse(keys, handshake, refusal)
                .map(ProofAnswer::Refused)
        };
        self.drop_lapsed().await?;
        let message = |agent_key: PublicKey| SignedMessage::AgentProof {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_key,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            counter: proof.counter,
        };
        let holds = |agent_key: &PublicKey| {
            self.signing.verify(
                agent_key,
                &message(*agent_key).to_bytes(),
                &proof.agent_proof,
            )
        };
        let Some(agent) = self.registry.agent(handshake.agent_id).await? else {
            return match self.registry.tombstone(handshake.agent_id).await? {
                Some(tombstone) if holds(&tombstone.key) => refused(&PairRefusal::AgentRemoved),
                // A tombstone under the key at another ID is read where the
                // `Hello` is taken, in the step that decides.
                None if self.intake_open(keys) && holds(&proof.agent_key) => {
                    Ok(ProofAnswer::Waiting(proof.agent_key))
                }
                _ => refused(&PairRefusal::ProofRefused),
            };
        };
        if !holds(&agent.key) {
            return refused(&PairRefusal::ProofRefused);
        }
        let request = ProofRequest {
            agent_id: handshake.agent_id,
            agent_key: agent.key,
            kind: handshake.kind,
            counter: proof.counter,
        };
        match self.registry.take_proof(&request, self.clock.now()).await? {
            Ok(proved) => {
                // Once per approval, not per connection: an agent that
                // reconnects all day logs nothing more. The answer says so
                // from the record the proof's step decided on, not the one
                // read above, which an approval may have changed since
                // (#1342).
                if proved.first_since_approval {
                    log::info!("{}", logged::connected(&proved.agent));
                }
                Ok(ProofAnswer::Proved(proved.agent))
            }
            Err(ProofRefusal::ProofRefused) => refused(&PairRefusal::ProofRefused),
        }
    }
}

//! The hub's signed `Welcome` to a proved agent's `Hello`, and what the
//! `Hello` changes: the computer taken under the agent's ID, a second one
//! refused (decision 150), its machine zone and version (#1707), where its
//! outbox stands (decision 177), and a statement that the hub it left is
//! gone or the hold after leaving that hub (#2078); and every agent listed
//! with where it stands (decisions 120 and 121, "Hostnames").

use std::sync::PoisonError;

use domain::fleet::{
    AgentEnvelope, AgentRecord, Approval, EpochSeconds, FIRST_SEQUENCE, HubEnvelope, IntakeFrom,
    ListedAgent, MachineCheck, MachineVersion, PayloadDigest, PublicKey, SignedMessage, Welcome,
    hello_kind, list_agents, starts_new_epoch, welcome_kind,
};
use domain::maintenance::{Heard, HeardOldHubGone, OldHubGone, ReportedHold};
use domain::{AgentId, Timestamp};

use super::{
    HelloAnswer, HubHandshake, HubKeys, HubPairing, HubPairingError, MessageRefused, known, logged,
};
use crate::pairing::wire::{read_hello, welcome_payload};

impl HubPairing {
    /// Every agent the hub has registered, oldest first, each pending one
    /// flagged with the agent its hostname looks like (decision 120,
    /// "Hostnames"), which the pending row shows (decision 121), and each
    /// with when the hub last refused a second computer under its ID
    /// (decision 150), what its person said of the hub it left while the
    /// hub shows it, and when the hold after leaving it told the hub of
    /// ends while it runs (#2078).
    pub async fn agents(&self) -> Result<Vec<ListedAgent>, HubPairingError> {
        let mut listed = list_agents(self.registered().await?);
        for second in self.registry.second_machines().await? {
            if let Some(agent) = listed
                .iter_mut()
                .find(|listed| listed.record.agent_id == second.agent_id)
            {
                agent.second_machine_at = Some(second.at);
            }
        }
        let now = self.clock.now();
        for heard in self.registry.old_hubs_gone().await? {
            if heard.shown(now)
                && let Some(agent) = listed
                    .iter_mut()
                    .find(|listed| listed.record.agent_id == heard.agent_id)
            {
                agent.old_hub_gone = Some(heard);
            }
        }
        if let Some(owners) = &self.owners {
            for held in owners.holds_after_leaving(now).await? {
                if let Some(agent) = listed
                    .iter_mut()
                    .find(|listed| listed.record.agent_id == held.agent_id)
                {
                    agent.held_after_leaving = Some(held.until);
                }
            }
        }
        Ok(listed)
    }

    /// When the hold after leaving `agent` told the hub of ends, while it
    /// runs, as [`agents`](Self::agents) lists it (#2078); none on a hub
    /// that keeps no owners.
    pub async fn held_after_leaving(
        &self,
        agent: AgentId,
    ) -> Result<Option<Timestamp>, HubPairingError> {
        let Some(owners) = &self.owners else {
            return Ok(None);
        };
        Ok(owners
            .holds_after_leaving(self.clock.now())
            .await?
            .into_iter()
            .find(|held| held.agent_id == agent)
            .map(|held| held.until))
    }

    /// Keeps `statement`, which `agent`'s `Hello`, sent when its clock read
    /// `clock`, carried: that the hub it left is gone (#2078). The hub shows
    /// it until [`OldHubGone::shown_until`] from now, on its own clock, and
    /// logs it the first time it hears it; hearing it again moves nothing.
    /// Whether it was new, which the browsers are to be told.
    async fn hear_old_hub_gone(
        &self,
        agent: &AgentRecord,
        statement: OldHubGone,
        clock: EpochSeconds,
    ) -> Result<bool, HubPairingError> {
        let now = self.clock.now();
        // `read_hello` reads a statement only from a `Hello` whose clock reads.
        let Some(clock) = clock.timestamp() else {
            return Ok(false);
        };
        let heard = HeardOldHubGone {
            agent_id: agent.agent_id,
            statement,
            shown_until: statement.shown_until(now, clock),
        };
        let new = self.registry.record_old_hub_gone(&heard).await?;
        if new {
            log::info!("{}", logged::old_hub_gone(agent, &statement));
        }
        Ok(new)
    }

    /// Keeps `held`, the hold after leaving `agent`'s `Hello` carried, so
    /// the hub's own maintenance honors it, logging it when it begins
    /// (#2078). One naming this hub as the one left is ignored: the machine
    /// left this hub, whose leases it knows. A `Hello` that carries none but
    /// a statement, `gone`, that the hub the machine left is gone ends the
    /// one kept; one that carries both keeps it, the safe way. A hub that
    /// keeps no owners keeps nothing. Whether what the hub keeps changed: a
    /// hold begun, one whose end moved later or one ended, which the
    /// browsers are to be told.
    async fn hear_hold(
        &self,
        agent: &AgentRecord,
        held: Option<ReportedHold>,
        gone: bool,
        key: PublicKey,
    ) -> Result<bool, HubPairingError> {
        let Some(owners) = &self.owners else {
            return Ok(false);
        };
        Ok(match held {
            Some(held) if held.hub() == Some(key) => false,
            Some(held) => match owners.hear_hold(agent.agent_id, held).await? {
                Heard::New => {
                    let until = held.until(self.clock.now());
                    log::info!("{}", logged::held_after_leaving(agent, until));
                    true
                }
                Heard::Extended => true,
                Heard::Unchanged => false,
            },
            None if gone => owners.end_hold(agent.agent_id).await?,
            None => false,
        })
    }

    /// The hub's signed `Welcome` to `hello`, the first message of the
    /// proved `agent`, when it holds: signed by the agent's key on this
    /// connection, sequence number 1, kind `Hello`. The machine fingerprint
    /// it carries is checked first: another than the hub took under the ID
    /// is a second computer, refused signed and warned of once, and nothing
    /// its `Hello` says is kept (decision 150). Its proof was taken before,
    /// as any good proof under the agent's key is: the record's last-seen
    /// time and counter are the copy's. The machine zone the `Hello`
    /// reports is kept over the one the agent held, pending or approved, so
    /// a machine that moved tells its hub at its next connection, and so is
    /// the version of Ladderback it names, none when it isn't shaped like
    /// one (#1707).
    pub async fn welcome(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        agent: &AgentRecord,
        hello: &AgentEnvelope,
    ) -> Result<Result<HelloAnswer, MessageRefused>, HubPairingError> {
        let signed = SignedMessage::AgentMessage {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            sequence: hello.seq,
            kind: &hello.kind,
            payload: PayloadDigest::of(&hello.payload),
        };
        if !self
            .signing
            .verify(&agent.key, &signed.to_bytes(), &hello.signature)
        {
            return Ok(Err(MessageRefused::Unsigned));
        }
        if hello.seq != FIRST_SEQUENCE {
            return Ok(Err(MessageRefused::OutOfSequence));
        }
        if hello.kind != hello_kind() {
            return Ok(Err(MessageRefused::Unexpected));
        }
        let Ok(read) = read_hello(&hello.payload) else {
            return Ok(Err(MessageRefused::Unexpected));
        };
        let check = self
            .registry
            .check_machine(agent.agent_id, read.machine.as_ref(), self.clock.now())
            .await?;
        if check.is_some_and(|check| !check.takes()) {
            self.warn_second(agent);
            let refused = self.signed_refusal(keys, handshake, MachineCheck::refusal(), None)?;
            return Ok(Ok(HelloAnswer::Refused(refused)));
        }
        let zone = known(read.zone.as_ref());
        if zone != agent.zone {
            self.registry
                .record_zone(agent.agent_id, zone.as_ref())
                .await?;
        }
        // A version not shaped like one is kept as none, as a zone this
        // hub doesn't know is (#1707).
        let version = MachineVersion::parse(&read.agent_version).ok();
        if version != agent.version {
            self.registry
                .record_version(agent.agent_id, version.as_ref())
                .await?;
        }
        // A statement naming this hub as the one gone isn't heard: a hub
        // isn't told it is gone (#2078).
        let statement = read
            .old_hub_gone
            .filter(|statement| statement.hub != Some(keys.key));
        let said = match statement {
            Some(statement) => self.hear_old_hub_gone(agent, statement, read.clock).await?,
            None => false,
        };
        let held = self
            .hear_hold(
                agent,
                read.held_after_leaving,
                statement.is_some(),
                keys.key,
            )
            .await?;
        // Told once both are kept, so a page that reads the list then finds
        // the hold as it now stands, an ended one gone (#2078).
        if said || held {
            self.tell(api::UiEvent::MachineNoted {
                machine: agent.agent_id.as_uuid().to_string(),
            })
            .await;
        }
        // The outbox numbers its reports again from an older place when the
        // hub took its next place, or found at a place it took a report
        // other than the one it took there (decision 177).
        let new_epoch = match (&self.inbox, read.outbox) {
            (Some(inbox), Some(position)) => {
                starts_new_epoch(
                    inbox.taken_through(agent.agent_id, position.epoch).await?,
                    position.next,
                ) || inbox.diverged(agent.agent_id, position.epoch).await?
            }
            _ => false,
        };
        if new_epoch {
            log::warn!("{}", logged::new_epoch(agent.agent_id));
        }
        let signed_at =
            EpochSeconds::from_timestamp(self.clock.now()).unwrap_or(EpochSeconds::from_seconds(0));
        let welcome = Welcome {
            new_epoch,
            ..Welcome::answering(
                &read,
                Approval::of(agent.status),
                self.version.clone(),
                signed_at,
            )
        };
        let payload = welcome_payload(&welcome);
        let kind = welcome_kind();
        let expires_at = welcome.expires_at();
        let answer = SignedMessage::HubMessage {
            hub_key: keys.key,
            agent_id: handshake.agent_id,
            agent_nonce: handshake.agent_nonce,
            hub_nonce: handshake.hub_nonce,
            binding: handshake.binding,
            sequence: FIRST_SEQUENCE,
            expires_at,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        let signature = self.signing.sign(&keys.seed, &answer.to_bytes())?;
        Ok(Ok(HelloAnswer::Welcome {
            envelope: HubEnvelope {
                kind,
                seq: FIRST_SEQUENCE,
                expires_at,
                payload,
                signature,
            },
            outbox_stated: read.outbox.is_some(),
        }))
    }

    /// The hub's answer to `hello`, the first message of a machine waiting
    /// after a recovery from the Recovery Kit, whose proof held under `key`
    /// on a connection from `from` (§16, decision 185): checked as
    /// [`welcome`](Self::welcome) checks a `Hello`, then taken to the
    /// intake while the hold still runs, and answered with a signed
    /// `Welcome` that says it waits; a signed refusal when the intake is
    /// full, holds another computer under its ID and key, or a person
    /// removed it; and no answer when the registry took its ID meanwhile.
    /// Nothing else its `Hello` says is kept.
    pub async fn welcome_waiting(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        key: PublicKey,
        from: IntakeFrom,
        hello: &AgentEnvelope,
    ) -> Result<Result<HelloAnswer, MessageRefused>, HubPairingError> {
        let _ = (keys, handshake, key, from, hello);
        todo!()
    }

    /// Warns, once per agent while the hub runs, that it refused a second
    /// computer under `agent`'s ID; the ones after are refused unlogged.
    fn warn_second(&self, agent: &AgentRecord) {
        let first = self
            .warned_second
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent.agent_id);
        if first {
            log::warn!("{}", logged::second_machine(agent));
        }
    }
}

//! The hub's signed `Welcome` to a proved agent's `Hello`, and what the
//! `Hello` changes: the computer taken under the agent's ID, a second one
//! refused (decision 150), its machine zone and version (#1707), where its
//! outbox stands (decision 177), and a statement that the hub it left is
//! gone or the hold after leaving that hub (#2078); and every agent listed
//! with where it stands (decisions 120 and 121, "Hostnames").

use std::collections::HashMap;
use std::sync::PoisonError;

use domain::fleet::{
    AgentEnvelope, AgentRecord, Approval, EpochSeconds, FIRST_SEQUENCE, Hello, HubEnvelope, Intake,
    IntakeFrom, IntakeRefusal, IntakeRequest, ListedAgent, MachineCheck, MachineVersion,
    PairRefusal, PairingSummary, PayloadDigest, PublicKey, Shape, SignedMessage, Welcome,
    hello_kind, intake_flags, list_agents, starts_new_epoch, welcome_kind,
};
use domain::maintenance::{Heard, HeardOldHubGone, OldHubGone, ReportedHold};
use domain::{AgentId, Timestamp};

use super::{
    HelloAnswer, HubHandshake, HubKeys, HubPairing, HubPairingError, MessageRefused, Warned, fleet,
    known, logged,
};
use crate::pairing::wire::{read_hello, welcome_payload};
use crate::ports::KeptSummary;

/// What `hello` says pairing changes on its machine, marked as asking
/// first when it lists `consent` among its `reads` (#2220).
fn summary_of(hello: &Hello) -> Option<PairingSummary> {
    hello
        .summary
        .clone()
        .map(|summary| summary.with_consent(hello.reads.reads(Shape::Consent)))
}

impl HubPairing {
    /// Every agent the hub has registered, oldest first, each pending one
    /// flagged with the agent its hostname looks like (decision 120,
    /// "Hostnames"), which the pending row shows (decision 121), and each
    /// with when the hub last refused a second computer under its ID
    /// (decision 150), what its person said of the hub it left while the
    /// hub shows it, and when the hold after leaving it told the hub of
    /// ends while it runs (#2078); then each machine waiting after a
    /// recovery from the Recovery Kit, oldest first, as the agent it waits
    /// to become, with what the hub flags on its row (decision 185).
    pub async fn agents(&self) -> Result<Vec<ListedAgent>, HubPairingError> {
        // The waiting machines are read before the registry: an approval or
        // a token pairing that moves one into the registry between the two
        // reads lists it twice for this one read, never not at all. Neither
        // read touches the other's table (plan review 1).
        let waiting = self.waiting().await?;
        let registered = self.registered().await?;
        let flags = intake_flags(&waiting, &registered);
        let summaries: HashMap<_, _> = self
            .registry
            .summaries()
            .await?
            .into_iter()
            .filter_map(|(id, key, kept)| Some(((id, key), self.readable(id, kept)?)))
            .collect();
        let mut listed = list_agents(registered);
        for agent in &mut listed {
            agent.refused_connection = self.refused_connection(agent.record.agent_id);
            agent.summary = summaries
                .get(&(agent.record.agent_id, agent.record.key))
                .cloned();
        }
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
        // A waiting machine's lookalike is listed where a pending agent's
        // is, so the page flags both alike.
        listed.extend(
            waiting
                .iter()
                .zip(flags)
                .map(|(entry, mut flags)| ListedAgent {
                    record: super::approval::waiting_record(entry),
                    looks_like: flags.looks_like.take(),
                    second_machine_at: None,
                    old_hub_gone: None,
                    held_after_leaving: None,
                    refused_connection: None,
                    intake: Some(flags),
                    summary: summaries.get(&(entry.agent_id, entry.key)).cloned(),
                }),
        );
        Ok(listed)
    }

    /// What `agent`'s latest `Hello` said pairing changes on it (#2218),
    /// or none when it hasn't said: read from its row alone, so no other
    /// machine's can fail its approval.
    pub async fn summary_of(
        &self,
        agent: &AgentRecord,
    ) -> Result<Option<PairingSummary>, HubPairingError> {
        let kept = self.registry.summary(agent.agent_id, &agent.key).await?;
        Ok(kept.and_then(|kept| self.readable(agent.agent_id, kept)))
    }

    /// The summary `kept` for `agent`; none when this build can't read it,
    /// which the hub's log says once.
    fn readable(&self, agent: AgentId, kept: KeptSummary) -> Option<PairingSummary> {
        match kept {
            KeptSummary::Read(summary) => Some(summary),
            KeptSummary::Unreadable => {
                self.warn_once(Warned::UnreadableSummary, agent, || {
                    logged::unreadable_summary(agent)
                });
                None
            }
        }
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
        let read = match self.first_hello(keys, handshake, &agent.key, hello) {
            Ok(read) => read,
            Err(refused) => return Ok(Err(refused)),
        };
        let check = self
            .registry
            .check_machine(agent.agent_id, read.machine.as_ref(), self.clock.now())
            .await?;
        if check.is_some_and(|check| !check.takes()) {
            self.warn_once(Warned::SecondComputer, agent.agent_id, || {
                logged::second_machine(agent)
            });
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
        // What pairing changes on it, for a person to see before approving
        // it; none when this `Hello` doesn't say, never what an earlier one
        // said (#2218).
        let summarized = self
            .registry
            .record_summary(agent.agent_id, summary_of(&read).as_ref())
            .await?;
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
        // Told once all are kept, so a page that reads the list then finds
        // the hold as it now stands, an ended one gone (#2078).
        if said || held || summarized {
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
        let welcome = Welcome {
            new_epoch,
            ..Welcome::answering(
                &read,
                Approval::of(agent.status),
                self.version.clone(),
                self.signed_at(),
            )
        };
        Ok(Ok(HelloAnswer::Welcome {
            envelope: self.signed_welcome(keys, handshake, &welcome)?,
            outbox_stated: read.outbox.is_some(),
        }))
    }

    /// The hub's answer to `hello`, the first message of a machine waiting
    /// after a recovery from the Recovery Kit, whose proof with `counter`
    /// held under `key` on a connection from `from` (§16, decision 185):
    /// checked as [`welcome`](Self::welcome) checks a `Hello`, then taken to
    /// the intake while the hold still runs, and answered with a signed
    /// `Welcome` that says it waits; a signed refusal when the hold has run
    /// since its proof, or the intake is full, holds another computer under
    /// its ID and key, or a person removed it; and no answer when the
    /// registry took its ID meanwhile, whose next connection takes the
    /// registry's path. Its summary is kept on the waiting entry for the
    /// approval; nothing else it says is acted on (I1): neither a hold after
    /// leaving nor a statement that the hub it left is gone is heard, and its
    /// reports are acted on in no way.
    pub async fn welcome_waiting(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        key: PublicKey,
        counter: u64,
        from: IntakeFrom,
        hello: &AgentEnvelope,
    ) -> Result<Result<HelloAnswer, MessageRefused>, HubPairingError> {
        let read = match self.first_hello(keys, handshake, &key, hello) {
            Ok(read) => read,
            Err(refused) => return Ok(Err(refused)),
        };
        // The proof only chose this path: the hold may have run since, and
        // then the `Hello` is refused as a proof the hub no longer takes.
        if !self.intake_open(keys) {
            let refused = self.refuse(keys, handshake, &PairRefusal::ProofRefused)?;
            return Ok(Ok(HelloAnswer::Refused(refused)));
        }
        let now = self.clock.now();
        let request = IntakeRequest {
            agent_id: handshake.agent_id,
            key,
            hostname: read.hostname.clone(),
            kind: handshake.kind,
            from,
            counter,
            machine: read.machine,
        };
        let taken = self.registry.take_intake(&request, now).await?;
        // The take dropped what lapsed in its own step, which only the
        // intake's paths run, so an entry that can't be read never stops a
        // registered machine's proof or a token pairing.
        for entry in &taken.lapsed.entries {
            log::info!("{}", logged::waiting_lapsed(entry));
        }
        if let Some(line) = logged::unreadable_lapsed(taken.lapsed.unreadable) {
            log::warn!("{line}");
        }
        let intake = match taken.decided {
            Ok(intake) => intake,
            Err(refusal) => {
                if matches!(refusal, IntakeRefusal::SecondComputer) {
                    self.warn_once(Warned::SecondWaiting, request.agent_id, || {
                        logged::second_waiting(&request)
                    });
                }
                if matches!(refusal, IntakeRefusal::Unreadable) {
                    self.warn_once(Warned::UnreadableWaiting, request.agent_id, || {
                        logged::unreadable_waiting(&request)
                    });
                }
                // Registered since the proof: the connection's binding kind
                // may not be the one the registry holds, so it is closed
                // unanswered, never told to pair again.
                let Some(code) = refusal.code() else {
                    return Ok(Err(MessageRefused::NotTaken));
                };
                let refused = self.signed_refusal(keys, handshake, code, None)?;
                return Ok(Ok(HelloAnswer::Refused(refused)));
            }
        };
        let summarized = self
            .registry
            .record_intake_summary(request.agent_id, &request.key, summary_of(&read).as_ref())
            .await?;
        if let Intake::Entered(entry) = &intake {
            log::info!("{}", logged::waiting_after_recovery(entry));
            self.tell(fleet::waiting_after_recovery(entry)).await;
        } else if summarized {
            self.tell(api::UiEvent::MachineNoted {
                machine: request.agent_id.as_uuid().to_string(),
            })
            .await;
        }
        let welcome = Welcome::answering(
            &read,
            Approval::Pending,
            self.version.clone(),
            self.signed_at(),
        );
        Ok(Ok(HelloAnswer::Welcome {
            envelope: self.signed_welcome(keys, handshake, &welcome)?,
            outbox_stated: read.outbox.is_some(),
        }))
    }

    /// `hello`, read, when it holds as the first message on the connection
    /// `handshake` names: signed by `key` on that connection, sequence
    /// number 1, kind `Hello`, a payload that reads.
    fn first_hello(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        key: &PublicKey,
        hello: &AgentEnvelope,
    ) -> Result<Hello, MessageRefused> {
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
            .verify(key, &signed.to_bytes(), &hello.signature)
        {
            return Err(MessageRefused::Unsigned);
        }
        if hello.seq != FIRST_SEQUENCE {
            return Err(MessageRefused::OutOfSequence);
        }
        if hello.kind != hello_kind() {
            return Err(MessageRefused::Unexpected);
        }
        read_hello(&hello.payload).map_err(|_| MessageRefused::Unexpected)
    }

    /// Now on the hub's clock, as a `Welcome` carries it.
    fn signed_at(&self) -> EpochSeconds {
        EpochSeconds::from_timestamp(self.clock.now()).unwrap_or(EpochSeconds::from_seconds(0))
    }

    /// `welcome`, signed as the hub's first message on the connection
    /// `handshake` names.
    fn signed_welcome(
        &self,
        keys: &HubKeys,
        handshake: &HubHandshake,
        welcome: &Welcome,
    ) -> Result<HubEnvelope, HubPairingError> {
        let payload = welcome_payload(welcome);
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
        Ok(HubEnvelope {
            kind,
            seq: FIRST_SEQUENCE,
            expires_at,
            payload,
            signature,
        })
    }

    /// Warns with `line`, once per machine ID and `why` while the hub runs,
    /// as of a computer refused under `agent`; the ones after go unlogged.
    fn warn_once(&self, why: Warned, agent: AgentId, line: impl FnOnce() -> String) {
        let first = self
            .warned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((why, agent));
        if first {
            log::warn!("{}", line());
        }
    }
}

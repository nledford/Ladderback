//! The handshake's messages between the core's types and their frames on the
//! wire (`api::sync`): a key, a nonce and a signature as the unpadded
//! base64url of their bytes, an agent ID as its UUID's text. A frame is read
//! into the core's types here, once, as it arrives, and a field that doesn't
//! hold what it must refuses the whole frame.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use api::MsgArg;
use api::sync::{
    AckPayload, AgentApproval, AgentFrame, FloorPayload, GrantPayload, GrantsPayload,
    HandoverFrame, HeldAfterLeavingPayload, HelloPayload, HolderFrame, HubFrame, MAX_FRAME_BYTES,
    OldHubGonePayload, OutboxPayload, PairingSummaryPayload, RecoveryFrame, RefusedPayload,
    ReleasePayload, ReleasedPayload, RepoPayload, ReportPayload, ReposPayload, WarningCountPayload,
    WelcomePayload, WithheldPayload,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::fleet::{
    Accepts, Ack, AgentEnvelope, AgentReport, Approval, BindingKind, Challenge, Connect,
    EpochSeconds, FailureDetail, FailureWords, Handshakes, Happening, Hello, Holder, Hostname,
    HubEnvelope, KEY_BYTES, MAX_RECOVERIES, MAX_SUMMARY_REPOSITORIES, MachineFingerprint,
    MachineVersion, MachineZone, Nonce, OutboxEpoch, OutboxPosition, Pair, PairAnswer, Paired,
    PairingSummary, Proof, Protocols, PublicKey, Recovery, Refused, ReportSeq, SIGNATURE_BYTES,
    ShapesRead, Signature, WarningCount, WarningCounts, Welcome, WireName,
};
use domain::maintenance::{
    Grant, LeaseEpoch, MAX_HELD_BY_BYTES, OldHubGone, Refusal, RepoGrants, ReportedFloor,
    ReportedHold, RepositoryReport,
};
use domain::planning::Maintenance;
use domain::{AgentId, OperationId, RepositoryAlias, RepositoryId, Timestamp, Uuid};

use super::proven::HubBuild;

use crate::ports::OutboxEntry;

mod commands;
mod live;
mod pages;
mod reads;

pub use commands::{
    answer_to, command_payload, command_result_payload, read_command, read_command_result,
};

pub use live::{
    heartbeat_ack_payload, heartbeat_payload, plans_ack_payload, plans_in_one_frame, plans_payload,
    progress_payload, read_heartbeat, read_heartbeat_ack, read_plans, read_plans_ack,
    read_progress,
};

pub use pages::{PageOf, grant_pages, joined, page_fits, weighs_most};
pub use reads::{ReadPage, read_payload, read_read, read_read_result, read_result_payload};

/// What an agent's frame holds, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentMessage {
    Connect(Connect),
    Pair(Pair),
    Proof(Proof),
    Signed(AgentEnvelope),
}

/// What a hub's frame holds, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubMessage {
    Challenge(Challenge),
    Answer(PairAnswer),
    Signed(HubEnvelope),
}

/// A frame whose field doesn't hold what it must: bytes of another length or
/// encoding, a key the protocol refuses, an agent ID that isn't a UUID, an
/// unknown binding kind, or a hostname or code that isn't one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireRefused;

/// `version` is the agent's build, which the hub names when a frame of the
/// agent's doesn't read (#2031); none where it isn't known.
pub fn connect_frame(connect: &Connect, version: Option<&MachineVersion>) -> AgentFrame {
    AgentFrame::Connect {
        machine_id: connect.agent_id.as_uuid().hyphenated().to_string(),
        machine_nonce: encoded(connect.agent_nonce.as_bytes()),
        binding_kind: connect.binding_kind.byte(),
        machine_version: version.map(|version| version.as_str().to_owned()),
        reads: reads_names(connect.reads),
    }
}

pub fn pair_frame(pair: &Pair) -> AgentFrame {
    AgentFrame::Pair {
        pairing_key: encoded(pair.pairing_key.as_bytes()),
        machine_key: encoded(pair.agent_key.as_bytes()),
        counter: pair.counter,
        hostname: pair.hostname.as_str().to_owned(),
        zone: pair.zone.as_ref().map(|zone| zone.as_str().to_owned()),
        pairing_signature: encoded(pair.pairing_signature.as_bytes()),
        machine_signature: encoded(pair.agent_signature.as_bytes()),
    }
}

/// `version` is the hub's build (#2031).
pub fn challenge_frame(challenge: &Challenge, version: Option<&MachineVersion>) -> HubFrame {
    HubFrame::Challenge {
        hub_nonce: encoded(challenge.hub_nonce.as_bytes()),
        hub_key: encoded(challenge.hub_key.as_bytes()),
        hub_handshakes: challenge.hub_handshakes.bits(),
        hub_proof: encoded(challenge.hub_proof.as_bytes()),
        // Ordinary rotation isn't built, so a hub has no handover to send.
        handovers: Vec::new(),
        recoveries: recovery_frames(&challenge.recoveries),
        hub_version: version.map(|version| version.as_str().to_owned()),
        reads: reads_names(challenge.reads),
    }
}

/// A `reads` list on the wire: absent when it names no shape, as a build
/// before the lists sends none (#2212).
fn reads_names(reads: ShapesRead) -> Option<Vec<String>> {
    (!reads.is_empty()).then(|| reads.names().map(str::to_owned).collect())
}

/// The shapes a `reads` list names, read where it enters (#2212): none
/// when it is absent, and a name this build doesn't know, or past the
/// list's bounds, passed over, never refusing the frame.
fn reads_of(names: Option<&Vec<String>>) -> ShapesRead {
    names.map_or(ShapesRead::NONE, |names| {
        ShapesRead::from_names(names.iter().map(String::as_str))
    })
}

/// Each recovery's frame, oldest first.
fn recovery_frames(recoveries: &[Recovery]) -> Vec<RecoveryFrame> {
    recoveries
        .iter()
        .map(|recovery| RecoveryFrame {
            number: recovery.number,
            made_at: recovery.made_at.seconds(),
            old_recovery_key: encoded(recovery.old_recovery_key.as_bytes()),
            new_recovery_key: encoded(recovery.new_recovery_key.as_bytes()),
            new_hub_key: encoded(recovery.new_hub_key.as_bytes()),
            handover_signature: encoded(recovery.handover_signature.as_bytes()),
            rotation_signature: encoded(recovery.rotation_signature.as_bytes()),
        })
        .collect()
}

/// The most handovers a `Challenge` may carry (§16, decision 120,
/// "Rotation, recovery and the handover chain").
const MAX_HANDOVERS: usize = 8;

/// Whether a `Challenge`'s handovers read: at most [`MAX_HANDOVERS`], each
/// key and signature read strictly (decision 203). This build follows no
/// ordinary rotation, so it keeps none of them.
fn handovers_read(frames: &[HandoverFrame]) -> Result<(), WireRefused> {
    if frames.len() > MAX_HANDOVERS {
        return Err(WireRefused);
    }
    for frame in frames {
        key(&frame.old_key)?;
        key(&frame.new_key)?;
        signature(&frame.signature)?;
    }
    Ok(())
}

/// The recoveries a `Challenge`'s frames hold: at most
/// [`MAX_RECOVERIES`], each key and signature read strictly. A list past
/// that refuses the frame; whether the recoveries follow each other is the
/// machine's check (`domain::fleet::follow_recoveries`).
fn recoveries_of(frames: &[RecoveryFrame]) -> Result<Vec<Recovery>, WireRefused> {
    if frames.len() > MAX_RECOVERIES {
        return Err(WireRefused);
    }
    frames
        .iter()
        .map(|frame| {
            Ok(Recovery {
                number: frame.number,
                made_at: EpochSeconds::from_seconds(frame.made_at),
                old_recovery_key: key(&frame.old_recovery_key)?,
                new_recovery_key: key(&frame.new_recovery_key)?,
                new_hub_key: key(&frame.new_hub_key)?,
                handover_signature: signature(&frame.handover_signature)?,
                rotation_signature: signature(&frame.rotation_signature)?,
            })
        })
        .collect()
}

pub fn answer_frame(answer: &PairAnswer) -> HubFrame {
    match answer {
        PairAnswer::Paired(paired) => HubFrame::Paired {
            recovery_key: encoded(paired.recovery_key.as_bytes()),
            signature: encoded(paired.signature.as_bytes()),
            hostname: paired
                .hostname
                .as_ref()
                .map(|hostname| hostname.as_str().to_owned()),
            status: paired.approval.map(status_of),
        },
        PairAnswer::Refused(refused) => HubFrame::Refused {
            code: refused.code.as_str().to_owned(),
            holder: refused.holder.as_ref().map(|holder| HolderFrame {
                hostname: holder.hostname.as_str().to_owned(),
                last_seen: holder.last_seen.seconds(),
            }),
            signature: encoded(refused.signature.as_bytes()),
        },
    }
}

pub fn proof_frame(proof: &Proof) -> AgentFrame {
    AgentFrame::Proof {
        counter: proof.counter,
        machine_key: encoded(proof.agent_key.as_bytes()),
        machine_proof: encoded(proof.agent_proof.as_bytes()),
    }
}

pub fn agent_envelope_frame(envelope: &AgentEnvelope) -> AgentFrame {
    AgentFrame::Signed {
        kind: envelope.kind.as_str().to_owned(),
        seq: envelope.seq,
        payload: encoded(&envelope.payload),
        signature: encoded(envelope.signature.as_bytes()),
    }
}

pub fn hub_envelope_frame(envelope: &HubEnvelope) -> HubFrame {
    HubFrame::Signed {
        kind: envelope.kind.as_str().to_owned(),
        seq: envelope.seq,
        expires_at: envelope.expires_at.seconds(),
        payload: encoded(&envelope.payload),
        signature: encoded(envelope.signature.as_bytes()),
    }
}

/// The bytes of `hello`'s payload, which the agent signs.
pub fn hello_payload(hello: &Hello) -> Vec<u8> {
    HelloPayload {
        machine_version: hello.agent_version.clone(),
        hostname: hello.hostname.as_str().to_owned(),
        protocols: range(hello.protocols),
        clock: hello.clock.seconds(),
        zone: hello.zone.as_ref().map(|zone| zone.as_str().to_owned()),
        machine: hello.machine.as_ref().map(MachineFingerprint::to_hex),
        outbox: hello.outbox.map(outbox_payload),
        accepts: hello
            .accepts
            .as_ref()
            .map(|accepts| accepts.names().map(str::to_owned).collect()),
        old_hub_gone: hello.old_hub_gone.as_ref().map(old_hub_gone_payload),
        held_after_leaving: hello
            .held_after_leaving
            .as_ref()
            .map(held_after_leaving_payload),
        reads: reads_names(hello.reads),
        summary: hello.summary.as_ref().map(pairing_summary_payload),
    }
    .to_bytes()
}

/// A machine's pairing summary on the wire (#2218).
fn pairing_summary_payload(summary: &PairingSummary) -> PairingSummaryPayload {
    PairingSummaryPayload {
        pausing: summary
            .pausing
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect(),
        pausing_more: summary.pausing_more,
        hub_commands: summary.hub_commands,
        left_out: summary
            .left_out
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect(),
        left_out_more: summary.left_out_more,
    }
}

/// The pairing summary a `Hello` carries, read where it enters (#2218):
/// each list at most [`MAX_SUMMARY_REPOSITORIES`] valid aliases, a longer
/// list or a name that isn't one refusing the frame.
fn pairing_summary(payload: PairingSummaryPayload) -> Result<PairingSummary, WireRefused> {
    let mut pausing = Vec::with_capacity(payload.pausing.len());
    if payload.pausing.len() > MAX_SUMMARY_REPOSITORIES {
        return Err(WireRefused);
    }
    for name in payload.pausing {
        pausing.push(RepositoryAlias::parse(&name).map_err(|_| WireRefused)?);
    }
    if payload.left_out.len() > MAX_SUMMARY_REPOSITORIES {
        return Err(WireRefused);
    }
    let mut left_out = Vec::with_capacity(payload.left_out.len());
    for name in payload.left_out {
        left_out.push(RepositoryAlias::parse(&name).map_err(|_| WireRefused)?);
    }
    Ok(PairingSummary {
        pausing,
        pausing_more: payload.pausing_more,
        hub_commands: payload.hub_commands,
        left_out,
        left_out_more: payload.left_out_more,
        consent: false,
    })
}

/// Where an outbox stands, on the wire: its epoch as its UUID's text.
fn outbox_payload(position: OutboxPosition) -> OutboxPayload {
    OutboxPayload {
        epoch: position.epoch.as_uuid().to_string(),
        next: position.next.get(),
    }
}

/// Where an outbox stands, as a `Hello` says it; an epoch that isn't a
/// UUID, or a place of 0 or past `i64::MAX`, which the hub's store can't
/// hold, refuses the frame.
fn outbox_position(payload: OutboxPayload) -> Result<OutboxPosition, WireRefused> {
    Ok(OutboxPosition {
        epoch: OutboxEpoch::from_uuid(uuid(&payload.epoch)?),
        next: ReportSeq::new(payload.next)
            .filter(|next| i64::try_from(next.get()).is_ok())
            .ok_or(WireRefused)?,
    })
}

/// The `Hello` a payload's bytes hold.
pub fn read_hello(bytes: &[u8]) -> Result<Hello, WireRefused> {
    let payload = HelloPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    Ok(Hello {
        agent_version: payload.machine_version,
        hostname: Hostname::parse(&payload.hostname).map_err(|_| WireRefused)?,
        protocols: protocols(payload.protocols)?,
        clock: EpochSeconds::from_seconds(payload.clock),
        zone: zone(payload.zone.as_deref())?,
        machine: payload
            .machine
            .as_deref()
            .map(|text| MachineFingerprint::from_hex(text).map_err(|_| WireRefused))
            .transpose()?,
        outbox: payload.outbox.map(outbox_position).transpose()?,
        accepts: payload
            .accepts
            .as_ref()
            .map(|names| Accepts::from_names(names.iter().map(String::as_str)))
            .transpose()
            .map_err(|_| WireRefused)?,
        old_hub_gone: payload
            .old_hub_gone
            .and_then(|said| old_hub_gone(&said, payload.clock)),
        held_after_leaving: payload
            .held_after_leaving
            .as_ref()
            .and_then(held_after_leaving),
        reads: reads_of(payload.reads.as_ref()),
        summary: payload.summary.map(pairing_summary).transpose()?,
    })
}

/// The hold after leaving a machine tells its next hub, on the wire.
fn held_after_leaving_payload(held: &ReportedHold) -> HeldAfterLeavingPayload {
    HeldAfterLeavingPayload {
        held_for_secs: held.held_for_secs(),
        hub_key: held.hub().as_ref().map(|key| encoded(key.as_bytes())),
    }
}

/// The hold after leaving a `Hello` carries, read where it enters
/// (#2078): none for 0 seconds, capped to the hold after leaving, and
/// naming no hub for a key that isn't one, the `Hello` taken in every case
/// ([`ReportedHold::heard`]).
fn held_after_leaving(said: &HeldAfterLeavingPayload) -> Option<ReportedHold> {
    ReportedHold::heard(
        said.held_for_secs,
        said.hub_key.as_deref().and_then(|text| key(text).ok()),
    )
}

/// The statement that the hub a machine left is gone, on the wire: its
/// times in whole seconds, rounded down.
fn old_hub_gone_payload(said: &OldHubGone) -> OldHubGonePayload {
    OldHubGonePayload {
        hub_key: said.hub.as_ref().map(|key| encoded(key.as_bytes())),
        stated_at: seconds_down(said.stated_at),
        hold_until: said.hold_until.map(seconds_down),
    }
}

/// The statement a `Hello` whose clock read `clock` carries, read where it
/// enters (#2078): none, and the `Hello` still taken, for a key that
/// isn't one, a time past what the hub can keep, or one no machine could
/// have said ([`OldHubGone::heard`]).
fn old_hub_gone(said: &OldHubGonePayload, clock: u64) -> Option<OldHubGone> {
    let hub = match said.hub_key.as_deref() {
        Some(text) => Some(key(text).ok()?),
        None => None,
    };
    let hold_until = match said.hold_until {
        Some(seconds) => Some(time(seconds).ok()?),
        None => None,
    };
    OldHubGone::heard(
        hub,
        time(said.stated_at).ok()?,
        hold_until,
        time(clock).ok()?,
    )
}

/// The bytes of `welcome`'s payload, which the hub signs.
pub fn welcome_payload(welcome: &Welcome) -> Vec<u8> {
    WelcomePayload {
        protocol: welcome.protocol,
        hub_protocols: range(welcome.hub_protocols),
        machine_protocols: range(welcome.agent_protocols),
        generation: welcome.generation,
        hub_handshakes: welcome.hub_handshakes.bits(),
        hub_version: welcome.hub_version.clone(),
        signed_at: welcome.signed_at.seconds(),
        status: status_of(welcome.approval),
        new_epoch: welcome.new_epoch,
        reads: reads_names(welcome.reads),
    }
    .to_bytes()
}

/// The `Welcome` a payload's bytes hold.
pub fn read_welcome(bytes: &[u8]) -> Result<Welcome, WireRefused> {
    let payload = WelcomePayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    Ok(Welcome {
        protocol: payload.protocol,
        hub_protocols: protocols(payload.hub_protocols)?,
        agent_protocols: protocols(payload.machine_protocols)?,
        generation: payload.generation,
        hub_handshakes: Handshakes::from_bits(payload.hub_handshakes),
        hub_version: payload.hub_version,
        signed_at: EpochSeconds::from_seconds(payload.signed_at),
        approval: approval_of(payload.status),
        new_epoch: payload.new_epoch,
        reads: reads_of(payload.reads.as_ref()),
    })
}

/// The bytes of a report's payload, which the agent signs: the epoch and
/// the operation as their UUIDs' text, what happened as `started`,
/// `succeeded`, `cancelled` or `failed` with the code's wire name and the
/// machine's own words for it, and an end's warnings (decision 187).
pub fn report_payload(entry: &OutboxEntry) -> Vec<u8> {
    let (event, code, words) = match &entry.report.happening {
        Happening::Started => ("started", None, None),
        Happening::Succeeded => ("succeeded", None, None),
        Happening::Failed { code, words } => {
            ("failed", Some(code.as_str().to_owned()), Some(words))
        }
        Happening::Canceled => ("cancelled", None, None),
    };
    let warnings = &entry.report.warnings;
    ReportPayload {
        epoch: entry.epoch.as_uuid().to_string(),
        seq: entry.seq.get(),
        op_id: entry.report.op_id.as_uuid().to_string(),
        event: event.to_owned(),
        at: entry.report.at.seconds(),
        code,
        args: words
            .and_then(|words| words.args.as_deref())
            .and_then(|args| serde_json::from_str(args).ok()),
        detail: words
            .and_then(|words| words.detail.as_ref())
            .map(|detail| detail.as_str().to_owned()),
        warnings: warnings
            .counts()
            .iter()
            .map(|count| WarningCountPayload {
                code: count.code.as_str().to_owned(),
                count: count.count.get(),
            })
            .collect(),
        more_warnings: (warnings.more() > 0).then_some(warnings.more()),
    }
    .to_bytes()
}

/// `report` as it fits its frame however late in its outbox it comes
/// (decision 187, "A report always fits its frame"): the engine's words
/// cut shorter at a character boundary, then left out, then the warnings
/// past what fits counted with the rest, and at last the arguments, which
/// leaves the code alone.
pub fn fitted(mut report: AgentReport) -> AgentReport {
    loop {
        let over = frame_bytes(&report).saturating_sub(MAX_FRAME_BYTES);
        if over == 0 {
            return report;
        }
        if let Happening::Failed { words, .. } = &report.happening
            && let Some(detail) = &words.detail
        {
            let detail = detail.clone();
            let cut = longest_fit(&report, &detail);
            if let Happening::Failed { words, .. } = &mut report.happening {
                words.detail = cut;
            }
        } else if !report.warnings.counts().is_empty() {
            report.warnings = report.warnings.without_last();
        } else if let Happening::Failed { words, .. } = &mut report.happening
            && words.args.is_some()
        {
            words.args = None;
        } else {
            return report;
        }
    }
}

/// The longest cut of `detail` with which `report`'s frame fits, found by a
/// binary search over where its characters end, since a shorter cut never
/// makes a longer frame: none when even its first character doesn't fit.
fn longest_fit(report: &AgentReport, detail: &FailureDetail) -> Option<FailureDetail> {
    let fits = |end: usize| {
        let mut tried = report.clone();
        if let Happening::Failed { words, .. } = &mut tried.happening {
            words.detail = detail.shorter(end);
        }
        frame_bytes(&tried) <= MAX_FRAME_BYTES
    };
    let text = detail.as_str();
    let ends: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .skip(1)
        .chain([text.len()])
        .collect();
    let fitting = ends.partition_point(|&end| fits(end));
    detail.shorter(*ends.get(fitting.checked_sub(1)?)?)
}

/// The most bytes `report`'s frame can take: at the last place an outbox
/// gives, signed.
fn frame_bytes(report: &AgentReport) -> usize {
    let entry = OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::nil()),
        seq: ReportSeq::new(i64::MAX.unsigned_abs()).unwrap_or(ReportSeq::FIRST),
        report: report.clone(),
    };
    AgentFrame::Signed {
        kind: domain::fleet::report_kind().as_str().to_owned(),
        seq: u64::MAX,
        payload: encoded(&report_payload(&entry)),
        signature: encoded(&[0; SIGNATURE_BYTES]),
    }
    .to_text()
    .len()
}

/// The report a payload's bytes hold: a place of 0 or past `i64::MAX`,
/// which the hub's store can't hold, an event this build doesn't know, a
/// failure without its code or a start, success or cancel with one refuses
/// it. The machine's words for a failure and an end's warnings refuse
/// nothing: what doesn't read is left out, and the code shows alone
/// (decision 187).
pub fn read_report(bytes: &[u8]) -> Result<OutboxEntry, WireRefused> {
    let payload = ReportPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let code = payload.code.as_deref().map(WireName::parse);
    let happening = match (payload.event.as_str(), code) {
        ("started", None) => Happening::Started,
        ("succeeded", None) => Happening::Succeeded,
        ("failed", Some(Ok(code))) => Happening::Failed {
            code,
            words: FailureWords {
                args: payload.args.and_then(typed_args),
                detail: payload.detail.as_deref().and_then(FailureDetail::cut),
            },
        },
        ("cancelled", None) => Happening::Canceled,
        _ => return Err(WireRefused),
    };
    let warnings = if matches!(happening, Happening::Started) {
        WarningCounts::none()
    } else {
        warnings_of(payload.warnings, payload.more_warnings.unwrap_or(0))
    };
    Ok(OutboxEntry {
        epoch: OutboxEpoch::from_uuid(uuid(&payload.epoch)?),
        seq: ReportSeq::new(payload.seq)
            .filter(|seq| i64::try_from(seq.get()).is_ok())
            .ok_or(WireRefused)?,
        report: AgentReport {
            op_id: OperationId::from_uuid(uuid(&payload.op_id)?),
            happening,
            at: EpochSeconds::from_seconds(payload.at),
            warnings,
        },
    })
}

/// A failure's arguments as the store keeps them, when each is one this
/// build reads ([`MsgArg`]); none otherwise, or when there are none.
fn typed_args(args: serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let typed: BTreeMap<String, MsgArg> =
        serde_json::from_value(serde_json::Value::Object(args)).ok()?;
    serde_json::to_string(&typed).ok()
}

/// An end's warnings as a report's payload counts them; none when they
/// don't read as decision 187 has them.
fn warnings_of(warnings: Vec<WarningCountPayload>, more: u64) -> WarningCounts {
    let counts = warnings
        .into_iter()
        .map(|warning| {
            Some(WarningCount {
                code: WireName::parse(&warning.code).ok()?,
                count: NonZeroU64::new(warning.count)?,
            })
        })
        .collect::<Option<Vec<_>>>();
    counts
        .and_then(|counts| WarningCounts::from_parts(counts, more))
        .unwrap_or_default()
}

/// The bytes of `ack`'s payload, which the hub signs.
pub fn ack_payload(ack: Ack) -> Vec<u8> {
    AckPayload {
        epoch: ack.epoch.as_uuid().to_string(),
        seq: ack.seq.get(),
    }
    .to_bytes()
}

/// The acknowledgement a payload's bytes hold.
pub fn read_ack(bytes: &[u8]) -> Result<Ack, WireRefused> {
    let payload = AckPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    Ok(Ack {
        epoch: OutboxEpoch::from_uuid(uuid(&payload.epoch)?),
        seq: ReportSeq::new(payload.seq).ok_or(WireRefused)?,
    })
}

/// The UUID `text` holds, in its hyphenated form only.
fn uuid(text: &str) -> Result<Uuid, WireRefused> {
    Uuid::try_parse(text).map_err(|_| WireRefused)
}

/// The most repositories one `ReposSnapshot` names to a hub that doesn't
/// read pages, as one before them takes, so its frame, with each floor's
/// proof, and the `RepoGrants` that answers it, with each entry's
/// signature, stay within [`MAX_FRAME_BYTES`] once signed and encoded: an
/// agent that uses more reports those its report plan names, the ones it
/// maintains itself first, and is granted no lease on the others.
pub const MAX_REPORTED_REPOSITORIES: usize = 9;

/// The bytes of a `ReposSnapshot`'s payload, which the agent signs: `page`
/// of a report in pages, or, with none, at most the first
/// [`MAX_REPORTED_REPOSITORIES`] of `reports` as the whole report.
pub fn repos_payload(reports: &[RepositoryReport], page: Option<PageOf>) -> Vec<u8> {
    let most = page.map_or(MAX_REPORTED_REPOSITORIES, |_| reports.len());
    ReposPayload {
        page: page.map(PageOf::page),
        pages: page.map(PageOf::pages),
        repos: reports
            .iter()
            .take(most)
            .map(|report| RepoPayload {
                repo_id: report.repository.as_str().to_owned(),
                requested_maintenance: report.request.as_str().to_owned(),
                others_snapshots: report.holds_other_agents_snapshots,
                floor: report.floor.map(|floor| FloorPayload {
                    epoch: floor.epoch.get(),
                    expires_at: seconds_down(floor.expires_at),
                    signature: encoded(floor.signature.as_bytes()),
                    held: floor.held,
                }),
            })
            .collect(),
    }
    .to_bytes()
}

/// The reports a `ReposSnapshot`'s bytes hold, and which page of the
/// report they are, none for a whole report, which names no page: a
/// repository ID that isn't one, a request this build doesn't know or a
/// page that isn't one refuses it. A whole report is read up to its first
/// [`MAX_REPORTED_REPOSITORIES`], as before pages.
pub fn read_repos(bytes: &[u8]) -> Result<(Vec<RepositoryReport>, Option<PageOf>), WireRefused> {
    let payload = ReposPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let page = match (payload.page, payload.pages) {
        (None, None) => None,
        (page, pages) => Some(PageOf::read(page, pages)?),
    };
    let most = page.map_or(MAX_REPORTED_REPOSITORIES, |_| payload.repos.len());
    let reports = payload
        .repos
        .iter()
        .take(most)
        .map(|repo| {
            Ok(RepositoryReport {
                repository: RepositoryId::parse(&repo.repo_id).map_err(|_| WireRefused)?,
                request: Maintenance::parse(&repo.requested_maintenance)
                    .map_err(|_| WireRefused)?,
                holds_other_agents_snapshots: repo.others_snapshots,
                floor: repo
                    .floor
                    .as_ref()
                    .map(|floor| {
                        Ok(ReportedFloor {
                            epoch: lease_epoch(floor.epoch)?,
                            expires_at: time(floor.expires_at)?,
                            signature: signature(&floor.signature)?,
                            held: floor.held,
                        })
                    })
                    .transpose()?,
            })
        })
        .collect::<Result<Vec<_>, WireRefused>>()?;
    Ok((reports, page))
}

/// The bytes of a `RepoGrants`'s payload, which the hub signs, as `page`
/// of an answer in pages, or with none as the whole answer. Each expiry
/// is rounded down to its second and the signing time up, so the lease
/// the agent counts never runs longer than the hub's.
pub fn grants_payload(grants: &RepoGrants, page: Option<PageOf>) -> Vec<u8> {
    GrantsPayload {
        page: page.map(PageOf::page),
        pages: page.map(PageOf::pages),
        generation: grants.generation,
        signed_at: seconds_up(grants.signed_at),
        grants: grants
            .grants
            .iter()
            .map(|grant| GrantPayload {
                repo_id: grant.repository.as_str().to_owned(),
                epoch: grant.epoch.get(),
                expires_at: seconds_down(grant.expires_at),
                signature: encoded(grant.signature.as_bytes()),
            })
            .collect(),
        refused: grants
            .refused
            .iter()
            .map(|refusal| RefusedPayload {
                repo_id: refusal.repository.as_str().to_owned(),
                held_by: refusal
                    .held_by
                    .as_ref()
                    .map(|name| name.cut_to(MAX_HELD_BY_BYTES).as_str().to_owned()),
            })
            .collect(),
        deferred: grants
            .deferred
            .iter()
            .map(|repository| repository.as_str().to_owned())
            .collect(),
    }
    .to_bytes()
}

/// The grants a `RepoGrants`'s bytes hold, and which page of the answer
/// they are: a repository ID that isn't one or named twice, an epoch of
/// 0, a generation or an epoch past `i64::MAX`, which the agent's store
/// can't hold, a time past the last there is or a page that isn't one
/// refuses them.
pub fn read_grants(bytes: &[u8]) -> Result<(RepoGrants, PageOf), WireRefused> {
    let payload = GrantsPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    let page = PageOf::read(payload.page, payload.pages)?;
    let grants = payload
        .grants
        .iter()
        .map(|grant| {
            Ok(Grant {
                repository: RepositoryId::parse(&grant.repo_id).map_err(|_| WireRefused)?,
                epoch: lease_epoch(grant.epoch)?,
                expires_at: time(grant.expires_at)?,
                signature: if grant.signature.is_empty() {
                    Signature::from_bytes([0; SIGNATURE_BYTES]).map_err(|_| WireRefused)?
                } else {
                    signature(&grant.signature)?
                },
            })
        })
        .collect::<Result<Vec<_>, WireRefused>>()?;
    let refused = payload
        .refused
        .iter()
        .map(|refusal| {
            Ok(Refusal {
                repository: RepositoryId::parse(&refusal.repo_id).map_err(|_| WireRefused)?,
                held_by: refusal
                    .held_by
                    .as_deref()
                    .map(|name| {
                        Hostname::parse(name)
                            .map(|name| name.cut_to(MAX_HELD_BY_BYTES))
                            .map_err(|_| WireRefused)
                    })
                    .transpose()?,
            })
        })
        .collect::<Result<Vec<_>, WireRefused>>()?;
    let deferred = payload
        .deferred
        .iter()
        .map(|repository| RepositoryId::parse(repository).map_err(|_| WireRefused))
        .collect::<Result<Vec<_>, WireRefused>>()?;
    let grants = RepoGrants {
        generation: storable(payload.generation)?,
        signed_at: time(payload.signed_at)?,
        grants,
        refused,
        deferred,
    };
    if !pages::named_once(&grants) {
        return Err(WireRefused);
    }
    Ok((grants, page))
}

/// Whether a `RepoGrants`'s bytes, which [`read_grants`] refuses, are an
/// answer from a hub older than decision 210: its grants alone, with
/// neither the `refused` nor the `deferred` list. Such an answer stays
/// refused, as it can't say which claims the hub refused, but the machine
/// can say why.
pub fn from_an_older_hub(bytes: &[u8]) -> bool {
    let Ok(serde_json::Value::Object(mut fields)) = serde_json::from_slice(bytes) else {
        return false;
    };
    if fields.contains_key("refused") || fields.contains_key("deferred") {
        return false;
    }
    for list in ["refused", "deferred"] {
        fields.insert(list.to_owned(), serde_json::Value::Array(Vec::new()));
    }
    serde_json::from_value::<GrantsPayload>(serde_json::Value::Object(fields)).is_ok()
}

/// The bytes of a `GrantsWithheld`'s payload, which the hub signs.
pub fn withheld_payload() -> Vec<u8> {
    WithheldPayload {}.to_bytes()
}

/// Whether bytes hold a `GrantsWithheld`'s payload.
pub fn read_withheld(bytes: &[u8]) -> Result<(), WireRefused> {
    WithheldPayload::from_bytes(bytes)
        .map(|_| ())
        .map_err(|_| WireRefused)
}

/// The seconds a grant's expiry is signed at in its `lease-entry`, as
/// `RepoGrants` carries it: rounded down.
pub fn entry_expiry(expires_at: Timestamp) -> EpochSeconds {
    EpochSeconds::from_seconds(seconds_down(expires_at))
}

/// The bytes of a `ReleaseAck`'s payload, which the agent signs.
pub fn release_payload(repository: &RepositoryId, epoch: LeaseEpoch) -> Vec<u8> {
    ReleasePayload {
        repo_id: repository.as_str().to_owned(),
        epoch: epoch.get(),
    }
    .to_bytes()
}

/// The release a `ReleaseAck`'s bytes hold.
pub fn read_release(bytes: &[u8]) -> Result<(RepositoryId, LeaseEpoch), WireRefused> {
    let payload = ReleasePayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    Ok((
        RepositoryId::parse(&payload.repo_id).map_err(|_| WireRefused)?,
        lease_epoch(payload.epoch)?,
    ))
}

/// The bytes of a `Released`'s payload, which the hub signs.
pub fn released_payload(
    repository: &RepositoryId,
    epoch: LeaseEpoch,
    signed_at: Timestamp,
) -> Vec<u8> {
    ReleasedPayload {
        repo_id: repository.as_str().to_owned(),
        epoch: epoch.get(),
        signed_at: seconds_up(signed_at),
    }
    .to_bytes()
}

/// The release a `Released`'s bytes say the hub took.
pub fn read_released(bytes: &[u8]) -> Result<(RepositoryId, LeaseEpoch), WireRefused> {
    let payload = ReleasedPayload::from_bytes(bytes).map_err(|_| WireRefused)?;
    time(payload.signed_at)?;
    Ok((
        RepositoryId::parse(&payload.repo_id).map_err(|_| WireRefused)?,
        lease_epoch(payload.epoch)?,
    ))
}

/// `number` when the agent's store can hold it: up to `i64::MAX`.
fn storable(number: u64) -> Result<u64, WireRefused> {
    i64::try_from(number)
        .map(|_| number)
        .map_err(|_| WireRefused)
}

fn lease_epoch(number: u64) -> Result<LeaseEpoch, WireRefused> {
    LeaseEpoch::new(storable(number)?).ok_or(WireRefused)
}

/// The time `seconds` after the Unix epoch.
fn time(seconds: u64) -> Result<Timestamp, WireRefused> {
    let seconds = i64::try_from(seconds).map_err(|_| WireRefused)?;
    Timestamp::from_second(seconds).map_err(|_| WireRefused)
}

/// `time`'s whole seconds since the Unix epoch, rounded down; 0 before it.
fn seconds_down(time: Timestamp) -> u64 {
    u64::try_from(time.as_second()).unwrap_or(0)
}

/// `time`'s seconds since the Unix epoch, rounded up; 0 before it.
fn seconds_up(time: Timestamp) -> u64 {
    let part = u64::from(time.subsec_nanosecond() > 0);
    seconds_down(time).saturating_add(part)
}

/// How `Welcome` and `Paired` say an agent's approval on the wire.
const fn status_of(approval: Approval) -> AgentApproval {
    match approval {
        Approval::Pending => AgentApproval::Pending,
        Approval::Approved => AgentApproval::Approved,
    }
}

const fn approval_of(status: AgentApproval) -> Approval {
    match status {
        AgentApproval::Pending => Approval::Pending,
        AgentApproval::Approved => Approval::Approved,
    }
}

/// The message an agent's frame holds.
pub fn agent_message(frame: &AgentFrame) -> Result<AgentMessage, WireRefused> {
    match frame {
        AgentFrame::Connect {
            machine_id: agent_id,
            machine_nonce: agent_nonce,
            binding_kind,
            reads,
            ..
        } => Ok(AgentMessage::Connect(Connect {
            agent_id: AgentId::from_uuid(Uuid::try_parse(agent_id).map_err(|_| WireRefused)?),
            agent_nonce: Nonce::from_bytes(decoded(agent_nonce)?),
            binding_kind: BindingKind::from_byte(*binding_kind).ok_or(WireRefused)?,
            reads: reads_of(reads.as_ref()),
        })),
        AgentFrame::Pair {
            pairing_key,
            machine_key: agent_key,
            counter,
            hostname,
            zone: sent_zone,
            pairing_signature,
            machine_signature: agent_signature,
        } => Ok(AgentMessage::Pair(Pair {
            pairing_key: key(pairing_key)?,
            agent_key: key(agent_key)?,
            counter: *counter,
            hostname: Hostname::parse(hostname).map_err(|_| WireRefused)?,
            zone: zone(sent_zone.as_deref())?,
            pairing_signature: signature(pairing_signature)?,
            agent_signature: signature(agent_signature)?,
        })),
        AgentFrame::Proof {
            counter,
            machine_key: agent_key,
            machine_proof: agent_proof,
        } => Ok(AgentMessage::Proof(Proof {
            counter: *counter,
            agent_key: key(agent_key)?,
            agent_proof: signature(agent_proof)?,
        })),
        AgentFrame::Signed {
            kind,
            seq,
            payload,
            signature: signed,
        } => Ok(AgentMessage::Signed(AgentEnvelope {
            kind: WireName::parse(kind).map_err(|_| WireRefused)?,
            seq: *seq,
            payload: payload_bytes(payload)?,
            signature: signature(signed)?,
        })),
    }
}

/// The build a hub's `Challenge` frame names: unknown when it isn't shaped
/// like a version, such as one of over 64 bytes, and unnamed when the
/// frame names none (#2031). It is unsigned: shown only once the
/// `Challenge` proved the hub.
pub(super) fn hub_version(frame: &HubFrame) -> HubBuild {
    match frame {
        HubFrame::Challenge {
            hub_version: Some(version),
            ..
        } => HubBuild::of(version),
        _ => HubBuild::Unnamed,
    }
}

/// The message a hub's frame holds.
pub fn hub_message(frame: &HubFrame) -> Result<HubMessage, WireRefused> {
    match frame {
        HubFrame::Challenge {
            hub_nonce,
            hub_key,
            hub_handshakes,
            hub_proof,
            handovers,
            recoveries,
            reads,
            ..
        } => {
            handovers_read(handovers)?;
            Ok(HubMessage::Challenge(Challenge {
                hub_nonce: Nonce::from_bytes(decoded(hub_nonce)?),
                hub_key: key(hub_key)?,
                hub_handshakes: Handshakes::from_bits(*hub_handshakes),
                hub_proof: signature(hub_proof)?,
                recoveries: recoveries_of(recoveries)?,
                reads: reads_of(reads.as_ref()),
            }))
        }
        HubFrame::Paired {
            recovery_key,
            signature: signed,
            hostname,
            status,
        } => Ok(HubMessage::Answer(PairAnswer::Paired(Paired {
            recovery_key: key(recovery_key)?,
            signature: signature(signed)?,
            hostname: match hostname {
                Some(hostname) => Some(Hostname::parse(hostname).map_err(|_| WireRefused)?),
                None => None,
            },
            approval: status.map(approval_of),
        }))),
        HubFrame::Refused {
            code,
            holder,
            signature: signed,
        } => Ok(HubMessage::Answer(PairAnswer::Refused(Refused {
            code: WireName::parse(code).map_err(|_| WireRefused)?,
            holder: match holder {
                Some(holder) => Some(Holder {
                    hostname: Hostname::parse(&holder.hostname).map_err(|_| WireRefused)?,
                    last_seen: EpochSeconds::from_seconds(holder.last_seen),
                }),
                None => None,
            },
            signature: signature(signed)?,
        }))),
        HubFrame::Signed {
            kind,
            seq,
            expires_at,
            payload,
            signature: signed,
        } => Ok(HubMessage::Signed(HubEnvelope {
            kind: WireName::parse(kind).map_err(|_| WireRefused)?,
            seq: *seq,
            expires_at: EpochSeconds::from_seconds(*expires_at),
            payload: payload_bytes(payload)?,
            signature: signature(signed)?,
        })),
    }
}

fn encoded(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The bytes a signed message's payload encodes, strictly, as [`decoded`]
/// reads a field. A payload longer than a frame may be is refused unread.
fn payload_bytes(text: &str) -> Result<Vec<u8>, WireRefused> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(WireRefused);
    }
    URL_SAFE_NO_PAD.decode(text).map_err(|_| WireRefused)
}

const fn range(protocols: Protocols) -> [u64; 2] {
    [protocols.lowest(), protocols.highest()]
}

fn protocols([lowest, highest]: [u64; 2]) -> Result<Protocols, WireRefused> {
    Protocols::new(lowest, highest).ok_or(WireRefused)
}

/// The `N` bytes `text` encodes, strictly: no padding, no other alphabet,
/// no other length, no stray bits. The text is measured before it is
/// decoded, so a long field is refused unread.
fn decoded<const N: usize>(text: &str) -> Result<[u8; N], WireRefused> {
    if text.len() != (N * 4).div_ceil(3) {
        return Err(WireRefused);
    }
    // Room for the largest field and the library's estimate beyond it.
    let mut buffer = [0; SIGNATURE_BYTES + 3];
    match URL_SAFE_NO_PAD.decode_slice(text, &mut buffer) {
        Ok(length) if length == N => buffer
            .get(..N)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(WireRefused),
        _ => Err(WireRefused),
    }
}

fn key(text: &str) -> Result<PublicKey, WireRefused> {
    PublicKey::from_bytes(decoded::<KEY_BYTES>(text)?).map_err(|_| WireRefused)
}

fn signature(text: &str) -> Result<Signature, WireRefused> {
    Signature::from_bytes(decoded::<SIGNATURE_BYTES>(text)?).map_err(|_| WireRefused)
}

/// A machine zone, when one was sent: a name not shaped like one refuses
/// the frame. Whether the hub's zone database knows it is for the hub.
fn zone(name: Option<&str>) -> Result<Option<MachineZone>, WireRefused> {
    name.map(|name| MachineZone::parse(name).map_err(|_| WireRefused))
        .transpose()
}

#[cfg(test)]
mod tests;

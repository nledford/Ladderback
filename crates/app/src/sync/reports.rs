//! What an agent tells its hub (technical design §7.2, §4.2; §16, decision
//! 120, "Signed messages after the handshake"): the reports its outbox
//! records, replayed in order until the hub's signed acknowledgement covers
//! them, its plans when they changed, and the progress of the operation it
//! runs.

use std::sync::Arc;

use api::{ErrorCode, ErrorDto, UiEvent, WarningCode};
use domain::fleet::{
    AgentReport, EpochSeconds, FailureDetail, FailureWords, Happening, MAX_OUTBOX_REPORTS,
    PlansReport, ReportedProgress, SEND_WINDOW, WarningCounts, WireName, check_ack,
};
use domain::maintenance::ReportPlan;
use domain::planning::{AgentConfig, Maintenance};
use domain::{OperationId, SignedDuration, Timestamp, Uuid};

use super::{GRANTS_EVERY, Holding, PLANS_CHECK, PROGRESS_EVERY, SyncFailure, SyncWithHub};
use crate::pairing::{AgentChannel, Connected};
use crate::ports::{Appended, Outbox, StoreError};

/// Puts each report the hub needs into the outbox as the agent's operations
/// make it, an end's with the warnings its operation recorded.
pub struct RecordReports {
    outbox: Arc<dyn Outbox>,
}

impl RecordReports {
    pub fn new(outbox: Arc<dyn Outbox>) -> Self {
        Self { outbox }
    }

    /// The report `event` makes: an operation's start or end, a failure
    /// with the machine's own words for it, an end with the warnings it
    /// counts (decision 187); none for its progress, its warnings or
    /// anything else the hub doesn't need, nor for an event whose ID or
    /// time doesn't read.
    pub fn report_of(event: &UiEvent) -> Option<AgentReport> {
        let (operation, happening, at, warnings) = match event {
            UiEvent::OperationStarted {
                operation,
                started_at,
                ..
            } => (operation, Happening::Started, started_at, &[][..]),
            UiEvent::OperationSucceeded {
                operation,
                finished_at,
                warnings,
            } => (operation, Happening::Succeeded, finished_at, &warnings[..]),
            UiEvent::OperationCanceled {
                operation,
                finished_at,
                warnings,
            } => (operation, Happening::Canceled, finished_at, &warnings[..]),
            UiEvent::OperationFailed {
                operation,
                code,
                args,
                finished_at,
                warnings,
            } => (
                operation,
                Happening::Failed {
                    code: WireName::parse(&api::sync::code_name(*code)).ok()?,
                    words: failure_words(*code, args),
                },
                finished_at,
                &warnings[..],
            ),
            _ => return None,
        };
        Some(AgentReport {
            op_id: OperationId::from_uuid(Uuid::try_parse(operation).ok()?),
            happening,
            at: EpochSeconds::from_timestamp(at.parse::<Timestamp>().ok()?)?,
            warnings: WarningCounts::of(
                warnings
                    .iter()
                    .filter_map(|warning| Some((warning_name(warning.code)?, warning.count))),
            ),
        })
    }

    /// Puts `event`'s report into the outbox, none for an event that makes
    /// none. A full outbox loses no report silently: the start it gives up
    /// for this one, or this one when it refuses it, is logged as a
    /// warning. Neither fails the operation that made the event.
    pub async fn record(&self, event: &UiEvent) -> Result<Option<Appended>, StoreError> {
        let Some(report) = Self::report_of(event) else {
            return Ok(None);
        };
        let report = crate::pairing::fitted(report);
        let appended = self.outbox.append(&report).await?;
        let operation = report.op_id.as_uuid();
        match appended {
            Appended::Kept(_) => {}
            Appended::KeptGivingUp { gave_up, .. } => log::warn!(
                "the outbox holds {MAX_OUTBOX_REPORTS} reports the hub hasn't acknowledged: \
                 it gave up its oldest start, at place {}, to keep a report of operation \
                 {operation}",
                gave_up.get(),
            ),
            Appended::Refused => log::warn!(
                "the outbox holds {MAX_OUTBOX_REPORTS} ends the hub hasn't acknowledged, or \
                 ran out of places: a report of operation {operation} wasn't kept"
            ),
        }
        Ok(Some(appended))
    }
}

/// The machine's own words for a failure of `code`, from its event's
/// arguments: the code's arguments as typed, and the engine's words cut to
/// at most 1 KiB (decision 187). The event carries the masked words, as the
/// operation log holds them.
fn failure_words(code: ErrorCode, args: &[api::MsgArg]) -> FailureWords {
    let error = ErrorDto::from_positional(code, args);
    FailureWords {
        args: (!error.args.is_empty())
            .then(|| serde_json::to_string(&error.args).ok())
            .flatten(),
        detail: error.detail.as_deref().and_then(FailureDetail::cut),
    }
}

/// The wire name of a warning's code: the name it serializes to.
fn warning_name(code: WarningCode) -> Option<WireName> {
    WireName::parse(serde_json::to_value(code).ok()?.as_str()?).ok()
}

impl SyncWithHub {
    /// Tells the hub on `channel`: the machine's leases first, when
    /// `leases` and the sync asks for them; then every report not yet
    /// acknowledged, in order, in windows of at most [`SEND_WINDOW`]
    /// places ahead of the hub's acknowledgements, and once the hub
    /// acknowledged the last of them, the agent's plans when the hub hasn't
    /// acknowledged them as they stand in this session, waiting for that
    /// acknowledgement, and then the latest progress when one is due. The
    /// hub's commands that came meanwhile are answered after each window
    /// and at the end. The refusals the hub's grants carried are told last,
    /// so a slow channel holds up nothing the hub waits for. It returns how
    /// many reports it sent.
    pub(super) async fn tell(
        &self,
        connected: &Connected,
        channel: &mut AgentChannel,
        leases: bool,
    ) -> Result<u64, SyncFailure> {
        let taken = match &self.leases {
            Some(leasing) if leases => self.exchange_leases(leasing, connected, channel).await?,
            _ => None,
        };
        let sent = self.replay(channel).await?;
        if let Some(plans) = self.plans_to_tell().await {
            channel
                .send_plans(&plans)
                .await
                .map_err(SyncFailure::Channel)?;
            channel
                .receive_plans_ack()
                .await
                .map_err(SyncFailure::Channel)?;
            self.told().plans = Some(plans);
        }
        if let Some(progress) = self.progress_to_tell() {
            channel
                .send_progress(&progress)
                .await
                .map_err(SyncFailure::Channel)?;
            let mut told = self.told();
            told.progress = Some(progress);
            told.progress_sent = Some(self.clock.monotonic());
        }
        self.answer_held(channel).await?;
        if let (Some(leasing), Some(config)) = (&self.leases, taken) {
            self.tell_refusals(leasing, &config).await;
        }
        Ok(sent)
    }

    /// Sends every report not yet acknowledged, and returns how many once
    /// the hub acknowledged the last of them; after each window, it answers
    /// the hub's commands that came while it waited.
    async fn replay(&self, channel: &mut AgentChannel) -> Result<u64, SyncFailure> {
        let mut sent = 0;
        // Each window starts after the last place acknowledged, so a session
        // goes through the outbox once even if acknowledging kept nothing.
        let mut after = None;
        loop {
            let mut window = self
                .outbox
                .unacknowledged(after, SEND_WINDOW)
                .await
                .map_err(SyncFailure::Store)?;
            // A window spans places, not reports: the hub tells a report sent
            // again from an older database's by how far behind its last it
            // lies, and the gaps a full outbox leaves would stretch it.
            if let Some(start) = window.first().map(|entry| entry.seq.get()) {
                let span = u64::try_from(SEND_WINDOW).unwrap_or(u64::MAX);
                window.retain(|entry| entry.seq.get().saturating_sub(start) < span);
            }
            let (Some(first), Some(last)) = (window.first(), window.last()) else {
                return Ok(sent);
            };
            let (epoch, through) = (first.epoch, last.seq);
            after = Some(through);
            for entry in &window {
                channel
                    .send_report(entry)
                    .await
                    .map_err(SyncFailure::Channel)?;
                sent += 1;
            }
            loop {
                let ack = channel.receive_ack().await.map_err(SyncFailure::Channel)?;
                check_ack(epoch, Some(through), ack).map_err(SyncFailure::Ack)?;
                self.outbox
                    .acknowledge(ack.epoch, ack.seq)
                    .await
                    .map_err(SyncFailure::Store)?;
                if ack.seq >= through {
                    break;
                }
            }
            self.answer_held(channel).await?;
        }
    }

    /// Warns, once while the daemon runs, of each repository `config` uses
    /// without asking to maintain it that `plan` leaves out of the report:
    /// the hub doesn't know this machine uses it, as the note on its row on
    /// the Repositories page says too (#2046, #2211).
    pub(super) fn warn_of_left_out_uses(&self, config: &AgentConfig, plan: &ReportPlan) {
        let mut told = self.told();
        for (alias, entry) in config.repositories() {
            let Some(id) = &entry.id else { continue };
            if entry.maintenance == Maintenance::Local || !plan.leaves_out(id) {
                continue;
            }
            if told.left_out_uses.insert(id.clone()) {
                log::warn!(
                    "the report to the hub leaves out the repository \"{}\", whose entry \
                     asks for maintenance \"{}\": a report names at most {} \
                     repositories, those this machine maintains itself first, so the hub \
                     doesn't know this machine uses it, and refuses another machine's claim \
                     on it only when that machine's own listing finds this one's snapshots",
                    alias.as_str(),
                    entry.maintenance.as_str(),
                    crate::pairing::MAX_REPORTED_REPOSITORIES,
                );
            }
        }
    }

    /// The agent's plans as they stand now, when they differ from those the
    /// hub last acknowledged in this session; none when they don't, or
    /// don't read. A streak of failed reads is logged once.
    pub(super) async fn plans_to_tell(&self) -> Option<PlansReport> {
        let read = self.plans.as_ref()?.read().await;
        let mut told = self.told();
        told.plans_read = Some(self.clock.monotonic());
        match read {
            Ok(plans) => {
                told.plans_unreadable = false;
                (told.plans.as_ref() != Some(&plans)).then_some(plans)
            }
            Err(error) => {
                if !told.plans_unreadable {
                    log::warn!("the plans for the hub couldn't be read: {error:?}");
                }
                told.plans_unreadable = true;
                None
            }
        }
    }

    /// Whether [`PLANS_CHECK`] passed since the agent last read its plans.
    pub(super) fn plans_due(&self) -> bool {
        self.plans.is_some()
            && self
                .told()
                .plans_read
                .is_none_or(|read| self.clock.monotonic().saturating_sub(read) >= PLANS_CHECK)
    }

    /// The latest progress, when it isn't the one last sent in this session
    /// and [`PROGRESS_EVERY`] passed since the last sent in any.
    fn progress_to_tell(&self) -> Option<ReportedProgress> {
        let latest = self.progress.as_ref()?.latest()?;
        let now = self.clock.monotonic();
        let told = self.told();
        let recent = told
            .progress_sent
            .is_some_and(|at| now.saturating_sub(at) < PROGRESS_EVERY);
        (told.progress.as_ref() != Some(&latest) && !recent).then_some(latest)
    }

    /// Whether a session has anything to tell the hub besides reports: a
    /// progress due, or plans that changed once [`PLANS_CHECK`] passed.
    pub(super) async fn live_due(&self) -> bool {
        self.progress_to_tell().is_some()
            || (self.plans_due() && self.plans_to_tell().await.is_some())
    }

    /// Tells the hub what is due on `channel`, if anything: the leases,
    /// when [`GRANTS_EVERY`] passed since `leased_at`, after the listings
    /// they need, which run while the heartbeat at `beat_at` goes on, as
    /// does telling the machine's rules of the claims the hub refused. A
    /// configuration the machine can't read skips the leases, with a
    /// warning, and keeps the connection: it is the machine's trouble, not
    /// the hub's.
    pub(super) async fn tell_due(
        &self,
        connected: &Connected,
        channel: &mut AgentChannel,
        beat_at: &mut SignedDuration,
        leased_at: &mut Option<Timestamp>,
        holding: &mut Holding,
    ) -> Result<(), SyncFailure> {
        let waiting = match self.outbox.unacknowledged(None, 1).await {
            Ok(waiting) => {
                holding.unreadable = false;
                !waiting.is_empty()
            }
            Err(error) => {
                if !holding.unreadable {
                    log::warn!("the outbox couldn't be read: {error:?}");
                }
                holding.unreadable = true;
                false
            }
        };
        let started = self.clock.now();
        // A clock set back counts as time passed, so a lease is still
        // renewed.
        let leases_due =
            leased_at.is_none_or(|at| started.duration_since(at).abs() >= GRANTS_EVERY);
        if leases_due && let Some(leasing) = &self.leases {
            if let Some(listings) = &self.listings {
                self.beating_while(channel, beat_at, holding, listings.list())
                    .await?;
            }
            // A scheduler that stalled while the machine listed renews no
            // lease (decision 196, I1).
            if self.stalled(holding) {
                return Err(SyncFailure::Stalled);
            }
            match self.exchange_leases(leasing, connected, channel).await {
                Ok(taken) => {
                    holding.unconfigured = false;
                    *leased_at = Some(started);
                    // A channel that is slow to answer holds up neither
                    // the heartbeats nor the reports after it (decision
                    // 199's way with `hub.reachable`).
                    if let Some(config) = taken {
                        self.beating_while(
                            channel,
                            beat_at,
                            holding,
                            self.tell_refusals(leasing, &config),
                        )
                        .await?;
                    }
                }
                Err(SyncFailure::Config(error)) => {
                    if !holding.unconfigured {
                        log::warn!("the leases weren't asked for: {error:?}");
                    }
                    holding.unconfigured = true;
                }
                Err(failure) => return Err(failure),
            }
        }
        if !waiting && !self.live_due().await {
            return Ok(());
        }
        self.tell(connected, channel, false).await?;
        Ok(())
    }
}

//! The `OwnershipRegistry` contract (technical design §7.3, I1): each
//! repository's lease decided on the reports the hub keeps, one claim of
//! any that race granted, an agent's report replacing its last and counting
//! for its life only, a release ending the lease, the epochs rising across
//! releases and restarts of the hub, and the start window keeping a
//! repository from a new owner.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use domain::maintenance::{
    ClaimOutcome, ClaimRefused, Heard, HeardHoldAfterLeaving, LEASE_GRACE, LEASE_LIFE, Lease,
    LeaseEpoch, ProvenFloor, REPORT_LIFE, RefusedFor, ReleaseRefused, RepositoryOwnership,
    RepositoryReport, RepositoryReports, START_WINDOW, StartWindow,
};
use domain::planning::Maintenance;
use domain::{AgentId, RepositoryId, SignedDuration, Timestamp, Uuid};

use crate::ports::{ClaimDecision, OwnershipRegistry, ReportKept, StoreError};

/// Opens a registry: a new, empty one, or the one before opened again on
/// the same place.
#[async_trait]
pub trait OwnershipRegistryHarness: Send + Sync {
    /// A registry that holds nothing yet.
    async fn empty(&self) -> Arc<dyn OwnershipRegistry>;
    /// The registry [`empty`](Self::empty) last gave, opened again, as
    /// after a restart of the hub.
    async fn reopened(&self) -> Arc<dyn OwnershipRegistry>;
    /// Removes the machine `agent` from the hub, as a person removing it
    /// on the Machines tab does, in the registry `empty` last gave.
    async fn remove(&self, agent: AgentId);
    /// Makes the machine `agent`, approved in the registry `empty` last
    /// gave, wait for approval again, as a machine that paired and wasn't
    /// approved yet waits.
    async fn pend(&self, agent: AgentId);
}

pub async fn run(harness: &dyn OwnershipRegistryHarness) {
    a_repository_nobody_reported_has_no_owner(harness).await;
    the_first_claim_is_granted_and_kept(harness).await;
    i1_the_second_claim_is_refused(harness).await;
    i1_of_claims_that_race_one_is_granted(harness).await;
    a_report_decides_every_repository_it_names(harness).await;
    another_agents_report_stops_the_renewal(harness).await;
    a_report_replaces_the_agents_last(harness).await;
    a_renewal_is_kept(harness).await;
    a_holder_that_proves_nothing_isnt_renewed(harness).await;
    a_report_stops_counting_after_its_life(harness).await;
    a_report_of_another_agents_snapshots_is_refused(harness).await;
    a_release_ends_the_lease_and_epochs_keep_rising(harness).await;
    leases_and_reports_outlive_the_hub(harness).await;
    the_reported_uses_are_each_agents_last_report(harness).await;
    the_removed_machines(harness).await;
    the_start_window_grants_no_new_owner(harness).await;
    a_floor_above_the_counter_starts_recovery_mode(harness).await;
    a_floor_at_the_counter_changes_nothing(harness).await;
    ending_recovery_mode_raises_the_counter_to_the_floor(harness).await;
    i1_a_hub_on_another_machine_grants_and_renews_nothing(harness).await;
    a_hub_on_another_machine_keeps_no_floor_it_hears(harness).await;
    the_hubs_own_claims(harness).await;
    the_refusals_kept(harness).await;
    the_holds_after_leaving(harness).await;
}

/// What becomes of a removed machine's reports.
async fn the_removed_machines(harness: &dyn OwnershipRegistryHarness) {
    a_removed_machines_report_is_forgotten(harness).await;
    a_report_from_a_machine_removed_since_is_machine_gone(harness).await;
}

/// The refusals the machines' last reports were given, and whether the
/// hub told them (decision 210).
async fn the_refusals_kept(harness: &dyn OwnershipRegistryHarness) {
    a_refusal_is_kept_untold_naming_its_holder(harness).await;
    a_told_refusal_stays_told_while_its_claim_stays_refused(harness).await;
    a_claim_refused_anew_is_untold(harness).await;
    a_refusal_refused_again_for_another_reason_says_the_new_one_and_stays_told(harness).await;
    a_refusal_entered_anew_isnt_marked_told_by_the_mark_of_the_one_before(harness).await;
    a_refusal_stays_as_it_was_while_the_hub_puts_the_claim_off(harness).await;
    a_removed_machines_refusals_are_forgotten(harness).await;
}

/// The hub's own claims, beside machines' (decision 207).
async fn the_hubs_own_claims(harness: &dyn OwnershipRegistryHarness) {
    i1_the_hubs_own_claim_is_refused_while_a_machine_holds_the_repository(harness).await;
    i1_the_hubs_own_lease_refuses_a_machines_claim(harness).await;
    i1_of_the_hubs_own_claim_and_machines_that_race_one_is_granted(harness).await;
    the_hubs_own_claim_waits_for_the_start_window(harness).await;
    the_hubs_own_claim_waits_only_for_the_repositorys_reporters(harness).await;
    i1_a_removed_machine_is_waited_for_until_the_window_passes(harness).await;
    i1_a_hub_in_recovery_mode_claims_nothing_for_itself(harness).await;
    i1_a_floor_at_the_counter_whose_lease_the_hub_holds_starts_recovery_mode(harness).await;
    i1_ending_recovery_gives_the_epoch_the_hub_took_back_to_its_holder(harness).await;
    i1_ending_recovery_gives_the_epoch_two_machines_hold_to_the_one_that_proved_it(harness).await;
}

/// The value of `result`, after a failed assertion if it is an error.
fn ok<T, E: fmt::Debug>(result: Result<T, E>, what: &str) -> Option<T> {
    let error = result.as_ref().err();
    assert!(error.is_none(), "{what}: {error:?}");
    result.ok()
}

/// What a report `result` decided, after a failed assertion if it
/// errs or wasn't stored.
fn stored(result: Result<ReportKept, StoreError>, what: &str) -> Option<Vec<ClaimDecision>> {
    let kept = ok(result, what)?;
    assert!(
        !matches!(kept, ReportKept::MachineGone),
        "{what}: the machine was taken as gone"
    );
    match kept {
        ReportKept::Stored(_, decided) => Some(decided),
        ReportKept::MachineGone => None,
    }
}

fn agent(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

/// The machines the suite reports as. A harness whose registry keeps the
/// reports of registered machines only registers these in `empty`.
pub fn machines() -> impl Iterator<Item = AgentId> {
    (1..=8).map(agent)
}

fn repository(digit: char) -> Option<RepositoryId> {
    ok(
        RepositoryId::parse(&digit.to_string().repeat(64)),
        "a repository ID",
    )
}

/// A whole second, so a store that keeps milliseconds keeps it exactly.
fn at(seconds: i64) -> Option<Timestamp> {
    ok(
        Timestamp::from_second(1_800_000_000 + seconds),
        "a test time",
    )
}

fn after(time: Timestamp, by: SignedDuration) -> Option<Timestamp> {
    ok(time.checked_add(by), "a later time")
}

fn entry(digit: char, request: Maintenance) -> Option<RepositoryReport> {
    Some(RepositoryReport {
        repository: repository(digit)?,
        request,
        holds_other_agents_snapshots: false,
        floor: None,
    })
}

/// A report of `entries`.
fn reports(entries: &[Option<RepositoryReport>]) -> Option<RepositoryReports> {
    entries
        .iter()
        .cloned()
        .collect::<Option<Vec<_>>>()
        .map(RepositoryReports::new)
}

/// What `registry` decided of `agent`'s report of `entries` at `now`, with
/// the start window holding nothing.
async fn report(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    entries: &[Option<RepositoryReport>],
    now: Option<Timestamp>,
) -> Option<Vec<ClaimDecision>> {
    report_in(
        registry,
        &StartWindow::default(),
        false,
        agent,
        entries,
        now,
    )
    .await
}

/// What `registry` decided of `agent`'s report of `entries` at `now`, in
/// `window`, by a hub on another machine than its data folder's when
/// `elsewhere`. The agent proves each lease the registry holds for it, as
/// a machine that heard every grant does (decision 194).
async fn report_in(
    registry: &dyn OwnershipRegistry,
    window: &StartWindow,
    elsewhere: bool,
    agent: AgentId,
    entries: &[Option<RepositoryReport>],
    now: Option<Timestamp>,
) -> Option<Vec<ClaimDecision>> {
    let (Some(reports), Some(now)) = (reports(entries), now) else {
        return None;
    };
    let mut proven = Vec::new();
    for entry in reports.entries() {
        let kept = ok(registry.ownership(&entry.repository).await, "an ownership")?;
        if let Some(lease) = kept.lease.filter(|lease| lease.holder == agent) {
            proven.push(ProvenFloor {
                repository: entry.repository.clone(),
                holder: agent,
                epoch: lease.epoch,
                expires_at: lease.expires_at,
                held: true,
                outranked: false,
            });
        }
    }
    stored(
        registry
            .report(agent, &reports, &proven, now, window, elsewhere)
            .await,
        "a report",
    )
}

/// The one outcome of `agent`'s claim of the repository `digit` at `now`.
async fn claim(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    digit: char,
    now: Option<Timestamp>,
) -> Option<ClaimOutcome> {
    let decided = report(registry, agent, &[entry(digit, Maintenance::Local)], now).await?;
    assert_eq!(decided.len(), 1, "one repository reported: {decided:?}");
    decided.into_iter().next().map(|decision| decision.outcome)
}

async fn ownership(registry: &dyn OwnershipRegistry, digit: char) -> Option<RepositoryOwnership> {
    ok(
        registry.ownership(&repository(digit)?).await,
        "an ownership",
    )
}

fn epoch(number: u64) -> Option<LeaseEpoch> {
    LeaseEpoch::new(number)
}

/// `holder`'s lease at `number`, expiring [`LEASE_LIFE`] after `from`.
fn lease(holder: AgentId, number: u64, from: Option<Timestamp>) -> Option<Lease> {
    Some(Lease {
        holder,
        epoch: epoch(number)?,
        expires_at: after(from?, LEASE_LIFE)?,
    })
}

async fn a_repository_nobody_reported_has_no_owner(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let Some(id) = repository('a') else { return };
    assert_eq!(
        ownership(registry.as_ref(), 'a').await,
        Some(RepositoryOwnership::new(id))
    );
}

async fn the_first_claim_is_granted_and_kept(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let granted = lease(agent(1), 1, at(0));
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', at(0)).await,
        granted.map(ClaimOutcome::Granted)
    );
    let kept = ownership(registry.as_ref(), 'a').await;
    assert_eq!(kept.as_ref().and_then(|kept| kept.lease), granted);
    assert_eq!(kept.and_then(|kept| kept.last_epoch), epoch(1));
}

/// I1's test (technical design §0): two agents request `local` for one
/// repository, and the second is rejected.
async fn i1_the_second_claim_is_refused(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(1)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1))))
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        lease(agent(1), 1, at(0))
    );
}

/// Agents that claim one repository at once: one is granted, and every
/// other is refused because that one holds it.
async fn i1_of_claims_that_race_one_is_granted(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let claims = (1..=8).map(|n| {
        let registry = Arc::clone(&registry);
        async move { (n, claim(registry.as_ref(), agent(n), 'a', at(0)).await) }
    });
    let outcomes = futures::future::join_all(claims).await;
    let granted: Vec<u128> = outcomes
        .iter()
        .filter(|(_, outcome)| matches!(outcome, Some(ClaimOutcome::Granted(_))))
        .map(|(n, _)| *n)
        .collect();
    assert_eq!(granted.len(), 1, "exactly one claim granted: {outcomes:?}");
    let Some(winner) = granted.first().copied().map(agent) else {
        return;
    };
    for (n, outcome) in &outcomes {
        if agent(*n) != winner {
            assert_eq!(
                *outcome,
                Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(winner))),
                "agent {n}"
            );
        }
    }
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        lease(winner, 1, at(0))
    );
}

async fn a_report_decides_every_repository_it_names(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let decided = report(
        registry.as_ref(),
        agent(1),
        &[
            entry('b', Maintenance::Hub),
            entry('a', Maintenance::Local),
            entry('c', Maintenance::None),
        ],
        at(0),
    )
    .await;
    let expected = (|| {
        Some(vec![
            ClaimDecision {
                repository: repository('a')?,
                outcome: ClaimOutcome::Granted(lease(agent(1), 1, at(0))?),
            },
            ClaimDecision {
                repository: repository('b')?,
                outcome: ClaimOutcome::NoClaim,
            },
            ClaimDecision {
                repository: repository('c')?,
                outcome: ClaimOutcome::NoClaim,
            },
        ])
    })();
    assert_eq!(decided, expected);
}

/// The holder's lease isn't renewed once another agent reports the
/// repository, whatever that agent asks for.
async fn another_agents_report_stops_the_renewal(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(10),
    )
    .await;
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', at(20)).await,
        lease(agent(1), 1, at(0)).map(ClaimOutcome::Unrenewed)
    );
}

async fn a_report_replaces_the_agents_last(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(10),
    )
    .await;
    report(registry.as_ref(), agent(2), &[], at(20)).await;
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', at(30)).await,
        lease(agent(1), 1, at(30)).map(ClaimOutcome::Renewed)
    );
}

async fn a_renewal_is_kept(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(1), 'a', at(100)).await;
    let renewed = lease(agent(1), 1, at(100));
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        renewed
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ownership(reopened.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        renewed,
        "the renewal outlives the hub"
    );
    let first_lease_ends = at(0)
        .and_then(|start| after(start, LEASE_LIFE))
        .and_then(|expiry| after(expiry, LEASE_GRACE));
    assert_eq!(
        claim(reopened.as_ref(), agent(2), 'a', first_lease_ends).await,
        Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1)))),
        "the renewed lease still binds once the first would have ended"
    );
}

/// A holder whose report proves no lease it holds isn't renewed, and its
/// lease is kept as it was (I1, decision 194).
async fn a_holder_that_proves_nothing_isnt_renewed(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    let (Some(reports), Some(now)) = (reports(&[entry('a', Maintenance::Local)]), at(100)) else {
        return;
    };
    let decided = stored(
        registry
            .report(agent(1), &reports, &[], now, &StartWindow::default(), false)
            .await,
        "a report",
    );
    assert_eq!(
        decided
            .unwrap_or_default()
            .into_iter()
            .map(|decision| decision.outcome)
            .collect::<Vec<_>>(),
        vec![ClaimOutcome::Refused(ClaimRefused::Unproven)]
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ownership(reopened.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        lease(agent(1), 1, at(0)),
        "the lease runs out as it was"
    );
}

async fn a_report_stops_counting_after_its_life(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    let Some(late) = at(0).and_then(|start| after(start, REPORT_LIFE)) else {
        return;
    };
    let Some(just_before) = after(late, SignedDuration::from_millis(-1)) else {
        return;
    };
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', Some(just_before)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Shared))
    );
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', Some(late)).await,
        lease(agent(1), 1, Some(late)).map(ClaimOutcome::Granted)
    );
}

async fn a_report_of_another_agents_snapshots_is_refused(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let tagged = entry('a', Maintenance::Local).map(|entry| RepositoryReport {
        holds_other_agents_snapshots: true,
        ..entry
    });
    let decided = report(registry.as_ref(), agent(1), &[tagged], at(0)).await;
    assert_eq!(
        decided.map(|decided| decided.into_iter().map(|d| d.outcome).collect::<Vec<_>>()),
        Some(vec![ClaimOutcome::Refused(ClaimRefused::Shared)])
    );
}

async fn a_release_ends_the_lease_and_epochs_keep_rising(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let (Some(id), Some(first)) = (repository('a'), epoch(1)) else {
        return;
    };
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    assert_eq!(
        ok(registry.release(agent(2), &id, first).await, "a release"),
        Some(Err(ReleaseRefused))
    );
    report(registry.as_ref(), agent(1), &[], at(10)).await;
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(20)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1))))
    );
    assert_eq!(
        ok(registry.release(agent(1), &id, first).await, "a release"),
        Some(Ok(()))
    );
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(30)).await,
        lease(agent(2), 2, at(30)).map(ClaimOutcome::Granted)
    );
}

async fn leases_and_reports_outlive_the_hub(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('b', Maintenance::Hub)],
        at(10),
    )
    .await;
    let (Some(id), Some(first)) = (repository('a'), epoch(1)) else {
        return;
    };
    report(registry.as_ref(), agent(1), &[], at(10)).await;
    ok(registry.release(agent(1), &id, first).await, "a release");
    let kept = ownership(registry.as_ref(), 'a').await;

    let reopened = harness.reopened().await;
    assert_eq!(ownership(reopened.as_ref(), 'a').await, kept);
    assert_eq!(
        claim(reopened.as_ref(), agent(3), 'a', at(20)).await,
        lease(agent(3), 2, at(20)).map(ClaimOutcome::Granted),
        "the epochs given before the restart stay given"
    );
    assert_eq!(
        claim(reopened.as_ref(), agent(3), 'b', at(30)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Shared)),
        "the reports taken before the restart still count"
    );
}

/// The sorted uses `registry` lists.
async fn uses(registry: &dyn OwnershipRegistry) -> Option<Vec<(AgentId, RepositoryId)>> {
    let mut uses = ok(registry.reported_uses().await, "the reported uses")?;
    uses.sort();
    Some(uses)
}

async fn the_reported_uses_are_each_agents_last_report(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    assert_eq!(uses(registry.as_ref()).await, Some(Vec::new()));
    let (Some(a), Some(b)) = (repository('a'), repository('b')) else {
        return;
    };
    let both = [
        entry('a', Maintenance::Local),
        entry('b', Maintenance::None),
    ];
    report(registry.as_ref(), agent(1), &both, at(0)).await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::Hub)],
        at(0),
    )
    .await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('b', Maintenance::Hub)],
        at(10),
    )
    .await;
    let expected = Some(vec![(agent(1), b), (agent(2), a)]);
    assert_eq!(
        uses(registry.as_ref()).await,
        expected,
        "a report replaces the agent's last"
    );
    let later = at(0).and_then(|start| after(start, REPORT_LIFE + REPORT_LIFE));
    report(registry.as_ref(), agent(3), &[], later).await;
    let reopened = harness.reopened().await;
    assert_eq!(
        uses(reopened.as_ref()).await,
        expected,
        "a report that no longer counts is still listed, and outlives the hub"
    );
}

/// A removed machine's last report is forgotten: it is no longer listed
/// and no longer makes another machine's claim shared, though the machine
/// stays a reporter of what it reported (decision 207).
async fn a_removed_machines_report_is_forgotten(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let Some(a) = repository('a') else {
        return;
    };
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    harness.remove(agent(1)).await;
    assert_eq!(
        uses(registry.as_ref()).await,
        Some(vec![(agent(2), a.clone())]),
        "the removed machine's report isn't listed"
    );
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(10)).await,
        lease(agent(2), 1, at(10)).map(ClaimOutcome::Granted),
        "the removed machine's report doesn't make the claim shared"
    );
    assert_eq!(
        ok(registry.reporters(&a).await, "the reporters"),
        Some([agent(1), agent(2)].into_iter().collect()),
        "the removed machine stays a reporter"
    );
}

async fn the_start_window_grants_no_new_owner(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let (Some(a), Some(b)) = (repository('a'), repository('b')) else {
        return;
    };
    let window = StartWindow::new([(agent(9), a), (agent(9), b)], []);
    let claim_in = |agent, digit, now| {
        let registry = registry.clone();
        let window = window.clone();
        async move {
            let decided = report_in(
                registry.as_ref(),
                &window,
                false,
                agent,
                &[entry(digit, Maintenance::Local)],
                now,
            )
            .await?;
            decided.into_iter().next().map(|decision| decision.outcome)
        }
    };
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    assert_eq!(
        claim_in(agent(1), 'a', at(10)).await,
        lease(agent(1), 1, at(10)).map(ClaimOutcome::Renewed),
        "the holder is renewed"
    );
    let lapsed = at(0).and_then(|start| after(start, LEASE_LIFE + LEASE_LIFE));
    assert_eq!(
        claim_in(agent(2), 'a', lapsed).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Starting)),
        "a lease that ran out moves to nobody"
    );
    assert_eq!(
        claim_in(agent(2), 'b', at(0)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Starting)),
        "a repository nobody holds is granted to nobody"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
}

/// `holder`'s proven floor on the repository `digit` at `number`, its entry
/// running out a lease life after `at(0)`.
fn proven(holder: AgentId, digit: char, number: u64, held: bool) -> Option<ProvenFloor> {
    Some(ProvenFloor {
        repository: repository(digit)?,
        holder,
        epoch: epoch(number)?,
        expires_at: after(at(0)?, LEASE_LIFE)?,
        held,
        outranked: false,
    })
}

/// What `registry` decided of `agent`'s report of `entries` with the
/// floors `floors` proved, at `now`.
async fn report_proving(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    entries: &[Option<RepositoryReport>],
    floors: &[Option<ProvenFloor>],
    now: Option<Timestamp>,
) -> Option<Vec<ClaimDecision>> {
    let (Some(reports), Some(floors), Some(now)) = (
        reports(entries),
        floors.iter().cloned().collect::<Option<Vec<_>>>(),
        now,
    ) else {
        return None;
    };
    stored(
        registry
            .report(
                agent,
                &reports,
                &floors,
                now,
                &StartWindow::default(),
                false,
            )
            .await,
        "a report",
    )
}

async fn floors(registry: &dyn OwnershipRegistry) -> Option<Vec<ProvenFloor>> {
    ok(registry.recovery().await, "the recovery")
        .map(|recovery| recovery.floors().cloned().collect())
}

/// A machine removed since the hub read it as approved is answered as
/// gone, never as a stored report: nothing it names is decided, and the
/// floor it proved isn't kept, whatever it names, an empty report
/// included (#1710).
async fn a_report_from_a_machine_removed_since_is_machine_gone(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    harness.remove(agent(1)).await;
    for entries in [vec![entry('a', Maintenance::Local)], vec![]] {
        let (Some(reports), Some(floor), Some(now)) =
            (reports(&entries), proven(agent(1), 'a', 3, true), at(10))
        else {
            return;
        };
        let kept = ok(
            registry
                .report(
                    agent(1),
                    &reports,
                    &[floor],
                    now,
                    &StartWindow::default(),
                    false,
                )
                .await,
            "a report",
        );
        assert_eq!(
            kept,
            Some(ReportKept::MachineGone),
            "a report naming {} repositories",
            entries.len()
        );
    }
    assert_eq!(
        floors(registry.as_ref()).await,
        Some(vec![]),
        "the removed machine's floor isn't kept"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        lease(agent(1), 1, at(0)),
        "its lease is kept as it was"
    );
}

async fn a_floor_above_the_counter_starts_recovery_mode(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let decided = report_proving(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::Local)],
        &[proven(agent(1), 'a', 3, true)],
        at(10),
    )
    .await;
    let outcomes: Option<Vec<_>> = decided.map(|d| d.into_iter().map(|d| d.outcome).collect());
    assert_eq!(
        outcomes,
        Some(vec![ClaimOutcome::Refused(ClaimRefused::Recovering)]),
        "the report that proved it is refused too"
    );
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'b', at(20)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Recovering)),
        "nobody is granted anything"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        floors(reopened.as_ref()).await,
        proven(agent(1), 'a', 3, true).map(|floor| vec![floor]),
        "recovery mode outlives the hub"
    );
}

async fn a_floor_at_the_counter_changes_nothing(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    let decided = report_proving(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::Local)],
        &[proven(agent(1), 'a', 1, true)],
        at(10),
    )
    .await;
    assert_eq!(
        decided
            .and_then(|d| d.into_iter().next())
            .map(|d| d.outcome),
        lease(agent(1), 1, at(10)).map(ClaimOutcome::Renewed)
    );
    assert_eq!(floors(registry.as_ref()).await, Some(vec![]));
}

async fn ending_recovery_mode_raises_the_counter_to_the_floor(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(2), 'b', at(0)).await;
    report_proving(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::Local), entry('b', Maintenance::Hub)],
        &[
            proven(agent(1), 'a', 3, true),
            proven(agent(1), 'b', 4, false),
        ],
        at(10),
    )
    .await;
    assert_eq!(
        ok(registry.end_recovery().await, "the end of recovery mode"),
        Some(true)
    );
    assert_eq!(floors(registry.as_ref()).await, Some(vec![]));
    let held = ownership(registry.as_ref(), 'a').await;
    assert_eq!(held.as_ref().and_then(|o| o.last_epoch), epoch(3));
    assert_eq!(
        held.and_then(|o| o.lease),
        lease(agent(1), 3, at(0)),
        "the held lease is the hub's again"
    );
    let released = ownership(registry.as_ref(), 'b').await;
    assert_eq!(released.as_ref().and_then(|o| o.last_epoch), epoch(4));
    assert_eq!(
        released.and_then(|o| o.lease),
        None,
        "the lease below the floor is dropped"
    );
    // The machine that proved the floor stops using the repository, so it
    // no longer counts as shared.
    report_proving(registry.as_ref(), agent(1), &[], &[], at(15)).await;
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'b', at(20)).await,
        lease(agent(2), 5, at(20)).map(ClaimOutcome::Granted),
        "the next epoch lies above the floor"
    );
    assert_eq!(
        ok(registry.end_recovery().await, "a second end"),
        Some(false)
    );
}

/// I1: a hub that started on another machine than its data folder's
/// (decision 137) grants and renews no lease, whatever its floors, and
/// keeps no floor for it; its next start on its own machine grants again.
async fn i1_a_hub_on_another_machine_grants_and_renews_nothing(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    let elsewhere = |agent, digit, now| {
        let registry = registry.clone();
        async move {
            let decided = report_in(
                registry.as_ref(),
                &StartWindow::default(),
                true,
                agent,
                &[entry(digit, Maintenance::Local)],
                now,
            )
            .await?;
            decided.into_iter().next().map(|decision| decision.outcome)
        }
    };
    assert_eq!(
        elsewhere(agent(1), 'a', at(10)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Recovering)),
        "the holder isn't renewed"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|o| o.lease),
        lease(agent(1), 1, at(0)),
        "the lease runs out as granted"
    );
    assert_eq!(
        elsewhere(agent(2), 'b', at(10)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Recovering)),
        "nobody is granted anything"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    assert_eq!(floors(registry.as_ref()).await, Some(vec![]));
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'b', at(20)).await,
        lease(agent(2), 1, at(20)).map(ClaimOutcome::Granted),
        "on its own machine the hub grants again"
    );
}

/// A hub on another machine than its data folder's keeps no floor it
/// hears, even one above its counter, which would otherwise start recovery
/// mode: once `hub-recover` ends recovery mode there and the hub starts on
/// its own machine, no stale floor keeps it in recovery mode (decision
/// 137).
async fn a_hub_on_another_machine_keeps_no_floor_it_hears(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let (Some(reports), Some(floor), Some(now)) = (
        reports(&[entry('a', Maintenance::Local)]),
        proven(agent(1), 'a', 3, true),
        at(10),
    ) else {
        return;
    };
    let decided = stored(
        registry
            .report(
                agent(1),
                &reports,
                &[floor],
                now,
                &StartWindow::default(),
                true,
            )
            .await,
        "a report",
    );
    assert_eq!(
        decided.map(|d| d.into_iter().map(|d| d.outcome).collect::<Vec<_>>()),
        Some(vec![ClaimOutcome::Refused(ClaimRefused::Recovering)])
    );
    assert_eq!(
        floors(registry.as_ref()).await,
        Some(vec![]),
        "the floor above the counter isn't kept"
    );
    let reopened = harness.reopened().await;
    assert_eq!(floors(reopened.as_ref()).await, Some(vec![]));
    assert_eq!(
        claim(reopened.as_ref(), agent(2), 'b', at(20)).await,
        lease(agent(2), 1, at(20)).map(ClaimOutcome::Granted),
        "on its own machine the hub isn't in recovery mode"
    );
}

/// The hub's own machine ID, which no machine of the suite has.
fn the_hub() -> AgentId {
    agent(100)
}

/// What `registry` decided of the hub's own claim on the repository
/// `digit` at `now`, in `window`, by a hub on another machine than its
/// data folder's when `elsewhere`.
async fn claim_own_in(
    registry: &dyn OwnershipRegistry,
    window: &StartWindow,
    elsewhere: bool,
    digit: char,
    now: Option<Timestamp>,
) -> Option<Result<Lease, ClaimRefused>> {
    let (Some(repository), Some(now)) = (repository(digit), now) else {
        return None;
    };
    ok(
        registry
            .claim_own(the_hub(), &repository, now, window, elsewhere)
            .await,
        "the hub's own claim",
    )
}

/// The hub's own claim on the repository `digit` at `now`, its start
/// window holding nothing.
async fn claim_own(
    registry: &dyn OwnershipRegistry,
    digit: char,
    now: Option<Timestamp>,
) -> Option<Result<Lease, ClaimRefused>> {
    claim_own_in(registry, &StartWindow::default(), false, digit, now).await
}

/// While a machine's lease binds, the hub's own claim is refused, naming
/// the holder, and changes nothing; once the machine releases it, the hub
/// is granted the next epoch, and keeps it (I1, #2027).
async fn i1_the_hubs_own_claim_is_refused_while_a_machine_holds_the_repository(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        Some(Err(ClaimRefused::HeldByAnother(agent(1))))
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        lease(agent(1), 1, at(0)),
        "the machine's lease is as it was"
    );
    let Some(a) = repository('a') else { return };
    let Some(first) = epoch(1) else { return };
    ok(registry.release(agent(1), &a, first).await, "the release");
    let granted = lease(the_hub(), 2, at(20));
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(20)).await,
        granted.map(Ok)
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ownership(reopened.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        granted,
        "the hub's lease outlives the hub"
    );
}

/// The hub's own lease is a lease like any: a machine's claim is refused
/// while it binds, an hour past its expiry included, and granted the next
/// epoch after that (I1).
async fn i1_the_hubs_own_lease_refuses_a_machines_claim(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(0)).await,
        lease(the_hub(), 1, at(0)).map(Ok)
    );
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', at(10)).await,
        Some(ClaimOutcome::Refused(
            ClaimRefused::HeldByAnother(the_hub())
        ))
    );
    let lapsed = at(0)
        .and_then(|start| after(start, LEASE_LIFE))
        .and_then(|end| after(end, LEASE_GRACE));
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', lapsed).await,
        lease(agent(1), 2, lapsed).map(ClaimOutcome::Granted)
    );
}

/// The hub's own claim and machines' claims that race on one repository:
/// exactly one is granted, and every other sees its lease.
async fn i1_of_the_hubs_own_claim_and_machines_that_race_one_is_granted(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let machines = (1..=4).map(|n| {
        let registry = Arc::clone(&registry);
        async move {
            match claim(registry.as_ref(), agent(n), 'a', at(0)).await {
                Some(ClaimOutcome::Granted(lease)) => Some(Ok(lease)),
                Some(ClaimOutcome::Refused(why)) => Some(Err(why)),
                _ => None,
            }
        }
    });
    let hub = claim_own(registry.as_ref(), 'a', at(0));
    let (hub, machines) = futures::join!(hub, futures::future::join_all(machines));
    let outcomes: Vec<_> = machines.into_iter().chain([hub]).collect();
    let granted: Vec<Lease> = outcomes
        .iter()
        .filter_map(|&outcome| outcome.and_then(Result::ok))
        .collect();
    assert_eq!(granted.len(), 1, "exactly one claim granted: {outcomes:?}");
    let Some(winner) = granted.first().copied() else {
        return;
    };
    for outcome in &outcomes {
        if outcome != &Some(Ok(winner)) {
            assert_eq!(
                *outcome,
                Some(Err(ClaimRefused::HeldByAnother(winner.holder)))
            );
        }
    }
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        Some(winner)
    );
}

/// After the hub's start, its own claim on a repository no lease binds,
/// which a machine that hasn't reported since did report, waits for the
/// start window and gives no epoch; a lease of its own is renewed there.
async fn the_hubs_own_claim_waits_for_the_start_window(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None), entry('b', Maintenance::None)],
        at(0),
    )
    .await;
    let (Some(a), Some(b)) = (repository('a'), repository('b')) else {
        return;
    };
    let window = StartWindow::new([(agent(1), a), (agent(1), b)], []);
    assert_eq!(
        claim_own_in(registry.as_ref(), &window, false, 'b', at(0)).await,
        Some(Err(ClaimRefused::Starting))
    );
    assert_eq!(
        ownership(registry.as_ref(), 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    claim_own(registry.as_ref(), 'a', at(0)).await;
    assert_eq!(
        claim_own_in(registry.as_ref(), &window, false, 'a', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok),
        "the hub's own lease is renewed"
    );
}

/// After a restore, the hub's own first claim takes the epoch a machine
/// still holds; that machine's floor at the same epoch then proves the
/// counter was rewound, and recovery mode starts, refusing the hub's own
/// claims too (I1, #2027).
async fn i1_a_floor_at_the_counter_whose_lease_the_hub_holds_starts_recovery_mode(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(0))
            .await
            .and_then(Result::ok)
            .map(|lease| (lease.holder, lease.epoch.get())),
        Some((the_hub(), 1))
    );
    report_proving(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::Local)],
        &[proven(agent(1), 'a', 1, true)],
        at(10),
    )
    .await;
    assert_eq!(
        floors(registry.as_ref()).await,
        proven(agent(1), 'a', 1, true).map(|floor| vec![floor])
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(20)).await,
        Some(Err(ClaimRefused::Recovering))
    );
}

/// The one outcome of `agent`'s report of the repository `digit`, asking
/// for `local`, with `floors` proved, at `now`.
async fn outcome_proving(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    digit: char,
    floors: &[Option<ProvenFloor>],
    now: Option<Timestamp>,
) -> Option<ClaimOutcome> {
    report_proving(
        registry,
        agent,
        &[entry(digit, Maintenance::Local)],
        floors,
        now,
    )
    .await?
    .into_iter()
    .next()
    .map(|decision| decision.outcome)
}

/// Confirming the recovery mode a floor at the counter started gives the
/// epoch the hub took for itself back to the machine that still holds it:
/// the hub's next claim is refused, naming it, and the machine's next
/// report renews its lease and starts nothing again (I1, #2027).
async fn i1_ending_recovery_gives_the_epoch_the_hub_took_back_to_its_holder(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim_own(registry.as_ref(), 'a', at(0)).await;
    let held = [proven(agent(1), 'a', 1, true)];
    assert_eq!(
        outcome_proving(registry.as_ref(), agent(1), 'a', &held, at(10)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Recovering))
    );
    assert_eq!(
        ok(registry.end_recovery().await, "the end of recovery mode"),
        Some(true)
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(20)).await,
        Some(Err(ClaimRefused::HeldByAnother(agent(1)))),
        "the epoch is the machine's again"
    );
    assert_eq!(
        outcome_proving(registry.as_ref(), agent(1), 'a', &held, at(30)).await,
        lease(agent(1), 1, at(30)).map(ClaimOutcome::Renewed)
    );
    assert_eq!(
        floors(registry.as_ref()).await,
        Some(vec![]),
        "recovery mode stays off"
    );
}

/// The same with two machines granted one epoch: the one whose floor
/// started recovery mode is given it back, the other's claim is refused,
/// and neither's next report, its holder's held floor or the other's let
/// go, starts recovery mode again (I1, #2027).
async fn i1_ending_recovery_gives_the_epoch_two_machines_hold_to_the_one_that_proved_it(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(2), 'a', at(0)).await;
    let held = [proven(agent(1), 'a', 1, true)];
    report_proving(registry.as_ref(), agent(1), &[], &held, at(10)).await;
    // The other machine hears recovery mode refuse it, as it still holds
    // the epoch; the floor of the machine that proved it first stands.
    assert_eq!(
        outcome_proving(
            registry.as_ref(),
            agent(2),
            'a',
            &[proven(agent(2), 'a', 1, true)],
            at(15),
        )
        .await,
        Some(ClaimOutcome::Refused(ClaimRefused::Recovering))
    );
    assert_eq!(
        ok(registry.end_recovery().await, "the end of recovery mode"),
        Some(true)
    );
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(20)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(1))))
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(20)).await,
        Some(Err(ClaimRefused::HeldByAnother(agent(1))))
    );
    report_proving(
        registry.as_ref(),
        agent(2),
        &[],
        &[proven(agent(2), 'a', 1, false)],
        at(25),
    )
    .await;
    assert_eq!(
        outcome_proving(registry.as_ref(), agent(1), 'a', &held, at(30)).await,
        lease(agent(1), 1, at(30)).map(ClaimOutcome::Renewed)
    );
    assert_eq!(
        floors(registry.as_ref()).await,
        Some(vec![]),
        "recovery mode stays off"
    );
}

/// In recovery mode, or on another machine than its data folder's, the
/// hub claims nothing for itself: a machine may hold a lease it can't see
/// (decision 137).
async fn i1_a_hub_in_recovery_mode_claims_nothing_for_itself(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    assert_eq!(
        claim_own_in(registry.as_ref(), &StartWindow::default(), true, 'a', at(0)).await,
        Some(Err(ClaimRefused::Recovering)),
        "on another machine"
    );
    report_proving(
        registry.as_ref(),
        agent(1),
        &[entry('b', Maintenance::Local)],
        &[proven(agent(1), 'b', 3, true)],
        at(10),
    )
    .await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(20)).await,
        Some(Err(ClaimRefused::Recovering)),
        "in recovery mode"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a').await,
        repository('a').map(RepositoryOwnership::new),
        "no epoch was given"
    );
}

/// After the hub's start, its own claim waits only for the machines whose
/// reports ever named the repository: an approved machine that hasn't
/// reported since doesn't hold a repository it never reported, and still
/// holds one it did (decision 207).
async fn the_hubs_own_claim_waits_only_for_the_repositorys_reporters(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    let Some(a) = repository('a') else { return };
    let window = StartWindow::new([(agent(1), a)], [agent(1)]);
    let restarted = harness.reopened().await;
    assert_eq!(
        claim_own_in(restarted.as_ref(), &window, false, 'b', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok),
        "a repository the offline machine never reported is the hub's at once"
    );
    assert_eq!(
        claim_own_in(restarted.as_ref(), &window, false, 'a', at(10)).await,
        Some(Err(ClaimRefused::Starting)),
        "a repository it reported waits for it"
    );
    assert_eq!(
        ownership(restarted.as_ref(), 'a').await,
        repository('a').map(RepositoryOwnership::new),
        "no epoch was given"
    );
}

/// A machine removed while it was offline is still waited for until the
/// start window passes, as decision 178 keeps it for machines' claims: the
/// grant it may hold is one the hub may have lost. A lease it held still
/// binds until it runs out (I1, decision 207).
async fn i1_a_removed_machine_is_waited_for_until_the_window_passes(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    claim(registry.as_ref(), agent(2), 'b', at(0)).await;
    let (Some(a), Some(b)) = (repository('a'), repository('b')) else {
        return;
    };
    let window = StartWindow::new([(agent(1), a), (agent(2), b)], [agent(1), agent(2)]);
    harness.remove(agent(1)).await;
    harness.remove(agent(2)).await;
    assert_eq!(
        claim_own_in(registry.as_ref(), &window, false, 'a', at(10)).await,
        Some(Err(ClaimRefused::Starting)),
        "a removed machine is still waited for"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a').await,
        repository('a').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    let mut passed = window.clone();
    passed.pass(START_WINDOW);
    assert_eq!(
        claim_own_in(registry.as_ref(), &passed, false, 'a', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok),
        "once the window passes, it isn't waited for"
    );
    assert_eq!(
        claim_own_in(registry.as_ref(), &passed, false, 'b', at(10)).await,
        Some(Err(ClaimRefused::HeldByAnother(agent(2)))),
        "a removed holder's lease still binds"
    );
    let lapsed = at(0)
        .and_then(|start| after(start, LEASE_LIFE))
        .and_then(|end| after(end, LEASE_GRACE));
    assert_eq!(
        claim_own_in(registry.as_ref(), &passed, false, 'b', lapsed).await,
        lease(the_hub(), 2, lapsed).map(Ok),
        "once it stops binding, the hub waits for the removed holder no more"
    );
}

/// A refusal as [`OwnershipRegistry::refusals`] reads it, but its number:
/// the machine, the repository, why, and whether it was told.
type Seen = (AgentId, RepositoryId, RefusedFor, bool);

/// Every refusal `registry` keeps, but their numbers.
async fn refusals(registry: &dyn OwnershipRegistry) -> Option<Vec<Seen>> {
    let kept = ok(registry.refusals().await, "the refusals")?;
    Some(
        kept.into_iter()
            .map(|kept| (kept.machine, kept.repository, kept.refused_for, kept.told))
            .collect(),
    )
}

fn refusal(machine: AgentId, digit: char, refusal: RefusedFor, told: bool) -> Option<Seen> {
    Some((machine, repository(digit)?, refusal, told))
}

/// The number of the refusal `registry` keeps of `machine`'s claim of
/// repository `digit`.
async fn number(registry: &dyn OwnershipRegistry, machine: AgentId, digit: char) -> Option<u64> {
    let repository = repository(digit)?;
    let kept = ok(registry.refusals().await, "the refusals")?;
    let found = kept
        .into_iter()
        .find(|kept| kept.machine == machine && kept.repository == repository);
    assert!(
        found.is_some(),
        "a refusal of {machine:?}'s claim of {digit}"
    );
    found.map(|kept| kept.number)
}

/// Marks the refusals numbered `told` told.
async fn mark_told(registry: &dyn OwnershipRegistry, told: &[Option<u64>]) {
    let Some(told) = told.iter().copied().collect::<Option<Vec<u64>>>() else {
        return;
    };
    ok(registry.refusals_told(&told).await, "refusals marked told");
}

/// Machine 1 holds `a`; machine 2's claim of it is refused, and machine
/// 3's of `b`, which holds another machine's snapshots: both kept untold,
/// under numbers of their own, the first naming its holder. A grant, a
/// claim put off and no claim are no refusal.
async fn a_refusal_is_kept_untold_naming_its_holder(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    let tagged = entry('b', Maintenance::Local).map(|entry| RepositoryReport {
        holds_other_agents_snapshots: true,
        ..entry
    });
    report(registry.as_ref(), agent(3), &[tagged], at(2)).await;
    report(
        registry.as_ref(),
        agent(4),
        &[entry('c', Maintenance::None)],
        at(3),
    )
    .await;
    assert_eq!(
        refusals(registry.as_ref()).await,
        [
            refusal(agent(2), 'a', RefusedFor::HeldBy(agent(1)), false),
            refusal(agent(3), 'b', RefusedFor::Shared, false),
        ]
        .into_iter()
        .collect::<Option<Vec<_>>>()
    );
    assert_ne!(
        number(registry.as_ref(), agent(2), 'a').await,
        number(registry.as_ref(), agent(3), 'b').await
    );
}

/// A refusal marked told stays told, under its number, at the next report
/// that refuses the claim again, and after a restart of the hub.
async fn a_told_refusal_stays_told_while_its_claim_stays_refused(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    let first = number(registry.as_ref(), agent(2), 'a').await;
    mark_told(registry.as_ref(), &[first]).await;
    claim(registry.as_ref(), agent(2), 'a', at(2)).await;
    let told = refusal(agent(2), 'a', RefusedFor::HeldBy(agent(1)), true).map(|kept| vec![kept]);
    assert_eq!(refusals(registry.as_ref()).await, told);
    assert_eq!(number(registry.as_ref(), agent(2), 'a').await, first);
    let reopened = harness.reopened().await;
    assert_eq!(refusals(reopened.as_ref()).await, told, "after a restart");
}

/// A claim that stops being refused, by a report asking for no lease,
/// keeps no refusal, and refused again it is untold.
async fn a_claim_refused_anew_is_untold(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    let first = number(registry.as_ref(), agent(2), 'a').await;
    mark_told(registry.as_ref(), &[first]).await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(2),
    )
    .await;
    assert_eq!(refusals(registry.as_ref()).await, Some(Vec::new()));
    claim(registry.as_ref(), agent(2), 'a', at(3)).await;
    assert_eq!(
        refusals(registry.as_ref()).await,
        refusal(agent(2), 'a', RefusedFor::HeldBy(agent(1)), false).map(|kept| vec![kept])
    );
}

/// A told refusal whose claim is refused again for another reason, as
/// once its holder has left and another machine uses the repository, says
/// the new reason, and stays told under its number: it never left being
/// refused.
async fn a_refusal_refused_again_for_another_reason_says_the_new_one_and_stays_told(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    let first = number(registry.as_ref(), agent(2), 'a').await;
    mark_told(registry.as_ref(), &[first]).await;
    let (Some(id), Some(held)) = (repository('a'), epoch(1)) else {
        return;
    };
    report(registry.as_ref(), agent(1), &[], at(2)).await;
    ok(registry.release(agent(1), &id, held).await, "a release");
    report(
        registry.as_ref(),
        agent(3),
        &[entry('a', Maintenance::None)],
        at(2),
    )
    .await;
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'a', at(3)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Shared))
    );
    assert_eq!(
        refusals(registry.as_ref()).await,
        refusal(agent(2), 'a', RefusedFor::Shared, true).map(|kept| vec![kept])
    );
    assert_eq!(number(registry.as_ref(), agent(2), 'a').await, first);
}

/// A refusal read, then ended and entered anew before the hub marks it
/// told, as while the hub tells it: the mark of the one read leaves the
/// new one untold, and a mark naming both marks the new one.
async fn a_refusal_entered_anew_isnt_marked_told_by_the_mark_of_the_one_before(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    let read = number(registry.as_ref(), agent(2), 'a').await;
    report(
        registry.as_ref(),
        agent(2),
        &[entry('a', Maintenance::None)],
        at(2),
    )
    .await;
    claim(registry.as_ref(), agent(2), 'a', at(3)).await;
    let untold = refusal(agent(2), 'a', RefusedFor::HeldBy(agent(1)), false).map(|kept| vec![kept]);
    mark_told(registry.as_ref(), &[read]).await;
    assert_eq!(
        refusals(registry.as_ref()).await,
        untold,
        "the refusal entered anew is still to tell"
    );
    let anew = number(registry.as_ref(), agent(2), 'a').await;
    mark_told(registry.as_ref(), &[read, anew]).await;
    assert_eq!(
        refusals(registry.as_ref()).await,
        refusal(agent(2), 'a', RefusedFor::HeldBy(agent(1)), true).map(|kept| vec![kept])
    );
}

/// A claim of a repository another machine uses, refused and told, then
/// put off by the hub's start window and by a hub on another machine: the
/// refusal stays told, under its number, through each and once the claim
/// is refused again.
async fn a_refusal_stays_as_it_was_while_the_hub_puts_the_claim_off(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let Some(a) = repository('a') else {
        return;
    };
    let tagged = entry('a', Maintenance::Local).map(|entry| RepositoryReport {
        holds_other_agents_snapshots: true,
        ..entry
    });
    report(
        registry.as_ref(),
        agent(2),
        std::slice::from_ref(&tagged),
        at(0),
    )
    .await;
    let first = number(registry.as_ref(), agent(2), 'a').await;
    mark_told(registry.as_ref(), &[first]).await;
    let told = refusal(agent(2), 'a', RefusedFor::Shared, true).map(|kept| vec![kept]);
    let starting = StartWindow::new([(agent(9), a)], []);
    for (window, elsewhere, put_off, now) in [
        (&starting, false, ClaimRefused::Starting, at(1)),
        (
            &StartWindow::default(),
            true,
            ClaimRefused::Recovering,
            at(2),
        ),
    ] {
        let decided = report_in(
            registry.as_ref(),
            window,
            elsewhere,
            agent(2),
            std::slice::from_ref(&tagged),
            now,
        )
        .await;
        assert_eq!(
            decided.and_then(|decided| decided.into_iter().next().map(|decision| decision.outcome)),
            Some(ClaimOutcome::Refused(put_off))
        );
        assert_eq!(refusals(registry.as_ref()).await, told, "{put_off:?}");
    }
    report(registry.as_ref(), agent(2), &[tagged], at(3)).await;
    assert_eq!(refusals(registry.as_ref()).await, told, "refused again");
    assert_eq!(number(registry.as_ref(), agent(2), 'a').await, first);
}

/// A machine removed from the hub leaves no refusal behind.
async fn a_removed_machines_refusals_are_forgotten(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    claim(registry.as_ref(), agent(1), 'a', at(0)).await;
    claim(registry.as_ref(), agent(2), 'a', at(1)).await;
    harness.remove(agent(2)).await;
    assert_eq!(refusals(registry.as_ref()).await, Some(Vec::new()));
}

/// The holds after leaving the hub keeps: a machine that left its previous
/// hub keeps the hub from maintaining what it reported until its hold ends,
/// and from maintaining anything until it reports (§7.3, I1; #2078).
async fn the_holds_after_leaving(harness: &dyn OwnershipRegistryHarness) {
    a_hold_heard_again_is_never_shortened(harness).await;
    a_new_hold_awaits_its_machines_report_and_a_later_end_doesnt(harness).await;
    i1_the_hubs_own_claim_is_refused_while_a_reporters_hold_runs(harness).await;
    a_hold_refuses_only_what_its_machine_reported_and_only_until_its_end(harness).await;
    the_hubs_own_claim_names_the_hold_that_ends_last(harness).await;
    the_hold_over_a_repository_is_the_one_the_hubs_own_claim_names(harness).await;
    an_ended_hold_refuses_nothing(harness).await;
    i1_until_a_held_approved_machine_reports_the_hub_claims_nothing(harness).await;
    a_pending_or_removed_machines_unreported_hold_refuses_nothing_else(harness).await;
    a_held_machines_own_claim_is_decided_as_before(harness).await;
    i1_a_removed_machines_hold_still_refuses_what_it_reported(harness).await;
    holds_after_leaving_outlive_the_hub(harness).await;
    i1_a_machines_claim_on_what_a_held_machine_reported_is_refused_for_the_hold(harness).await;
    i1_until_a_held_approved_machine_reports_a_machines_claim_is_put_off(harness).await;
    i1_a_lease_granted_before_the_hold_is_refused_to_its_holder_and_kept_binding(harness).await;
}

/// What hearing `agent`'s hold until `until`, at `now`, did.
async fn hear(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    until: Option<Timestamp>,
    now: Option<Timestamp>,
) -> Option<Heard> {
    let (Some(until), Some(now)) = (until, now) else {
        return None;
    };
    ok(
        registry.hear_hold_after_leaving(agent, until, now).await,
        "a hold heard",
    )
}

/// Every hold `registry` keeps that runs at `now`.
async fn holds(
    registry: &dyn OwnershipRegistry,
    now: Option<Timestamp>,
) -> Option<Vec<HeardHoldAfterLeaving>> {
    ok(
        registry.holds_after_leaving(now?).await,
        "the holds after leaving",
    )
}

/// The hold that keeps `claimant` from maintaining the repository `digit`
/// at `now`, read without claiming.
async fn hold_over(
    registry: &dyn OwnershipRegistry,
    claimant: AgentId,
    digit: char,
    now: Option<Timestamp>,
) -> Option<Option<HeardHoldAfterLeaving>> {
    ok(
        registry
            .hold_after_leaving_over(claimant, &repository(digit)?, now?)
            .await,
        "the hold over a repository",
    )
}

fn hold(
    agent_id: AgentId,
    until: Option<Timestamp>,
    awaited: bool,
) -> Option<HeardHoldAfterLeaving> {
    Some(HeardHoldAfterLeaving {
        agent_id,
        until: until?,
        awaited,
    })
}

/// The hub's own claim refused for `machine`'s hold until `until`.
fn held_for(machine: AgentId, until: Option<Timestamp>) -> Option<Result<Lease, ClaimRefused>> {
    Some(Err(ClaimRefused::HeldAfterLeaving {
        machine,
        until: until?,
    }))
}

/// `agent` reports the repositories `digits` without claiming them, and
/// is told its hold until `until` at `now`, and reports them again, as its
/// `Hello` and its first `ReposSnapshot` since do.
async fn held_reporting(
    registry: &dyn OwnershipRegistry,
    agent: AgentId,
    digits: &[char],
    until: Option<Timestamp>,
    now: Option<Timestamp>,
) {
    let entries: Vec<_> = digits
        .iter()
        .map(|digit| entry(*digit, Maintenance::None))
        .collect();
    report(registry, agent, &entries, now).await;
    assert_eq!(hear(registry, agent, until, now).await, Some(Heard::New));
    report(registry, agent, &entries, now).await;
}

/// A hold is new the first time, and again once it has run; heard again,
/// the later end wins and an earlier one changes nothing.
async fn a_hold_heard_again_is_never_shortened(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    assert_eq!(
        hear(registry, agent(1), at(100), at(0)).await,
        Some(Heard::New)
    );
    assert_eq!(
        hear(registry, agent(1), at(100), at(1)).await,
        Some(Heard::Unchanged)
    );
    assert_eq!(
        hear(registry, agent(1), at(50), at(2)).await,
        Some(Heard::Unchanged),
        "an earlier end changes nothing"
    );
    assert_eq!(
        holds(registry, at(3)).await,
        hold(agent(1), at(100), true).map(|kept| vec![kept])
    );
    assert_eq!(
        hear(registry, agent(1), at(200), at(4)).await,
        Some(Heard::Extended)
    );
    assert_eq!(
        holds(registry, at(5)).await,
        hold(agent(1), at(200), true).map(|kept| vec![kept])
    );
    assert_eq!(holds(registry, at(200)).await, Some(Vec::new()), "it ran");
    assert_eq!(
        hear(registry, agent(1), at(300), at(200)).await,
        Some(Heard::New),
        "a hold heard once the last ran is new"
    );
}

/// A new hold awaits its machine's report, and a later end doesn't wait for
/// it again; a hold heard once the last ran awaits it again.
async fn a_new_hold_awaits_its_machines_report_and_a_later_end_doesnt(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    assert_eq!(
        hear(registry, agent(1), at(200), at(4)).await,
        Some(Heard::New)
    );
    report(registry, agent(1), &[], at(6)).await;
    assert_eq!(
        holds(registry, at(7)).await,
        hold(agent(1), at(200), false).map(|kept| vec![kept]),
        "its report ends the wait"
    );
    assert_eq!(
        hear(registry, agent(1), at(300), at(8)).await,
        Some(Heard::Extended)
    );
    assert_eq!(
        holds(registry, at(9)).await,
        hold(agent(1), at(300), false).map(|kept| vec![kept]),
        "a later end doesn't wait for its report again"
    );
    assert_eq!(holds(registry, at(300)).await, Some(Vec::new()), "it ran");
    assert_eq!(
        hear(registry, agent(1), at(400), at(300)).await,
        Some(Heard::New),
        "a hold heard once the last ran is new"
    );
    assert_eq!(
        holds(registry, at(301)).await,
        hold(agent(1), at(400), true).map(|kept| vec![kept]),
        "and awaits its machine's report again"
    );
}

/// While a machine that reported the repository is held after leaving, the
/// hub's own claim is refused naming it and the hold's end, whether no
/// lease binds or the hub's own does; neither is changed (I1).
async fn i1_the_hubs_own_claim_is_refused_while_a_reporters_hold_runs(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(0)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        held_for(agent(1), at(100))
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a').await,
        repository('a').map(RepositoryOwnership::new),
        "no epoch was given"
    );

    let registry = harness.empty().await;
    let own = lease(the_hub(), 1, at(0));
    assert_eq!(claim_own(registry.as_ref(), 'a', at(0)).await, own.map(Ok));
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(1)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        held_for(agent(1), at(100))
    );
    assert_eq!(
        ownership(registry.as_ref(), 'a')
            .await
            .and_then(|kept| kept.lease),
        own,
        "the hub's own lease isn't renewed"
    );
}

/// A hold refuses the hub's own claim only on what its machine reported,
/// once that machine has reported since it began, and only until its end
/// on the hub's clock.
async fn a_hold_refuses_only_what_its_machine_reported_and_only_until_its_end(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    held_reporting(registry.as_ref(), agent(2), &['b'], at(100), at(0)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok),
        "a machine that never reported the repository holds nothing of it"
    );
    let just_before = at(100).and_then(|end| after(end, SignedDuration::from_millis(-1)));
    assert_eq!(
        claim_own(registry.as_ref(), 'b', just_before).await,
        held_for(agent(2), at(100))
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'b', at(100)).await,
        lease(the_hub(), 1, at(100)).map(Ok),
        "the hold has run at its end"
    );
}

/// Of two holds that refuse the hub's own claim, it names the one that ends
/// last.
async fn the_hubs_own_claim_names_the_hold_that_ends_last(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(0)).await;
    held_reporting(registry.as_ref(), agent(2), &['a'], at(200), at(0)).await;
    for now in [at(10), at(150)] {
        assert_eq!(
            claim_own(registry.as_ref(), 'a', now).await,
            held_for(agent(2), at(200))
        );
    }
}

/// The hold over a repository, read without claiming, is the one the hub's
/// own claim would be refused for: of a machine that reported it or is
/// awaited, the one that ends last, never the claimant's own, and none once
/// each has run. Reading it claims nothing.
async fn the_hold_over_a_repository_is_the_one_the_hubs_own_claim_names(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    report(registry, agent(1), &[entry('a', Maintenance::None)], at(0)).await;
    held_reporting(registry, agent(2), &['b'], at(100), at(0)).await;
    assert_eq!(
        hold_over(registry, the_hub(), 'a', at(10)).await,
        Some(None),
        "a machine that never reported the repository holds nothing of it"
    );
    assert_eq!(
        hold_over(registry, the_hub(), 'b', at(10)).await,
        hold(agent(2), at(100), false).map(Some)
    );
    assert_eq!(
        hold_over(registry, agent(2), 'b', at(10)).await,
        Some(None),
        "never the claimant's own"
    );
    assert_eq!(
        hold_over(registry, the_hub(), 'b', at(100)).await,
        Some(None),
        "it has run at its end"
    );
    assert_eq!(
        hear(registry, agent(1), at(200), at(1)).await,
        Some(Heard::New)
    );
    for digit in ['a', 'b', 'c'] {
        assert_eq!(
            hold_over(registry, the_hub(), digit, at(10)).await,
            hold(agent(1), at(200), true).map(Some),
            "an awaited hold, ending last, over {digit}"
        );
    }
    report(registry, agent(1), &[], at(20)).await;
    assert_eq!(
        hold_over(registry, the_hub(), 'c', at(30)).await,
        Some(None),
        "once it reported, a repository no one reported"
    );
    assert_eq!(
        hold_over(registry, the_hub(), 'a', at(30)).await,
        hold(agent(1), at(200), false).map(Some),
        "what it ever reported stays held"
    );
    assert_eq!(
        ownership(registry, 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "nothing was claimed"
    );
}

/// A hold ended, as the machine's person said the hub it left is gone,
/// refuses nothing: the hub's own claim is decided as before. Ending it
/// again changes nothing, and says no hold was kept to end.
async fn an_ended_hold_refuses_nothing(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(0)).await;
    for (what, kept) in [("the hold ended", true), ("the hold ended again", false)] {
        assert_eq!(
            ok(registry.end_hold_after_leaving(agent(1)).await, what),
            Some(kept)
        );
    }
    assert_eq!(holds(registry.as_ref(), at(10)).await, Some(Vec::new()));
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok)
    );
}

/// Until an approved machine held after leaving reports, the hub can't know
/// which repositories it uses, so its own claim on every repository is
/// refused, naming that machine; once it reports, even nothing, only what
/// it ever reported stays held (I1).
async fn i1_until_a_held_approved_machine_reports_the_hub_claims_nothing(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    report(
        registry.as_ref(),
        agent(1),
        &[entry('a', Maintenance::None)],
        at(0),
    )
    .await;
    assert_eq!(
        hear(registry.as_ref(), agent(1), at(100), at(1)).await,
        Some(Heard::New)
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'b', at(10)).await,
        held_for(agent(1), at(100)),
        "a repository it never reported"
    );
    assert_eq!(
        ownership(registry.as_ref(), 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    report(registry.as_ref(), agent(1), &[], at(20)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'b', at(30)).await,
        lease(the_hub(), 1, at(30)).map(Ok)
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(30)).await,
        held_for(agent(1), at(100)),
        "what it ever reported stays held"
    );
}

/// The unreported hold of a machine waiting for approval, or removed,
/// refuses nothing it didn't report: the hub doesn't wait for a machine it
/// doesn't take reports from.
async fn a_pending_or_removed_machines_unreported_hold_refuses_nothing_else(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    harness.pend(agent(3)).await;
    assert_eq!(
        hear(registry.as_ref(), agent(3), at(100), at(0)).await,
        Some(Heard::New)
    );
    assert_eq!(
        holds(registry.as_ref(), at(1)).await,
        hold(agent(3), at(100), false).map(|kept| vec![kept]),
        "a pending machine isn't awaited"
    );
    assert_eq!(
        claim_own(registry.as_ref(), 'b', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok)
    );

    let registry = harness.empty().await;
    assert_eq!(
        hear(registry.as_ref(), agent(4), at(100), at(0)).await,
        Some(Heard::New)
    );
    harness.remove(agent(4)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'b', at(10)).await,
        lease(the_hub(), 1, at(10)).map(Ok)
    );
}

/// The held machine's own claim is decided as before: what keeps it from
/// maintaining is its own hold, on the machine.
async fn a_held_machines_own_claim_is_decided_as_before(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    assert_eq!(
        hear(registry.as_ref(), agent(1), at(100), at(0)).await,
        Some(Heard::New)
    );
    assert_eq!(
        claim(registry.as_ref(), agent(1), 'a', at(1)).await,
        lease(agent(1), 1, at(1)).map(ClaimOutcome::Granted)
    );
}

/// Removing a held machine doesn't end its hold on what it reported: it
/// still refuses the hub's own claim until it ends (I1).
async fn i1_a_removed_machines_hold_still_refuses_what_it_reported(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(0)).await;
    harness.remove(agent(1)).await;
    assert_eq!(
        claim_own(registry.as_ref(), 'a', at(10)).await,
        held_for(agent(1), at(100))
    );
}

/// A hold outlives the hub: opened again, the registry keeps it and still
/// refuses the hub's own claim.
async fn holds_after_leaving_outlive_the_hub(harness: &dyn OwnershipRegistryHarness) {
    let registry = harness.empty().await;
    held_reporting(registry.as_ref(), agent(1), &['a'], at(100), at(0)).await;
    let reopened = harness.reopened().await;
    assert_eq!(
        holds(reopened.as_ref(), at(10)).await,
        hold(agent(1), at(100), false).map(|kept| vec![kept])
    );
    assert_eq!(
        claim_own(reopened.as_ref(), 'a', at(10)).await,
        held_for(agent(1), at(100))
    );
}

/// A machine's claim refused for `machine`'s hold until `until`.
fn refused_for(machine: AgentId, until: Option<Timestamp>) -> Option<ClaimOutcome> {
    Some(ClaimOutcome::Refused(ClaimRefused::HeldAfterLeaving {
        machine,
        until: until?,
    }))
}

/// While a machine that reported a repository is held after leaving,
/// another machine's claim on it is refused for that hold, kept as a
/// refusal for another machine using it, even once the held machine's
/// reports no longer name it; no epoch is given until the hold ends
/// (I1, #2078).
async fn i1_a_machines_claim_on_what_a_held_machine_reported_is_refused_for_the_hold(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    held_reporting(registry, agent(1), &['a'], at(100), at(0)).await;
    report(registry, agent(1), &[], at(5)).await;
    assert_eq!(
        claim(registry, agent(2), 'a', at(10)).await,
        refused_for(agent(1), at(100))
    );
    assert_eq!(
        ownership(registry, 'a').await,
        repository('a').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    assert_eq!(
        refusals(registry).await,
        refusal(agent(2), 'a', RefusedFor::Shared, false).map(|seen| vec![seen])
    );
    assert_eq!(
        claim(registry, agent(2), 'a', at(100)).await,
        lease(agent(2), 1, at(100)).map(ClaimOutcome::Granted),
        "granted once the hold has run"
    );
}

/// While an approved machine held after leaving hasn't reported, another
/// machine's claim with no lease binding is put off, and a holder that
/// proves its lease is renewed; the held machine's report, an empty one
/// included, ends that. A pending machine's hold puts off nothing (I1,
/// #2078).
async fn i1_until_a_held_approved_machine_reports_a_machines_claim_is_put_off(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    claim(registry, agent(2), 'c', at(0)).await;
    assert_eq!(
        hear(registry, agent(1), at(100), at(1)).await,
        Some(Heard::New)
    );
    assert_eq!(
        claim(registry, agent(2), 'b', at(10)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::Starting))
    );
    assert_eq!(
        ownership(registry, 'b').await,
        repository('b').map(RepositoryOwnership::new),
        "no epoch was given"
    );
    assert_eq!(
        claim(registry, agent(2), 'c', at(10)).await,
        lease(agent(2), 1, at(10)).map(ClaimOutcome::Renewed)
    );
    report(registry, agent(1), &[], at(20)).await;
    assert_eq!(
        claim(registry, agent(2), 'b', at(30)).await,
        lease(agent(2), 1, at(30)).map(ClaimOutcome::Granted)
    );

    let registry = harness.empty().await;
    harness.pend(agent(3)).await;
    assert_eq!(
        hear(registry.as_ref(), agent(3), at(100), at(0)).await,
        Some(Heard::New)
    );
    assert_eq!(
        claim(registry.as_ref(), agent(2), 'b', at(10)).await,
        lease(agent(2), 1, at(10)).map(ClaimOutcome::Granted),
        "a pending machine isn't awaited"
    );
}

/// A lease granted before the hub heard the hold of a machine that reports
/// the repository is refused to its holder, which proves it, so the hub's
/// answer leaves it out; the registry keeps it binding until it runs out,
/// so a third machine's claim is refused naming its holder (I1, #2078).
async fn i1_a_lease_granted_before_the_hold_is_refused_to_its_holder_and_kept_binding(
    harness: &dyn OwnershipRegistryHarness,
) {
    let registry = harness.empty().await;
    let registry = registry.as_ref();
    claim(registry, agent(2), 'a', at(0)).await;
    held_reporting(registry, agent(1), &['a'], at(100), at(1)).await;
    assert_eq!(
        claim(registry, agent(2), 'a', at(10)).await,
        refused_for(agent(1), at(100))
    );
    assert_eq!(
        ownership(registry, 'a').await.and_then(|kept| kept.lease),
        lease(agent(2), 1, at(0)),
        "the lease runs out as it was"
    );
    assert_eq!(
        claim(registry, agent(3), 'a', at(11)).await,
        Some(ClaimOutcome::Refused(ClaimRefused::HeldByAnother(agent(2))))
    );
}

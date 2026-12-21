//! The hub's latest plans and progress of each agent (§7.2, #1440): kept per
//! agent, each in place of the one before, across restarts, its
//! repositories' scheduled runs skipped in a row with its plans (decision
//! 184, point 6).

use domain::execution::skipped::SkipReason;
use domain::fleet::{
    EpochSeconds, LastRun, LastRunOutcome, OverdueAt, PlansReport, ReportedPlan, ReportedProgress,
    ReportedSkips, RepositoryAttention, RepositoryCondition, WireName,
};
use domain::planning::ScheduledMaintenance;
use domain::{OperationId, PlanId, RepositoryAlias, RepositoryId, Uuid};

use super::{AGENT, OTHER_AGENT, ReportInboxHarness, ok};

/// A repository's scheduled runs of `kind` skipped in a row, each reason
/// on some and each time apart.
fn skips(alias: &str, kind: ScheduledMaintenance, n: u64) -> Option<ReportedSkips> {
    let reason = usize::try_from(n).ok()? % SkipReason::ALL.len();
    Some(ReportedSkips {
        repository: RepositoryAlias::parse(alias).ok()?,
        kind,
        reason: *SkipReason::ALL.get(reason)?,
        skipped_at: EpochSeconds::from_seconds(1_799_000_000 + n),
    })
}

fn plans(names: &[&str], left_out: u64) -> Option<PlansReport> {
    let plans = names
        .iter()
        .enumerate()
        .map(|(n, name)| {
            Some(ReportedPlan {
                plan: PlanId::parse(name).ok()?,
                // Each field told on some plan and not on another.
                last: (n % 2 == 0).then_some(LastRun {
                    at: EpochSeconds::from_seconds(1_800_000_000 + n as u64),
                    outcome: LastRunOutcome::SucceededWithWarnings,
                }),
                last_success: (n % 3 != 2)
                    .then_some(EpochSeconds::from_seconds(1_799_990_000 + n as u64)),
                next_run: (n % 3 != 1).then_some(EpochSeconds::from_seconds(1_800_003_600)),
                overdue: match n % 3 {
                    0 => Some(OverdueAt::At(EpochSeconds::from_seconds(
                        1_800_090_000 + n as u64,
                    ))),
                    1 => Some(OverdueAt::Never),
                    _ => None,
                },
            })
        })
        .collect::<Option<_>>()?;
    PlansReport::from_parts(plans, left_out)
}

/// `report` telling `skipped`, in their order.
fn with_skips(
    report: Option<PlansReport>,
    skipped: &[Option<ReportedSkips>],
) -> Option<PlansReport> {
    let skipped = skipped.iter().cloned().collect::<Option<Vec<_>>>()?;
    report?.with_skipped_parts(skipped)
}

fn progress(
    op: u128,
    current: u64,
    step: Option<&str>,
    total: Option<u64>,
) -> Option<ReportedProgress> {
    Some(ReportedProgress {
        op_id: OperationId::from_uuid(Uuid::from_u128(op)),
        step: match step {
            Some(step) => Some(WireName::parse(step).ok()?),
            None => None,
        },
        unit: WireName::parse("bytes").ok()?,
        current,
        total,
        at: EpochSeconds::from_seconds(1_800_000_000 + current),
    })
}

/// An agent's plans are kept whole, in their order, each snapshot in place
/// of the one before, apart from another agent's, and outlive the hub; so
/// are the repositories' runs skipped in a row they tell, in their order.
pub(super) async fn the_latest_plans_are_kept_in_place_of_the_last(
    harness: &dyn ReportInboxHarness,
) {
    assert!(plans_kept(harness).await.is_some(), "the plans read");
}

async fn plans_kept(harness: &dyn ReportInboxHarness) -> Option<()> {
    use ScheduledMaintenance::{Check, Prune};
    let inbox = harness.empty().await;
    assert_eq!(ok(inbox.plans(AGENT).await, "no plans yet"), Some(None));
    let first = with_skips(
        plans(&["photos", "home", "work"], 2),
        &[
            skips("usb", Prune, 0),
            skips("nas", Check, 1),
            skips("nas", Prune, 2),
        ],
    )?;
    ok(inbox.keep_plans(AGENT, &first).await, "keeping plans");
    assert_eq!(ok(inbox.plans(AGENT).await, "the plans"), Some(Some(first)));

    let second = with_skips(plans(&["home"], 0), &[skips("nas", Prune, 3)])?;
    ok(inbox.keep_plans(AGENT, &second).await, "keeping new plans");
    let other = with_skips(plans(&["other", "more"], 5), &[skips("usb", Check, 4)])?;
    ok(
        inbox.keep_plans(OTHER_AGENT, &other).await,
        "another agent's plans",
    );
    let none = plans(&[], 0)?;
    let no_skips = plans(&["home"], 0)?;
    drop(inbox);
    let inbox = harness.reopened().await;
    assert_eq!(
        ok(inbox.plans(AGENT).await, "the new plans"),
        Some(Some(second))
    );
    assert_eq!(
        ok(inbox.plans(OTHER_AGENT).await, "the other plans"),
        Some(Some(other))
    );
    ok(inbox.keep_plans(AGENT, &no_skips).await, "keeping no skips");
    assert_eq!(
        ok(inbox.plans(AGENT).await, "plans with no skips"),
        Some(Some(no_skips))
    );
    ok(inbox.keep_plans(AGENT, &none).await, "keeping no plans");
    assert_eq!(ok(inbox.plans(AGENT).await, "no plans"), Some(Some(none)));
    Some(())
}

/// An agent's latest progress is kept whole, in place of the one before of
/// whichever operation, apart from another agent's, and outlives the hub.
pub(super) async fn the_latest_progress_is_kept_in_place_of_the_last(
    harness: &dyn ReportInboxHarness,
) {
    assert!(progress_kept(harness).await.is_some(), "the progress reads");
}

async fn progress_kept(harness: &dyn ReportInboxHarness) -> Option<()> {
    let inbox = harness.empty().await;
    assert_eq!(
        ok(inbox.progress(AGENT).await, "no progress yet"),
        Some(None)
    );
    let first = progress(1, 10, Some("backing-up"), Some(100))?;
    ok(inbox.keep_progress(AGENT, &first).await, "keeping progress");
    assert_eq!(
        ok(inbox.progress(AGENT).await, "the progress"),
        Some(Some(first))
    );
    let second = progress(2, 20, None, None)?;
    ok(
        inbox.keep_progress(AGENT, &second).await,
        "keeping progress",
    );
    let other = progress(3, 30, Some("reading-index"), Some(31))?;
    ok(
        inbox.keep_progress(OTHER_AGENT, &other).await,
        "another's progress",
    );
    drop(inbox);
    let inbox = harness.reopened().await;
    assert_eq!(
        ok(inbox.progress(AGENT).await, "the newer progress"),
        Some(Some(second))
    );
    assert_eq!(
        ok(inbox.progress(OTHER_AGENT).await, "the other progress"),
        Some(Some(other))
    );
    Some(())
}

/// A repository's condition as a machine relays it (decision 231).
fn relayed(
    alias: &str,
    id: Option<u8>,
    condition: RepositoryCondition,
) -> Option<RepositoryAttention> {
    Some(RepositoryAttention {
        repository: RepositoryAlias::parse(alias).ok()?,
        id: match id {
            Some(byte) => Some(RepositoryId::parse(&format!("{byte:02x}").repeat(32)).ok()?),
            None => None,
        },
        condition,
        clears_here: id.is_some(),
    })
}

/// The repositories' conditions an agent's plans relay are kept with them,
/// in their order with how many it has in all, each snapshot's in place of
/// the one before, and outlive the hub (#2235); a snapshot that relays
/// none keeps none.
pub(super) async fn the_conditions_are_kept_with_the_plans(harness: &dyn ReportInboxHarness) {
    assert!(
        conditions_kept(harness).await.is_some(),
        "the conditions read"
    );
}

async fn conditions_kept(harness: &dyn ReportInboxHarness) -> Option<()> {
    use RepositoryCondition::{IndexIncomplete, PacksMissing};
    let inbox = harness.empty().await;
    let first = plans(&["photos"], 0)?.with_conditions_parts(
        vec![
            relayed("usb", Some(0xab), PacksMissing)?,
            relayed("nas", None, IndexIncomplete)?,
            relayed("nas", Some(0xcd), PacksMissing)?,
        ],
        7,
    )?;
    ok(inbox.keep_plans(AGENT, &first).await, "keeping conditions");
    let other = plans(&["other"], 0)?.with_conditions_parts(Vec::new(), 2)?;
    ok(
        inbox.keep_plans(OTHER_AGENT, &other).await,
        "another agent's conditions",
    );
    drop(inbox);
    let inbox = harness.reopened().await;
    assert_eq!(
        ok(inbox.plans(AGENT).await, "the conditions"),
        Some(Some(first))
    );
    assert_eq!(
        ok(inbox.plans(OTHER_AGENT).await, "conditions counted only"),
        Some(Some(other))
    );
    let fewer = plans(&["photos"], 0)?
        .with_conditions_parts(vec![relayed("nas", None, PacksMissing)?], 1)?;
    ok(inbox.keep_plans(AGENT, &fewer).await, "keeping fewer");
    assert_eq!(
        ok(inbox.plans(AGENT).await, "the fewer conditions"),
        Some(Some(fewer))
    );
    let none = plans(&["photos"], 0)?;
    ok(inbox.keep_plans(AGENT, &none).await, "keeping none");
    assert_eq!(
        ok(inbox.plans(AGENT).await, "no conditions"),
        Some(Some(none))
    );
    Some(())
}

//! What a registry keeps of what each machine's `Hello` said pairing
//! changes on it (#2218): on the row under its machine ID and key, a
//! registered agent's or a machine's waiting after a recovery, for as long
//! as that row.

use domain::Timestamp;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalSelection, IntakeApproval, IntakeApprovals, IntakeRequest,
    Leaving, PENDING_LIFE, PairingSummary,
};

use super::intake::{take, waiting};
use super::{
    AgentRegistryHarness, add, agent_id, alias, approve, at, ok, pair, remove, request, token,
};
use crate::ports::{AgentRegistry, KeptSummary};

pub(super) async fn summaries(harness: &dyn AgentRegistryHarness) {
    an_agents_summary_is_its_latest_and_goes_with_its_row(harness).await;
    a_waiting_machines_summary_is_its_latest(harness).await;
    machines_that_share_an_id_or_a_key_keep_their_own(harness).await;
    a_waiting_machines_summary_survives_its_approval(harness).await;
    a_waiting_machines_summary_goes_with_its_entry(harness).await;
    a_lapsed_agents_summary_goes_and_the_others_stay(harness).await;
    an_agent_that_goes_leaves_the_summary_of_one_waiting_under_its_id(harness).await;
    an_unreadable_summary_is_told_apart_and_fails_no_other(harness).await;
}

/// The summary of a machine that maintains nothing itself, takes no hub
/// commands and leaves `name` out of its report.
pub(super) fn leaving_out(name: &str) -> Option<PairingSummary> {
    alias(name).map(|name| PairingSummary::new(vec![], false, vec![name]))
}

/// How many summaries `registry` lists.
async fn count(registry: &dyn AgentRegistry) -> Option<usize> {
    ok(registry.summaries().await, "listing summaries").map(|all| all.len())
}

/// Keeps `summary` for the waiting `entry`: whether that changed it.
async fn told(
    registry: &dyn AgentRegistry,
    entry: &IntakeRequest,
    summary: Option<&PairingSummary>,
) -> Option<bool> {
    ok(
        registry
            .record_intake_summary(entry.agent_id, &entry.key, summary)
            .await,
        "recording a waiting machine's summary",
    )
}

/// The summary of a registered agent is the one its latest `Hello` gave,
/// none included, and says whether it changed; it outlives a restart and
/// an approval, and goes with its row.
async fn an_agents_summary_is_its_latest_and_goes_with_its_row(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(laptop), Some(first), Some(second)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        leaving_out("spare"),
        leaving_out("docs"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    let record = async |registry: &dyn AgentRegistry, id, summary| {
        ok(
            registry.record_summary(id, summary).await,
            "recording a summary",
        )
    };
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &laptop, at(10)).await;
    let id = laptop.agent_id;
    for (id, summary, changed, what) in [
        (agent_id(9), Some(&first), false, "no such agent"),
        (id, None, false, "none over none"),
        (id, Some(&first), true, "a first one"),
        (id, Some(&first), false, "the same again"),
        (id, Some(&second), true, "another"),
        (id, None, true, "none over one"),
        (id, Some(&first), true, "one again"),
    ] {
        assert_eq!(
            record(registry.as_ref(), id, summary).await,
            Some(changed),
            "{what}"
        );
        if changed {
            let read = ok(
                registry.summary(id, &laptop.agent_key).await,
                "reading a summary",
            );
            assert_eq!(
                read,
                Some(summary.cloned().map(KeptSummary::Read)),
                "{what}"
            );
        }
    }
    let listed = Some(vec![(id, laptop.agent_key, KeptSummary::Read(first))]);
    let reopened = harness.reopened().await;
    assert_eq!(ok(reopened.summaries().await, "after a restart"), listed);
    approve(reopened.as_ref(), &laptop, at(20)).await;
    assert_eq!(ok(reopened.summaries().await, "once approved"), listed);
    assert!(remove(reopened.as_ref(), &laptop, at(40)).await.is_some());
    assert_eq!(count(reopened.as_ref()).await, Some(0), "once removed");
}

/// The summary of a machine waiting after a recovery is the one its latest
/// `Hello` gave, none included, and says whether it changed.
async fn a_waiting_machines_summary_is_its_latest(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(first), Some(second)) = (
        waiting(1, "laptop", 1),
        leaving_out("spare"),
        leaving_out("docs"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    for (summary, changed) in [
        (None, false),
        (Some(&first), true),
        (Some(&first), false),
        (Some(&second), true),
        (None, true),
    ] {
        assert_eq!(
            told(registry.as_ref(), &laptop, summary).await,
            Some(changed),
            "{summary:?}"
        );
        let read = ok(
            registry.summary(laptop.agent_id, &laptop.key).await,
            "reading a summary",
        );
        assert_eq!(read, Some(summary.cloned().map(KeptSummary::Read)));
    }
}

/// Machines waiting under one machine ID, or one key, each keep the summary
/// they gave, and none is kept for an ID and a key no one row holds.
async fn machines_that_share_an_id_or_a_key_keep_their_own(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(own), Some(other)) = (
        waiting(1, "laptop", 1),
        leaving_out("spare"),
        leaving_out("docs"),
    ) else {
        return;
    };
    let (Some(same_id), Some(same_key)) = (waiting(2, "desktop", 2), waiting(3, "nas", 3)) else {
        return;
    };
    let same_id = IntakeRequest {
        agent_id: first.agent_id,
        ..same_id
    };
    let same_key = IntakeRequest {
        key: first.key,
        ..same_key
    };
    let registry = harness.empty().await;
    for entry in [&first, &same_id, &same_key] {
        let taken = take(registry.as_ref(), entry, at(10)).await;
        assert!(matches!(taken, Some(Ok(_))), "{taken:?}");
    }
    assert_eq!(
        told(registry.as_ref(), &first, Some(&own)).await,
        Some(true)
    );
    let read = async |entry: &IntakeRequest| {
        ok(
            registry.summary(entry.agent_id, &entry.key).await,
            "reading a summary",
        )
    };
    assert_eq!(
        read(&first).await,
        Some(Some(KeptSummary::Read(own.clone())))
    );
    assert_eq!(read(&same_id).await, Some(None), "another key under its ID");
    assert_eq!(
        read(&same_key).await,
        Some(None),
        "its key under another ID"
    );
    for entry in [&same_id, &same_key] {
        assert_eq!(
            told(registry.as_ref(), entry, Some(&other)).await,
            Some(true)
        );
        assert_eq!(
            read(entry).await,
            Some(Some(KeptSummary::Read(other.clone())))
        );
    }
    assert_eq!(
        read(&first).await,
        Some(Some(KeptSummary::Read(own.clone())))
    );
    let crossed = IntakeRequest {
        agent_id: same_key.agent_id,
        ..same_id
    };
    assert_eq!(
        told(registry.as_ref(), &crossed, Some(&own)).await,
        Some(false),
        "an ID and a key of two different rows"
    );
    assert_eq!(count(registry.as_ref()).await, Some(3));
}

/// A waiting machine's summary stays its own as it is approved, alone or in
/// a list, and after a restart.
async fn a_waiting_machines_summary_survives_its_approval(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(summary)) = (waiting(1, "laptop", 1), leaving_out("spare")) else {
        return;
    };
    let listed = Some(vec![(
        laptop.agent_id,
        laptop.key,
        KeptSummary::Read(summary.clone()),
    )]);
    for in_a_list in [false, true] {
        let registry = harness.empty().await;
        take(registry.as_ref(), &laptop, at(10)).await;
        told(registry.as_ref(), &laptop, Some(&summary)).await;
        if in_a_list {
            let chosen = ApprovalSelection::new(vec![(laptop.agent_id, laptop.key)]);
            let Some(chosen) = ok(chosen, "a selection") else {
                return;
            };
            let approved = ok(
                registry.approve_intake_list(&chosen, at(20)).await,
                "approving a list",
            );
            assert!(
                matches!(approved, Some(IntakeApprovals::Applied { .. })),
                "{approved:?}"
            );
        } else {
            let approved = ok(
                registry
                    .approve_intake(laptop.agent_id, laptop.key, at(20))
                    .await,
                "approving a waiting machine",
            );
            assert!(
                matches!(
                    approved,
                    Some(IntakeApproval {
                        approved: Ok(_),
                        ..
                    })
                ),
                "{approved:?}"
            );
        }
        assert_eq!(ok(registry.summaries().await, "once approved"), listed);
        let reopened = harness.reopened().await;
        assert_eq!(ok(reopened.summaries().await, "after a restart"), listed);
    }
}

/// A waiting machine's summary goes as the machine is rejected, as its
/// entry lapses, and as an approval drops it for another under its ID.
async fn a_waiting_machines_summary_goes_with_its_entry(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(desktop), Some(summary)) = (
        waiting(1, "laptop", 1),
        waiting(2, "desktop", 2),
        leaving_out("spare"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    told(registry.as_ref(), &laptop, Some(&summary)).await;
    let dropped = ok(
        registry
            .reject_intake(laptop.agent_id, laptop.key, at(20))
            .await,
        "rejecting a waiting machine",
    );
    assert!(matches!(dropped, Some(Some(_))), "{dropped:?}");
    assert_eq!(count(registry.as_ref()).await, Some(0), "rejected");

    take(registry.as_ref(), &laptop, at(10)).await;
    told(registry.as_ref(), &laptop, Some(&summary)).await;
    take(registry.as_ref(), &desktop, at(10) + PENDING_LIFE).await;
    assert_eq!(count(registry.as_ref()).await, Some(0), "lapsed");

    let same_id = IntakeRequest {
        agent_id: desktop.agent_id,
        ..laptop
    };
    let now = at(20) + PENDING_LIFE;
    take(registry.as_ref(), &same_id, now).await;
    told(registry.as_ref(), &same_id, Some(&summary)).await;
    let approved = ok(
        registry
            .approve_intake(desktop.agent_id, desktop.key, now)
            .await,
        "approving a waiting machine",
    );
    assert!(approved.is_some_and(|approved| approved.approved.is_ok()));
    assert_eq!(count(registry.as_ref()).await, Some(0), "dropped");
}

/// A pending agent that lapses takes its own summary alone with it.
async fn a_lapsed_agents_summary_goes_and_the_others_stay(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(early), Some(later), Some(summary)) = (
        token(1, 0),
        token(2, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
        leaving_out("spare"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    for (token, request, paired) in [(&first, &early, at(10)), (&second, &later, at(20))] {
        add(registry.as_ref(), token).await;
        pair(registry.as_ref(), request, paired).await;
        ok(
            registry
                .record_summary(request.agent_id, Some(&summary))
                .await,
            "recording a summary",
        );
    }
    let dropped = |now: Timestamp| registry.drop_lapsed(now);
    let lapsed = ok(
        dropped(at(10) + PENDING_LIFE).await,
        "dropping lapsed agents",
    );
    assert_eq!(lapsed.map(|lapsed| lapsed.len()), Some(1));
    assert_eq!(
        ok(registry.summaries().await, "listing summaries"),
        Some(vec![(
            later.agent_id,
            later.agent_key,
            KeptSummary::Read(summary)
        )])
    );
}

/// An agent removed, or one that lapses, takes its own summary alone: a
/// machine waiting under its machine ID with another key keeps what it said.
async fn an_agent_that_goes_leaves_the_summary_of_one_waiting_under_its_id(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(desktop), Some(own), Some(other)) = (
        waiting(1, "laptop", 1),
        request(1, 2, "desktop"),
        leaving_out("spare"),
        leaving_out("docs"),
    ) else {
        return;
    };
    let held = AgentRecord {
        agent_id: laptop.agent_id,
        key: desktop.agent_key,
        hostname: desktop.hostname,
        status: AgentStatus::Pending { since: at(2) },
        counter: 0,
        last_seen: at(2),
        zone: None,
        version: None,
    };
    for removed in [true, false] {
        let registry = harness.empty().await;
        take(registry.as_ref(), &laptop, at(10)).await;
        told(registry.as_ref(), &laptop, Some(&own)).await;
        harness.plant_agent(&held).await;
        ok(
            registry.record_summary(held.agent_id, Some(&other)).await,
            "recording a summary",
        );
        assert_eq!(count(registry.as_ref()).await, Some(2));
        if removed {
            let removal = ok(
                registry
                    .remove(held.agent_id, held.key, Leaving::Removed, at(20))
                    .await,
                "removing an agent",
            );
            assert!(matches!(removal, Some(Ok(_))), "{removal:?}");
        } else {
            let lapsed = ok(
                registry.drop_lapsed(at(2) + PENDING_LIFE).await,
                "dropping lapsed agents",
            );
            assert_eq!(lapsed, Some(vec![held.clone()]));
        }
        assert_eq!(
            ok(registry.summaries().await, "listing summaries"),
            Some(vec![(
                laptop.agent_id,
                laptop.key,
                KeptSummary::Read(own.clone())
            )]),
            "removed: {removed}"
        );
    }
}

/// A summary this build can't read, a registered agent's or a waiting
/// machine's, is told apart from none on its own row, and every other row
/// reads as it was; the machine's next `Hello` replaces it.
async fn an_unreadable_summary_is_told_apart_and_fails_no_other(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(token), Some(laptop), Some(summary)) =
        (token(1, 0), request(1, 1, "laptop"), leaving_out("spare"))
    else {
        return;
    };
    let (Some(desktop), Some(nas)) = (waiting(2, "desktop", 2), waiting(3, "nas", 3)) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &laptop, at(10)).await;
    for entry in [&desktop, &nas] {
        take(registry.as_ref(), entry, at(10)).await;
        told(registry.as_ref(), entry, Some(&summary)).await;
    }
    for (id, key) in [
        (laptop.agent_id, laptop.agent_key),
        (desktop.agent_id, desktop.key),
    ] {
        harness.plant_unreadable_summary(id, key).await;
        assert_eq!(
            ok(registry.summary(id, &key).await, "reading a summary"),
            Some(Some(KeptSummary::Unreadable))
        );
    }
    let listed = ok(registry.summaries().await, "listing summaries").unwrap_or_default();
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert!(
        listed.contains(&(nas.agent_id, nas.key, KeptSummary::Read(summary.clone()))),
        "{listed:?}"
    );
    let replaced = ok(
        registry
            .record_summary(laptop.agent_id, Some(&summary))
            .await,
        "recording a summary",
    );
    assert_eq!(replaced, Some(true));
    assert_eq!(told(registry.as_ref(), &desktop, None).await, Some(true));
    assert_eq!(
        ok(
            registry.summary(laptop.agent_id, &laptop.agent_key).await,
            "reading a summary"
        ),
        Some(Some(KeptSummary::Read(summary)))
    );
    assert_eq!(count(registry.as_ref()).await, Some(2));
}

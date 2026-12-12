//! The `AgentRegistry` contract for a person's approval or rejection of a
//! machine waiting after a recovery from the Recovery Kit (§7.1; §16,
//! decision 185): an approval moves the entry into the registry with the
//! binding kind it came on, which its proofs then use, and drops the others
//! under its name or ID; a rejection keeps no tombstone. Tombstones are
//! read in the approval's own step (plan review 2).

use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, BindingKind, IntakeApproval, IntakeApproved,
    IntakeEntry, IntakeFrom, IntakeRead, IntakeRequest, Leaving, MachineCheck, PENDING_LIFE,
    ProofRefusal, ProofRequest, PublicKey,
};
use domain::{AgentId, Timestamp};

use super::intake::{entered, listed, take, waiting};
use super::{
    AgentRegistryHarness, add, agents, approve, at, check, hostname, key, machine, ok, pair,
    remove, request, token,
};
use crate::ports::AgentRegistry;

pub(super) async fn intake_approval(harness: &dyn AgentRegistryHarness) {
    an_approval_moves_the_machine_into_the_registry_with_its_kind(harness).await;
    a_machine_approved_from_the_intake_proves_with_the_kind_it_came_on(harness).await;
    an_approval_drops_the_others_under_its_name_or_id(harness).await;
    racing_approvals_of_a_waiting_machine_approve_once(harness).await;
    an_approval_under_another_key_or_after_the_lapse_approves_nothing(harness).await;
    a_removed_key_refuses_the_approval_and_drops_the_entry(harness).await;
    a_registered_name_refuses_the_approval_and_keeps_the_entry(harness).await;
    a_rejection_deletes_the_entry_and_keeps_no_tombstone(harness).await;
    an_approval_keeps_the_computer_the_entry_held(harness).await;
    an_approval_leaves_another_id_under_the_same_key_waiting(harness).await;
    an_id_registered_or_removed_since_the_entry_approves_nothing_and_drops_it(harness).await;
    a_rejection_of_an_entry_that_cant_be_read_fails_and_keeps_it(harness).await;
    a_rejection_ignores_unreadable_entries_under_another_id_or_key(harness).await;
}

async fn approve_intake(
    registry: &dyn AgentRegistry,
    request: &IntakeRequest,
    now: Timestamp,
) -> Option<IntakeApproval> {
    ok(
        registry
            .approve_intake(request.agent_id, request.key, now)
            .await,
        "approving a waiting machine",
    )
}

async fn reject_intake(
    registry: &dyn AgentRegistry,
    agent_id: AgentId,
    key: PublicKey,
    now: Timestamp,
) -> Option<Option<IntakeEntry>> {
    ok(
        registry.reject_intake(agent_id, key, now).await,
        "rejecting a waiting machine",
    )
}

/// The agent the waiting `request`, entered at `entered_at`, becomes once
/// approved at `now`.
fn approved_record(request: &IntakeRequest, entered_at: Timestamp, now: Timestamp) -> AgentRecord {
    AgentRecord {
        agent_id: request.agent_id,
        key: request.key,
        hostname: request.hostname.clone(),
        status: AgentStatus::Approved { at: now },
        counter: request.counter,
        last_seen: entered_at,
        zone: None,
        version: None,
    }
}

/// An approval moves the waiting machine into the registry, approved at
/// the time given, under its own ID, key and hostname, with the binding
/// kind it came on; it no longer waits, and a restart keeps it.
async fn an_approval_moves_the_machine_into_the_registry_with_its_kind(
    harness: &dyn AgentRegistryHarness,
) {
    let Some(laptop) = waiting(1, "laptop", 1) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let record = approved_record(&laptop, at(10), at(20));
    assert_eq!(
        approve_intake(registry.as_ref(), &laptop, at(20)).await,
        Some(IntakeApproval {
            approved: Ok(IntakeApproved {
                record: record.clone(),
                kind: BindingKind::TlsExporter,
                machine: laptop.machine,
            }),
            dropped: Vec::new(),
        })
    );
    assert_eq!(
        agents(registry.as_ref()).await,
        std::slice::from_ref(&record)
    );
    assert_eq!(
        listed(registry.as_ref(), at(20)).await,
        IntakeRead::default()
    );
    let reopened = harness.reopened().await;
    assert_eq!(agents(reopened.as_ref()).await, [record]);
    assert_eq!(
        listed(reopened.as_ref(), at(20)).await,
        IntakeRead::default()
    );
}

/// A machine approved from the intake spent no token, yet its proofs hold
/// under the binding kind it came on, and only that kind, after a restart
/// too; a removal takes the kind with the machine.
async fn a_machine_approved_from_the_intake_proves_with_the_kind_it_came_on(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(tls), Some(plain)) = (waiting(1, "laptop", 1), waiting(2, "nas", 2)) else {
        return;
    };
    let plain = IntakeRequest {
        kind: BindingKind::None,
        ..plain
    };
    let registry = harness.empty().await;
    for machine in [&tls, &plain] {
        take(registry.as_ref(), machine, at(10)).await;
        let approval = approve_intake(registry.as_ref(), machine, at(20)).await;
        assert!(
            approval.is_some_and(|approval| approval.approved.is_ok()),
            "approved"
        );
    }
    let reopened = harness.reopened().await;
    for (machine, other) in [
        (&tls, BindingKind::None),
        (&plain, BindingKind::TlsExporter),
    ] {
        let proof = |kind| ProofRequest {
            agent_id: machine.agent_id,
            agent_key: machine.key,
            kind,
            counter: 50,
        };
        let proved = ok(
            reopened.take_proof(&proof(machine.kind), at(30)).await,
            "proving",
        );
        assert!(
            matches!(&proved, Some(Ok(proved)) if proved.first_since_approval),
            "{:?} proves under its kind: {proved:?}",
            machine.kind
        );
        assert_eq!(
            ok(reopened.take_proof(&proof(other), at(31)).await, "proving"),
            Some(Err(ProofRefusal::ProofRefused)),
            "{:?} is refused another kind",
            machine.kind
        );
    }
    let removed = ok(
        reopened
            .remove(
                tls.agent_id,
                tls.key,
                domain::fleet::Leaving::Removed,
                at(40),
            )
            .await,
        "removing",
    );
    assert!(matches!(removed, Some(Ok(_))), "removed: {removed:?}");
    let proof = ProofRequest {
        agent_id: tls.agent_id,
        agent_key: tls.key,
        kind: tls.kind,
        counter: 60,
    };
    assert_eq!(
        ok(reopened.take_proof(&proof, at(41)).await, "proving"),
        Some(Err(ProofRefusal::ProofRefused))
    );
}

/// Approving one machine drops every other waiting under its hostname, by
/// its hostname key, or under its machine ID, in the approval's step, and
/// answers them; a machine under neither stays.
async fn an_approval_drops_the_others_under_its_name_or_id(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(stranger), Some(twin), Some(nas)) = (
        waiting(1, "laptop", 1),
        waiting(2, "Laptop", 2),
        waiting(3, "elsewhere", 3),
        waiting(4, "nas", 4),
    ) else {
        return;
    };
    let twin = IntakeRequest {
        agent_id: laptop.agent_id,
        ..twin
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &stranger, at(2)).await;
    take(registry.as_ref(), &twin, at(3)).await;
    take(registry.as_ref(), &nas, at(4)).await;
    let approval = approve_intake(registry.as_ref(), &laptop, at(10)).await;
    assert_eq!(
        approval.map(|approval| (approval.approved.is_ok(), approval.dropped)),
        Some((true, vec![entered(&stranger, at(2)), entered(&twin, at(3))]))
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries,
        [entered(&nas, at(4))]
    );
}

/// Of approvals of one waiting machine at once, one approves and the
/// others approve nothing.
async fn racing_approvals_of_a_waiting_machine_approve_once(harness: &dyn AgentRegistryHarness) {
    let Some(laptop) = waiting(1, "laptop", 1) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let approvals =
        (0..8).map(|n| registry.approve_intake(laptop.agent_id, laptop.key, at(20 + n)));
    let results = futures::future::join_all(approvals).await;
    let approved = results
        .iter()
        .filter(|result| matches!(result, Ok(approval) if approval.approved.is_ok()))
        .count();
    let refused = results
        .iter()
        .filter(|result| {
            matches!(result, Ok(approval) if approval.approved == Err(ApprovalRefused::Unknown))
        })
        .count();
    assert_eq!((approved, refused), (1, 7), "{results:?}");
    assert_eq!(agents(registry.as_ref()).await.len(), 1);
}

/// An approval under a key nothing waits under with the ID, or of an entry
/// that lapsed, approves nothing and leaves the intake as it was.
async fn an_approval_under_another_key_or_after_the_lapse_approves_nothing(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(other_key)) = (waiting(1, "laptop", 1), key(77)) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let another = IntakeRequest {
        key: other_key,
        ..laptop.clone()
    };
    let nothing = IntakeApproval {
        approved: Err(ApprovalRefused::Unknown),
        dropped: Vec::new(),
    };
    assert_eq!(
        approve_intake(registry.as_ref(), &another, at(20)).await,
        Some(nothing.clone())
    );
    assert_eq!(
        listed(registry.as_ref(), at(20)).await.entries,
        [entered(&laptop, at(10))]
    );
    assert_eq!(
        approve_intake(registry.as_ref(), &laptop, at(10) + PENDING_LIFE).await,
        Some(nothing)
    );
    assert_eq!(agents(registry.as_ref()).await, []);
}

/// A key a person removed on this hub, under another ID, after the
/// machine began waiting, refuses its approval, read in the approval's own
/// step: the entry is dropped and nothing approved.
async fn a_removed_key_refuses_the_approval_and_drops_the_entry(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(spent), Some(paired), Some(laptop)) = (
        token(1, 0),
        request(7, 1, "desktop"),
        waiting(1, "laptop", 1),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    // The waiting machine's key, paired under another ID with a token,
    // approved and removed: its tombstone holds the key.
    let paired = domain::fleet::PairRequest {
        agent_key: laptop.key,
        ..paired
    };
    add(registry.as_ref(), &spent).await;
    pair(registry.as_ref(), &paired, at(2)).await;
    approve(registry.as_ref(), &paired, at(3)).await;
    assert!(remove(registry.as_ref(), &paired, at(4)).await.is_some());
    assert_eq!(
        approve_intake(registry.as_ref(), &laptop, at(10)).await,
        Some(IntakeApproval {
            approved: Err(ApprovalRefused::Unknown),
            dropped: vec![entered(&laptop, at(1))],
        })
    );
    assert_eq!(agents(registry.as_ref()).await, []);
    assert_eq!(
        listed(registry.as_ref(), at(10)).await,
        IntakeRead::default()
    );
}

/// A waiting machine whose hostname a registered agent holds is refused
/// `hostname-taken`, naming that agent, and stays waiting; the name
/// weighed is its own, not that of another machine waiting under its
/// machine ID before it.
async fn a_registered_name_refuses_the_approval_and_keeps_the_entry(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(spent), Some(paired), Some(laptop), Some(twin), Some(holder)) = (
        token(1, 0),
        request(7, 1, "laptop"),
        waiting(1, "LAPTOP", 1),
        waiting(3, "elsewhere", 3),
        hostname("laptop"),
    ) else {
        return;
    };
    let twin = IntakeRequest {
        agent_id: laptop.agent_id,
        ..twin
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &twin, at(0)).await;
    take(registry.as_ref(), &laptop, at(1)).await;
    add(registry.as_ref(), &spent).await;
    pair(registry.as_ref(), &paired, at(2)).await;
    let approval = approve_intake(registry.as_ref(), &laptop, at(10)).await;
    assert!(
        matches!(
            &approval,
            Some(IntakeApproval {
                approved: Err(ApprovalRefused::HostnameTaken { holder: held, .. }),
                dropped,
            }) if *held == holder && dropped.is_empty()
        ),
        "{approval:?}"
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries,
        [entered(&twin, at(0)), entered(&laptop, at(1))]
    );
}

/// An approval keeps the computer the waiting machine's entry held under
/// its machine ID: a copy of its data folder on another computer is the
/// second computer from the approval on, before any other connection, and
/// after a restart too, while the machine's own computer is the same one
/// (decision 150).
async fn an_approval_keeps_the_computer_the_entry_held(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(copy)) = (waiting(1, "laptop", 1), machine(99)) else {
        return;
    };
    assert!(laptop.machine.is_some_and(|own| own != copy));
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let approval = approve_intake(registry.as_ref(), &laptop, at(20)).await;
    assert!(
        approval.is_some_and(|approval| approval.approved.is_ok()),
        "approved"
    );
    assert_eq!(
        check(registry.as_ref(), laptop.agent_id, Some(&copy), at(21)).await,
        Some(Some(MachineCheck::Second)),
        "the copy, first to connect"
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        check(reopened.as_ref(), laptop.agent_id, Some(&copy), at(22)).await,
        Some(Some(MachineCheck::Second)),
        "the copy, after a restart"
    );
    assert_eq!(
        check(
            reopened.as_ref(),
            laptop.agent_id,
            laptop.machine.as_ref(),
            at(23)
        )
        .await,
        Some(Some(MachineCheck::Same)),
        "its own computer"
    );
}

/// An approval drops nothing waiting under another machine ID and another
/// name, even under the approved machine's key: it stays waiting.
async fn an_approval_leaves_another_id_under_the_same_key_waiting(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(nas)) = (waiting(1, "laptop", 1), waiting(2, "nas", 2)) else {
        return;
    };
    let nas = IntakeRequest {
        key: laptop.key,
        ..nas
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &nas, at(2)).await;
    let approval = approve_intake(registry.as_ref(), &laptop, at(10)).await;
    assert_eq!(
        approval.map(|approval| (approval.approved.is_ok(), approval.dropped)),
        Some((true, Vec::new()))
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries,
        [entered(&nas, at(2))]
    );
}

/// An entry whose machine ID the registry came to hold after it began
/// waiting, or that a person removed since, approves nothing and is
/// dropped, both read in the approval's own step; the agent under the ID
/// stays as it was.
async fn an_id_registered_or_removed_since_the_entry_approves_nothing_and_drops_it(
    harness: &dyn AgentRegistryHarness,
) {
    for removed in [false, true] {
        let (Some(laptop), Some(other), Some(desktop)) =
            (waiting(1, "laptop", 1), key(77), hostname("desktop"))
        else {
            return;
        };
        let held = AgentRecord {
            agent_id: laptop.agent_id,
            key: other,
            hostname: desktop,
            status: AgentStatus::Pending { since: at(2) },
            counter: 0,
            last_seen: at(2),
            zone: None,
            version: None,
        };
        let registry = harness.empty().await;
        take(registry.as_ref(), &laptop, at(1)).await;
        harness.plant_agent(&held).await;
        if removed {
            let removal = ok(
                registry
                    .remove(held.agent_id, held.key, Leaving::Removed, at(3))
                    .await,
                "removing",
            );
            assert!(matches!(removal, Some(Ok(_))), "removed: {removal:?}");
        }
        assert_eq!(
            approve_intake(registry.as_ref(), &laptop, at(10)).await,
            Some(IntakeApproval {
                approved: Err(ApprovalRefused::Unknown),
                dropped: vec![entered(&laptop, at(1))],
            }),
            "removed: {removed}"
        );
        assert_eq!(
            listed(registry.as_ref(), at(10)).await,
            IntakeRead::default()
        );
        let expected = if removed { Vec::new() } else { vec![held] };
        assert_eq!(agents(registry.as_ref()).await, expected);
    }
}

/// A rejection of a machine whose own entry the hub can't read fails and
/// leaves that entry as it was, after a restart too: the hub never
/// deletes what it can't answer.
async fn a_rejection_of_an_entry_that_cant_be_read_fails_and_keeps_it(
    harness: &dyn AgentRegistryHarness,
) {
    let Some(laptop) = waiting(1, "laptop", 1) else {
        return;
    };
    let registry = harness.empty().await;
    harness
        .plant_unreadable_intake_under(laptop.agent_id, laptop.key, at(1))
        .await;
    let rejected = registry
        .reject_intake(laptop.agent_id, laptop.key, at(10))
        .await;
    assert!(rejected.is_err(), "{rejected:?}");
    assert_eq!(listed(registry.as_ref(), at(10)).await.unreadable, 1);
    let reopened = harness.reopened().await;
    assert_eq!(listed(reopened.as_ref(), at(10)).await.unreadable, 1);
}

/// An entry the hub can't read fails a rejection only under the rejected
/// machine's own ID and key: one under its ID with another key, or under
/// another ID with its key, leaves the rejection to delete the entry.
async fn a_rejection_ignores_unreadable_entries_under_another_id_or_key(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(nas), Some(other_key)) =
        (waiting(1, "laptop", 1), waiting(2, "nas", 2), key(77))
    else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    harness
        .plant_unreadable_intake_under(laptop.agent_id, other_key, at(1))
        .await;
    harness
        .plant_unreadable_intake_under(nas.agent_id, laptop.key, at(1))
        .await;
    assert_eq!(
        reject_intake(registry.as_ref(), laptop.agent_id, laptop.key, at(10)).await,
        Some(Some(entered(&laptop, at(1))))
    );
}

/// A rejection deletes the waiting machine under its ID and key and
/// answers it, keeping no tombstone, so the machine may wait again; one
/// under another key, or one that lapsed, is answered none and changes
/// nothing.
async fn a_rejection_deletes_the_entry_and_keeps_no_tombstone(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(nas), Some(other_key)) =
        (waiting(1, "laptop", 1), waiting(2, "nas", 2), key(77))
    else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &nas, at(2)).await;
    assert_eq!(
        reject_intake(registry.as_ref(), laptop.agent_id, other_key, at(10)).await,
        Some(None)
    );
    assert_eq!(
        reject_intake(registry.as_ref(), laptop.agent_id, laptop.key, at(10)).await,
        Some(Some(entered(&laptop, at(1))))
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries,
        [entered(&nas, at(2))]
    );
    assert_eq!(
        ok(
            registry.tombstone(laptop.agent_id).await,
            "reading the tombstone"
        ),
        Some(None)
    );
    let again = IntakeRequest {
        from: IntakeFrom::Proxied,
        ..laptop.clone()
    };
    assert!(
        matches!(
            take(registry.as_ref(), &again, at(20)).await,
            Some(Ok(domain::fleet::Intake::Entered(_)))
        ),
        "it waits again"
    );
    assert_eq!(
        reject_intake(
            registry.as_ref(),
            nas.agent_id,
            nas.key,
            at(2) + PENDING_LIFE
        )
        .await,
        Some(None),
        "a lapsed entry is rejected no more"
    );
}

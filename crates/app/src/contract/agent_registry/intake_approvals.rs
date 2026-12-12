//! The `AgentRegistry` contract for a person's approval of several machines
//! waiting after a recovery in one list (§7.1; §16, decision 185, item 4):
//! every machine chosen is approved, or none is, in one step that reads the
//! entries, the registry and the tombstones again.

use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalSelection, ApprovalsRefused, BindingKind, DroppedBy,
    IntakeApprovals, IntakeApproved, IntakeRequest, Leaving, MachineCheck, ProofRequest,
};
use domain::{AgentId, Timestamp};

use super::intake::{entered, listed, take, waiting};
use super::{AgentRegistryHarness, agents, at, check, hostname, key, machine, ok};
use crate::ports::AgentRegistry;

pub(super) async fn intake_approvals(harness: &dyn AgentRegistryHarness) {
    a_list_keeps_every_machine_chosen_approved_with_its_kind_and_computer(harness).await;
    a_refused_list_changes_nothing_but_its_unapprovable_entries(harness).await;
    of_two_lists_at_once_sharing_a_machine_one_approves(harness).await;
    a_removal_kept_before_the_list_is_seen(harness).await;
    a_registered_name_refuses_the_list_and_keeps_every_entry(harness).await;
}

/// The selection of `chosen`, in that order.
fn chose(chosen: &[&IntakeRequest]) -> Option<ApprovalSelection> {
    ok(
        ApprovalSelection::new(
            chosen
                .iter()
                .map(|machine| (machine.agent_id, machine.key))
                .collect(),
        ),
        "a selection",
    )
}

async fn approve_list(
    registry: &dyn AgentRegistry,
    chosen: &ApprovalSelection,
    now: Timestamp,
) -> Option<IntakeApprovals> {
    ok(
        registry.approve_intake_list(chosen, now).await,
        "approving a list of waiting machines",
    )
}

/// What the waiting `request`, entered at `entered_at`, becomes once
/// approved at `now`.
fn approved(request: &IntakeRequest, entered_at: Timestamp, now: Timestamp) -> IntakeApproved {
    IntakeApproved {
        record: AgentRecord {
            agent_id: request.agent_id,
            key: request.key,
            hostname: request.hostname.clone(),
            status: AgentStatus::Approved { at: now },
            counter: request.counter,
            last_seen: entered_at,
            zone: None,
            version: None,
        },
        kind: request.kind,
        machine: request.machine,
    }
}

/// The agents `registry` holds, by machine ID.
async fn sorted_agents(registry: &dyn AgentRegistry) -> Vec<AgentRecord> {
    let mut held = agents(registry).await;
    held.sort_by_key(|agent| agent.agent_id);
    held
}

/// A list keeps every machine chosen approved at the time given, under its
/// own ID, key and hostname, with the binding kind it came on and the
/// computer its entry held; their entries and every other under a chosen
/// machine's name or ID are gone, each answered with the chosen machine
/// that dropped it; a machine under neither stays; and a restart keeps it
/// all.
async fn a_list_keeps_every_machine_chosen_approved_with_its_kind_and_computer(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(nas), Some(stranger), Some(twin), Some(desktop), Some(copy)) = (
        waiting(1, "laptop", 1),
        waiting(2, "nas", 2),
        waiting(3, "Laptop", 3),
        waiting(4, "elsewhere", 4),
        waiting(5, "desktop", 5),
        machine(99),
    ) else {
        return;
    };
    let nas = IntakeRequest {
        kind: BindingKind::None,
        ..nas
    };
    let twin = IntakeRequest {
        agent_id: nas.agent_id,
        ..twin
    };
    let Some(list) = chose(&[&nas, &laptop]) else {
        return;
    };
    let registry = harness.empty().await;
    for (n, machine) in [&laptop, &nas, &stranger, &twin, &desktop]
        .into_iter()
        .enumerate()
    {
        take(
            registry.as_ref(),
            machine,
            at(i64::try_from(n).unwrap_or(0)),
        )
        .await;
    }
    let nas_approved = approved(&nas, at(1), at(20));
    let laptop_approved = approved(&laptop, at(0), at(20));
    assert_eq!(
        approve_list(registry.as_ref(), &list, at(20)).await,
        Some(IntakeApprovals::Applied {
            approved: vec![nas_approved.clone(), laptop_approved.clone()],
            dropped: vec![
                DroppedBy {
                    entry: entered(&stranger, at(2)),
                    by: laptop.agent_id,
                },
                DroppedBy {
                    entry: entered(&twin, at(3)),
                    by: nas.agent_id,
                },
            ],
        })
    );
    let records = [laptop_approved.record, nas_approved.record];
    assert_eq!(sorted_agents(registry.as_ref()).await, records);
    assert_eq!(
        listed(registry.as_ref(), at(20)).await.entries,
        [entered(&desktop, at(4))]
    );
    let reopened = harness.reopened().await;
    assert_eq!(sorted_agents(reopened.as_ref()).await, records);
    assert_eq!(
        listed(reopened.as_ref(), at(20)).await.entries,
        [entered(&desktop, at(4))]
    );
    for (n, machine) in [&laptop, &nas].into_iter().enumerate() {
        let n = i64::try_from(n).unwrap_or(0);
        let proof = ProofRequest {
            agent_id: machine.agent_id,
            agent_key: machine.key,
            kind: machine.kind,
            counter: 50,
        };
        let proved = ok(reopened.take_proof(&proof, at(30 + n)).await, "proving");
        assert!(
            matches!(&proved, Some(Ok(proved)) if proved.first_since_approval),
            "{} proves under its kind: {proved:?}",
            machine.hostname
        );
        assert_eq!(
            check(reopened.as_ref(), machine.agent_id, Some(&copy), at(40 + n)).await,
            Some(Some(MachineCheck::Second)),
            "a copy of {}",
            machine.hostname
        );
    }
}

/// A refused list approves nothing and leaves every entry and agent as it
/// was, but for its chosen entries that can never be approved, which are
/// gone; a list refused for two machines under one name drops nothing.
async fn a_refused_list_changes_nothing_but_its_unapprovable_entries(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(nas), Some(desktop), Some(nowhere), Some(stranger), Some(other)) = (
        waiting(1, "laptop", 1),
        waiting(2, "nas", 2),
        waiting(3, "desktop", 3),
        waiting(4, "phone", 4),
        waiting(5, "LAPTOP", 5),
        key(77),
    ) else {
        return;
    };
    let (Some(held_name), Some(missing_first), Some(shared)) = (
        hostname("server"),
        chose(&[&laptop, &nowhere, &desktop]),
        chose(&[&laptop, &stranger]),
    ) else {
        return;
    };
    let held = AgentRecord {
        agent_id: desktop.agent_id,
        key: other,
        hostname: held_name,
        status: AgentStatus::Pending { since: at(5) },
        counter: 0,
        last_seen: at(5),
        zone: None,
        version: None,
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &nas, at(2)).await;
    take(registry.as_ref(), &desktop, at(3)).await;
    take(registry.as_ref(), &stranger, at(4)).await;
    harness.plant_agent(&held).await;
    let left = [
        entered(&laptop, at(1)),
        entered(&nas, at(2)),
        entered(&stranger, at(4)),
    ];
    assert_eq!(
        approve_list(registry.as_ref(), &shared, at(10)).await,
        Some(IntakeApprovals::Refused {
            refusal: ApprovalsRefused::Shared {
                hostname: stranger.hostname.clone(),
            },
            unapprovable: Vec::new(),
        })
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries.len(),
        4,
        "nothing dropped"
    );
    assert_eq!(
        approve_list(registry.as_ref(), &missing_first, at(10)).await,
        Some(IntakeApprovals::Refused {
            refusal: ApprovalsRefused::NotWaiting {
                agent_id: nowhere.agent_id,
            },
            unapprovable: vec![entered(&desktop, at(3))],
        })
    );
    assert_eq!(listed(registry.as_ref(), at(10)).await.entries, left);
    assert_eq!(agents(registry.as_ref()).await, std::slice::from_ref(&held));
    let reopened = harness.reopened().await;
    assert_eq!(listed(reopened.as_ref(), at(10)).await.entries, left);
    assert_eq!(agents(reopened.as_ref()).await, [held]);
}

/// Of two lists at once that share a machine, one approves and the other
/// approves nothing, refused for the machine they share, which no longer
/// waits.
async fn of_two_lists_at_once_sharing_a_machine_one_approves(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(nas), Some(desktop)) = (
        waiting(1, "laptop", 1),
        waiting(2, "nas", 2),
        waiting(3, "desktop", 3),
    ) else {
        return;
    };
    let (Some(first), Some(second)) = (chose(&[&laptop, &nas]), chose(&[&nas, &desktop])) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &nas, at(2)).await;
    take(registry.as_ref(), &desktop, at(3)).await;
    let (one, two) = futures::join!(
        registry.approve_intake_list(&first, at(10)),
        registry.approve_intake_list(&second, at(11)),
    );
    let results = [one, two];
    let applied = results
        .iter()
        .filter(|result| matches!(result, Ok(IntakeApprovals::Applied { approved, .. }) if approved.len() == 2))
        .count();
    let refused = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                Ok(IntakeApprovals::Refused {
                    refusal: ApprovalsRefused::NotWaiting { agent_id },
                    unapprovable,
                }) if *agent_id == nas.agent_id && unapprovable.is_empty()
            )
        })
        .count();
    assert_eq!((applied, refused), (1, 1), "{results:?}");
    assert_eq!(agents(registry.as_ref()).await.len(), 2);
    assert_eq!(listed(registry.as_ref(), at(12)).await.entries.len(), 1);
}

/// A registered agent holding a chosen machine's hostname, by its hostname
/// key, refuses the list, naming that machine and the holder, read in the
/// list's own step: nothing is approved, and every entry still waits.
async fn a_registered_name_refuses_the_list_and_keeps_every_entry(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(nas), Some(other), Some(holder_name)) = (
        waiting(1, "laptop", 1),
        waiting(2, "nas", 2),
        key(77),
        hostname("LAPTOP"),
    ) else {
        return;
    };
    let Some(list) = chose(&[&nas, &laptop]) else {
        return;
    };
    let holder = AgentRecord {
        agent_id: AgentId::from_uuid(domain::Uuid::from_u128(900)),
        key: other,
        hostname: holder_name.clone(),
        status: AgentStatus::Pending { since: at(3) },
        counter: 0,
        last_seen: at(4),
        zone: None,
        version: None,
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(1)).await;
    take(registry.as_ref(), &nas, at(2)).await;
    harness.plant_agent(&holder).await;
    assert_eq!(
        approve_list(registry.as_ref(), &list, at(10)).await,
        Some(IntakeApprovals::Refused {
            refusal: ApprovalsRefused::HostnameTaken {
                agent_id: laptop.agent_id,
                hostname: laptop.hostname.clone(),
                holder: holder_name,
                last_seen: at(4),
            },
            unapprovable: Vec::new(),
        })
    );
    assert_eq!(agents(registry.as_ref()).await, [holder]);
    assert_eq!(
        listed(registry.as_ref(), at(10)).await.entries,
        [entered(&laptop, at(1)), entered(&nas, at(2))]
    );
}

/// A removal kept before the list's step, under a chosen machine's ID or of
/// a chosen machine's key under another ID, is seen: the list approves
/// nothing, naming that machine, and its entry is dropped; the others
/// still wait.
async fn a_removal_kept_before_the_list_is_seen(harness: &dyn AgentRegistryHarness) {
    for by_key in [false, true] {
        let (Some(laptop), Some(nas), Some(other), Some(desktop)) = (
            waiting(1, "laptop", 1),
            waiting(2, "nas", 2),
            key(77),
            hostname("desktop"),
        ) else {
            return;
        };
        let Some(list) = chose(&[&nas, &laptop]) else {
            return;
        };
        let held = AgentRecord {
            agent_id: if by_key {
                AgentId::from_uuid(domain::Uuid::from_u128(900))
            } else {
                laptop.agent_id
            },
            key: if by_key { laptop.key } else { other },
            hostname: desktop,
            status: AgentStatus::Pending { since: at(2) },
            counter: 0,
            last_seen: at(2),
            zone: None,
            version: None,
        };
        let registry = harness.empty().await;
        take(registry.as_ref(), &laptop, at(1)).await;
        take(registry.as_ref(), &nas, at(2)).await;
        harness.plant_agent(&held).await;
        let removal = ok(
            registry
                .remove(held.agent_id, held.key, Leaving::Removed, at(3))
                .await,
            "removing",
        );
        assert!(matches!(removal, Some(Ok(_))), "removed: {removal:?}");
        assert_eq!(
            approve_list(registry.as_ref(), &list, at(10)).await,
            Some(IntakeApprovals::Refused {
                refusal: ApprovalsRefused::NotWaiting {
                    agent_id: laptop.agent_id,
                },
                unapprovable: vec![entered(&laptop, at(1))],
            }),
            "by key: {by_key}"
        );
        assert_eq!(
            listed(registry.as_ref(), at(10)).await.entries,
            [entered(&nas, at(2))]
        );
        assert_eq!(agents(registry.as_ref()).await, []);
    }
}

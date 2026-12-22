//! The `AgentRegistry` contract for the intake of a hub recovered onto an
//! empty data folder from its Recovery Kit (§7.1; §16, decision 185):
//! machines waiting under their own machine ID and key, kept between the
//! hub's starts, bounded and lapsing; and an entry that can't be read,
//! which holds a place and lapses but leaves the registry's own paths as
//! they were (plan review 1).

use domain::access::Client;
use domain::fleet::{
    AgentRecord, AgentStatus, INTAKE_LIMIT, Intake, IntakeEntry, IntakeFrom, IntakeRead,
    IntakeRefusal, IntakeRequest, PENDING_LIFE, Pairing, ProofRequest,
};
use domain::{SignedDuration, Timestamp};

use super::{
    AgentRegistryHarness, add, agent_id, agents, alias, approve, at, hostname, key, machine, ok,
    pair, remove, request, token, used,
};
use crate::ports::{AgentRegistry, IntakeTaken};

pub(super) async fn intake(harness: &dyn AgentRegistryHarness) {
    a_machine_waits_apart_from_the_registry_and_outlives_the_hub(harness).await;
    the_same_machine_again_keeps_its_place(harness).await;
    a_second_computer_under_a_waiting_id_and_key_is_refused(harness).await;
    the_same_machine_again_leaves_the_others_under_its_id_or_key_as_they_were(harness).await;
    racing_takes_for_the_last_place_keep_one(harness).await;
    lapsed_entries_hold_no_place_and_are_dropped(harness).await;
    a_registered_id_is_not_taken(harness).await;
    a_removed_id_or_key_does_not_wait(harness).await;
    the_intake_is_listed_oldest_first_without_the_lapsed(harness).await;
    an_unreadable_entry_holds_a_place_until_it_lapses(harness).await;
    an_unreadable_entry_under_its_own_id_and_key_refuses_the_machine(harness).await;
    an_unreadable_entry_leaves_the_registry_as_it_was(harness).await;
    a_token_pairing_drops_the_entries_under_its_id(harness).await;
    a_waiting_machine_makes_the_registry_used(harness).await;
}

/// Machine `n`, key `key(150 + n)`, named `name`, connecting from the
/// IPv4 address numbered `from`.
pub(super) fn waiting(n: u8, name: &str, from: u32) -> Option<IntakeRequest> {
    Some(IntakeRequest {
        agent_id: agent_id(u128::from(n)),
        key: key(n.wrapping_add(150))?,
        hostname: hostname(name)?,
        kind: domain::fleet::BindingKind::TlsExporter,
        from: IntakeFrom::Client(Client::V4(from)),
        counter: u64::from(n),
        machine: machine(n),
    })
}

pub(super) async fn take(
    registry: &dyn AgentRegistry,
    request: &IntakeRequest,
    now: Timestamp,
) -> Option<Result<Intake, IntakeRefusal>> {
    taken(registry, request, now)
        .await
        .map(|taken| taken.decided)
}

/// What the take of `request` at `now` did: what lapsed, and its decision.
async fn taken(
    registry: &dyn AgentRegistry,
    request: &IntakeRequest,
    now: Timestamp,
) -> Option<IntakeTaken> {
    ok(
        registry.take_intake(request, now).await,
        "taking a machine in",
    )
}

pub(super) async fn listed(registry: &dyn AgentRegistry, now: Timestamp) -> IntakeRead {
    ok(registry.intake(now).await, "listing the intake").unwrap_or_default()
}

/// The entry `request` makes at `now`.
pub(super) fn entered(request: &IntakeRequest, now: Timestamp) -> IntakeEntry {
    IntakeEntry {
        agent_id: request.agent_id,
        key: request.key,
        hostname: request.hostname.clone(),
        kind: request.kind,
        from: request.from,
        counter: request.counter,
        entered_at: now,
        last_seen: now,
        machine: request.machine,
    }
}

/// A machine the hub doesn't know waits under its own ID and key, as it
/// came; it is no agent, so nothing the registry's agents are read for
/// (the owners of repositories among them) sees it; and a restart keeps
/// it.
async fn a_machine_waits_apart_from_the_registry_and_outlives_the_hub(
    harness: &dyn AgentRegistryHarness,
) {
    let Some(laptop) = waiting(1, "laptop", 1) else {
        return;
    };
    let registry = harness.empty().await;
    let entry = entered(&laptop, at(10));
    assert_eq!(
        take(registry.as_ref(), &laptop, at(10)).await,
        Some(Ok(Intake::Entered(entry.clone())))
    );
    assert_eq!(agents(registry.as_ref()).await, []);
    assert_eq!(
        ok(registry.agent(laptop.agent_id).await, "reading the agent"),
        Some(None)
    );
    let read = IntakeRead {
        entries: vec![entry],
        unreadable: 0,
    };
    assert_eq!(listed(registry.as_ref(), at(20)).await, read);
    let reopened = harness.reopened().await;
    assert_eq!(listed(reopened.as_ref(), at(20)).await, read);
}

/// The same machine again keeps its place, its first hostname and when it
/// began waiting; the counter and when it was last seen move on, and a
/// lower counter is never kept.
async fn the_same_machine_again_keeps_its_place(harness: &dyn AgentRegistryHarness) {
    let (Some(laptop), Some(renamed)) = (waiting(1, "laptop", 1), waiting(1, "laptop-2", 1)) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let raised = IntakeRequest {
        counter: 90,
        ..renamed
    };
    let again = IntakeEntry {
        counter: 90,
        last_seen: at(30),
        ..entered(&laptop, at(10))
    };
    assert_eq!(
        take(registry.as_ref(), &raised, at(30)).await,
        Some(Ok(Intake::Again(again.clone())))
    );
    let lower = IntakeRequest {
        counter: 2,
        ..laptop
    };
    let kept = IntakeEntry {
        last_seen: at(40),
        ..again
    };
    assert_eq!(
        take(registry.as_ref(), &lower, at(40)).await,
        Some(Ok(Intake::Again(kept.clone())))
    );
    assert_eq!(listed(registry.as_ref(), at(40)).await.entries, [kept]);
}

/// Another computer under a waiting machine's ID and key is refused, and
/// the entry stays the first computer's (decision 150).
async fn a_second_computer_under_a_waiting_id_and_key_is_refused(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(copy)) = (waiting(1, "laptop", 1), machine(9)) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    let second = IntakeRequest {
        machine: Some(copy),
        ..laptop.clone()
    };
    assert_eq!(
        take(registry.as_ref(), &second, at(20)).await,
        Some(Err(IntakeRefusal::SecondComputer))
    );
    assert_eq!(
        listed(registry.as_ref(), at(20)).await.entries,
        [entered(&laptop, at(10))]
    );
}

/// The same machine again changes its own entry alone: another machine
/// waiting under its ID with another key, and one under another ID with
/// its key, stay as they entered.
async fn the_same_machine_again_leaves_the_others_under_its_id_or_key_as_they_were(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(laptop), Some(other_key), Some(other_name), Some(twin_name)) = (
        waiting(1, "laptop", 1),
        key(77),
        hostname("stranger"),
        hostname("twin"),
    ) else {
        return;
    };
    let stranger = IntakeRequest {
        key: other_key,
        hostname: other_name,
        machine: machine(9),
        ..laptop.clone()
    };
    let twin = IntakeRequest {
        agent_id: agent_id(2),
        hostname: twin_name,
        machine: machine(8),
        ..laptop.clone()
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &laptop, at(10)).await;
    take(registry.as_ref(), &stranger, at(11)).await;
    take(registry.as_ref(), &twin, at(12)).await;
    let raised = IntakeRequest {
        counter: 90,
        ..laptop.clone()
    };
    let again = IntakeEntry {
        counter: 90,
        last_seen: at(30),
        ..entered(&laptop, at(10))
    };
    assert_eq!(
        take(registry.as_ref(), &raised, at(30)).await,
        Some(Ok(Intake::Again(again.clone())))
    );
    assert_eq!(
        listed(registry.as_ref(), at(30)).await.entries,
        [again, entered(&stranger, at(11)), entered(&twin, at(12))]
    );
}

/// Of machines racing for the last place, one is kept and the others are
/// turned away: the count and the keeping are one step.
async fn racing_takes_for_the_last_place_keep_one(harness: &dyn AgentRegistryHarness) {
    let Ok(before) = u8::try_from(INTAKE_LIMIT - 1) else {
        return;
    };
    let first: Vec<IntakeRequest> = (1..=before)
        .filter_map(|n| waiting(n, &format!("machine-{n}"), u32::from(n)))
        .collect();
    let racers: Vec<IntakeRequest> = (80..88)
        .filter_map(|n| waiting(n, &format!("racer-{n}"), u32::from(n)))
        .collect();
    let registry = harness.empty().await;
    for one in &first {
        assert!(matches!(
            take(registry.as_ref(), one, at(10)).await,
            Some(Ok(Intake::Entered(_)))
        ));
    }
    let takes = racers.iter().map(|one| registry.take_intake(one, at(20)));
    let results = futures::future::join_all(takes).await;
    let kept = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                Ok(IntakeTaken {
                    decided: Ok(Intake::Entered(_)),
                    ..
                })
            )
        })
        .count();
    let full = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                Ok(IntakeTaken {
                    decided: Err(IntakeRefusal::Full),
                    ..
                })
            )
        })
        .count();
    assert_eq!((kept, full), (1, racers.len() - 1), "{results:?}");
    assert_eq!(
        listed(registry.as_ref(), at(20)).await.entries.len(),
        INTAKE_LIMIT
    );
}

/// Entries that lapsed hold no place: the take drops them first, not a
/// moment early, and answers the entries it dropped, oldest first.
async fn lapsed_entries_hold_no_place_and_are_dropped(harness: &dyn AgentRegistryHarness) {
    let Ok(limit) = u8::try_from(INTAKE_LIMIT) else {
        return;
    };
    let full: Vec<IntakeRequest> = (1..=limit)
        .filter_map(|n| waiting(n, &format!("machine-{n}"), u32::from(n)))
        .collect();
    let (Some(late), Some(early_one), Some(later_one)) = (
        waiting(100, "late", 100),
        full.first().cloned(),
        full.get(1).cloned(),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    for (n, one) in (0_i64..).zip(&full) {
        take(registry.as_ref(), one, at(n)).await;
    }
    let just_before = at(0) + PENDING_LIFE - SignedDuration::from_millis(1);
    assert_eq!(
        taken(registry.as_ref(), &late, just_before).await,
        Some(IntakeTaken {
            lapsed: IntakeRead::default(),
            decided: Err(IntakeRefusal::Full),
        })
    );
    let lapse = at(1) + PENDING_LIFE;
    assert_eq!(
        taken(registry.as_ref(), &late, lapse).await,
        Some(IntakeTaken {
            lapsed: IntakeRead {
                entries: vec![entered(&early_one, at(0)), entered(&later_one, at(1))],
                unreadable: 0,
            },
            decided: Ok(Intake::Entered(entered(&late, lapse))),
        }),
        "oldest first"
    );
    assert_eq!(
        listed(registry.as_ref(), lapse).await.entries.len(),
        INTAKE_LIMIT - 1
    );
    assert_eq!(
        taken(registry.as_ref(), &late, lapse)
            .await
            .map(|taken| taken.lapsed),
        Some(IntakeRead::default()),
        "a lapse is answered once"
    );
    let registry = harness.empty().await;
    for one in &full {
        take(registry.as_ref(), one, at(0)).await;
    }
    assert_eq!(
        take(registry.as_ref(), &late, at(0) + PENDING_LIFE).await,
        Some(Ok(Intake::Entered(entered(&late, at(0) + PENDING_LIFE)))),
        "a take drops what lapsed before it counts"
    );
    assert_eq!(
        listed(registry.as_ref(), at(0) + PENDING_LIFE)
            .await
            .entries,
        [entered(&late, at(0) + PENDING_LIFE)]
    );
}

/// A machine the registry holds is not taken in: an approval or a token
/// pairing landed since its proof was read.
async fn a_registered_id_is_not_taken(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(paired), Some(laptop)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        waiting(1, "laptop", 1),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    pair(registry.as_ref(), &paired, at(5)).await;
    assert_eq!(
        take(registry.as_ref(), &laptop, at(10)).await,
        Some(Err(IntakeRefusal::Registered))
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await,
        IntakeRead::default()
    );
}

/// A machine a person removed on this hub doesn't wait again: under its ID
/// with the key its tombstone holds it is told it was removed; under its
/// ID with another key, or with its key under a fresh ID, it is refused.
/// The tombstones are read in the take's own step, so a removal kept after
/// the machine's proof was read is seen (plan review 2).
async fn a_removed_id_or_key_does_not_wait(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(paired), Some(other_key), Some(fresh)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        key(77),
        waiting(7, "laptop", 7),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    pair(registry.as_ref(), &paired, at(5)).await;
    approve(registry.as_ref(), &paired, at(6)).await;
    assert!(remove(registry.as_ref(), &paired, at(7)).await.is_some());
    let same = IntakeRequest {
        agent_id: paired.agent_id,
        key: paired.agent_key,
        ..fresh.clone()
    };
    assert_eq!(
        take(registry.as_ref(), &same, at(10)).await,
        Some(Err(IntakeRefusal::Removed { this_key: true }))
    );
    let another = IntakeRequest {
        key: other_key,
        ..same.clone()
    };
    assert_eq!(
        take(registry.as_ref(), &another, at(10)).await,
        Some(Err(IntakeRefusal::Removed { this_key: false }))
    );
    let removed_key = IntakeRequest {
        key: paired.agent_key,
        ..fresh
    };
    assert_eq!(
        take(registry.as_ref(), &removed_key, at(10)).await,
        Some(Err(IntakeRefusal::Removed { this_key: false }))
    );
    assert_eq!(
        listed(registry.as_ref(), at(10)).await,
        IntakeRead::default()
    );
}

/// The intake is listed oldest first, without the entries that lapsed, and
/// says how many it couldn't read.
async fn the_intake_is_listed_oldest_first_without_the_lapsed(harness: &dyn AgentRegistryHarness) {
    let (Some(old), Some(newer), Some(newest)) = (
        waiting(1, "old", 1),
        waiting(2, "newer", 2),
        waiting(3, "newest", 3),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    take(registry.as_ref(), &newest, at(30)).await;
    take(registry.as_ref(), &old, at(10)).await;
    take(registry.as_ref(), &newer, at(20)).await;
    assert_eq!(
        listed(registry.as_ref(), at(30)).await.entries,
        [
            entered(&old, at(10)),
            entered(&newer, at(20)),
            entered(&newest, at(30))
        ]
    );
    assert_eq!(
        listed(registry.as_ref(), at(10) + PENDING_LIFE)
            .await
            .entries,
        [entered(&newer, at(20)), entered(&newest, at(30))]
    );
    harness.plant_unreadable_intake(at(25)).await;
    assert_eq!(
        listed(registry.as_ref(), at(30)).await,
        IntakeRead {
            entries: vec![
                entered(&old, at(10)),
                entered(&newer, at(20)),
                entered(&newest, at(30))
            ],
            unreadable: 1,
        }
    );
    let lapse = at(25) + PENDING_LIFE;
    assert_eq!(
        listed(registry.as_ref(), lapse - SignedDuration::from_millis(1))
            .await
            .unreadable,
        1,
        "a moment before it lapses"
    );
    assert_eq!(
        listed(registry.as_ref(), lapse).await,
        IntakeRead {
            entries: vec![entered(&newest, at(30))],
            unreadable: 0,
        },
        "listed without the lapsed, though none was dropped"
    );
}

/// An entry that can't be read holds its place toward the bound, never
/// frees one, and lapses by when it began waiting, which drops it.
async fn an_unreadable_entry_holds_a_place_until_it_lapses(harness: &dyn AgentRegistryHarness) {
    let Ok(limit) = u8::try_from(INTAKE_LIMIT) else {
        return;
    };
    let machines: Vec<IntakeRequest> = (1..=limit)
        .filter_map(|n| waiting(n, &format!("machine-{n}"), u32::from(n)))
        .collect();
    let registry = harness.empty().await;
    harness.plant_unreadable_intake(at(0)).await;
    let (last, first) = match machines.split_last() {
        Some(split) => split,
        None => return,
    };
    for one in first {
        assert!(matches!(
            take(registry.as_ref(), one, at(10)).await,
            Some(Ok(Intake::Entered(_)))
        ));
    }
    assert_eq!(
        take(registry.as_ref(), last, at(20)).await,
        Some(Err(IntakeRefusal::Full)),
        "the unreadable entry holds the twentieth place"
    );
    let lapse = at(0) + PENDING_LIFE;
    assert_eq!(
        taken(registry.as_ref(), last, lapse).await,
        Some(IntakeTaken {
            lapsed: IntakeRead {
                entries: vec![],
                unreadable: 1,
            },
            decided: Ok(Intake::Entered(entered(last, lapse))),
        }),
        "an entry it can't read is dropped unread, and frees its place"
    );
    assert_eq!(listed(registry.as_ref(), lapse).await.unreadable, 0);
}

/// An entry that can't be read under the machine's own ID and key refuses
/// that machine until it lapses, and is never replaced by it: the hub
/// can't tell the machine from a copy by a fingerprint it can't read. The
/// machine isn't told the list is full for its own row, which still holds
/// a place for the others.
async fn an_unreadable_entry_under_its_own_id_and_key_refuses_the_machine(
    harness: &dyn AgentRegistryHarness,
) {
    let Ok(before) = u8::try_from(INTAKE_LIMIT - 1) else {
        return;
    };
    let others: Vec<IntakeRequest> = (1..=before)
        .filter_map(|n| waiting(n, &format!("machine-{n}"), u32::from(n)))
        .collect();
    let (Some(laptop), Some(late), Some(other_key), Some(other_name)) = (
        waiting(50, "laptop", 50),
        waiting(60, "late", 60),
        key(77),
        hostname("stranger"),
    ) else {
        return;
    };
    // Another machine waits under the laptop's ID with a key of its own.
    let stranger = IntakeRequest {
        key: other_key,
        hostname: other_name,
        ..laptop.clone()
    };
    let registry = harness.empty().await;
    harness
        .plant_unreadable_intake_under(laptop.agent_id, laptop.key, at(0))
        .await;
    assert!(matches!(
        take(registry.as_ref(), &stranger, at(1)).await,
        Some(Ok(Intake::Entered(_)))
    ));
    assert_eq!(
        take(registry.as_ref(), &laptop, at(5)).await,
        Some(Err(IntakeRefusal::Unreadable)),
        "in a list with room"
    );
    for one in others.iter().skip(1) {
        take(registry.as_ref(), one, at(10)).await;
    }
    assert_eq!(
        take(registry.as_ref(), &laptop, at(20)).await,
        Some(Err(IntakeRefusal::Unreadable)),
        "not full for its own row"
    );
    assert_eq!(
        take(registry.as_ref(), &late, at(20)).await,
        Some(Err(IntakeRefusal::Full)),
        "its row holds a place for the others"
    );
    assert_eq!(
        listed(registry.as_ref(), at(20)).await.unreadable,
        1,
        "its row isn't replaced"
    );
    let lapse = at(0) + PENDING_LIFE;
    assert_eq!(
        take(registry.as_ref(), &laptop, lapse).await,
        Some(Ok(Intake::Entered(entered(&laptop, lapse)))),
        "once its row lapsed"
    );
}

/// An entry that can't be read, lapsed or not, leaves a registered
/// machine's proof, a token pairing, an approval, a removal, the agents
/// listed and the registry's own lapse answering as they would without it
/// (plan review 1).
async fn an_unreadable_entry_leaves_the_registry_as_it_was(harness: &dyn AgentRegistryHarness) {
    for entered_at in [at(0) - PENDING_LIFE - PENDING_LIFE, at(0)] {
        let (Some(first), Some(second), Some(nas), Some(laptop)) = (
            token(1, 0),
            token(2, 0),
            request(1, 1, "nas"),
            request(2, 2, "laptop"),
        ) else {
            return;
        };
        let registry = harness.empty().await;
        harness.plant_unreadable_intake(entered_at).await;
        add(registry.as_ref(), &first).await;
        add(registry.as_ref(), &second).await;
        assert!(
            matches!(
                pair(registry.as_ref(), &nas, at(5)).await,
                Some(Ok(Pairing::New(_)))
            ),
            "a token pairing pairs"
        );
        let approved = approve(registry.as_ref(), &nas, at(6)).await;
        assert!(matches!(approved, Some(Ok(_))), "approved: {approved:?}");
        let proof = ProofRequest {
            agent_id: nas.agent_id,
            agent_key: nas.agent_key,
            kind: nas.kind,
            counter: 50,
        };
        let proved = ok(registry.take_proof(&proof, at(7)).await, "proving");
        assert!(matches!(proved, Some(Ok(_))), "proved: {proved:?}");
        pair(registry.as_ref(), &laptop, at(8)).await;
        let listed_agents: Vec<AgentRecord> = agents(registry.as_ref()).await;
        assert_eq!(
            listed_agents
                .iter()
                .map(|agent| agent.agent_id)
                .collect::<Vec<_>>(),
            [nas.agent_id, laptop.agent_id]
        );
        assert!(matches!(
            listed_agents.first().map(|agent| agent.status),
            Some(AgentStatus::Approved { .. })
        ));
        let lapsed = ok(
            registry.drop_lapsed(at(8) + PENDING_LIFE).await,
            "dropping lapsed agents",
        );
        assert_eq!(
            lapsed.map(|lapsed| lapsed.len()),
            Some(1),
            "the waiting laptop lapses"
        );
        let removed = remove(registry.as_ref(), &nas, at(9)).await;
        assert!(matches!(removed, Some(Ok(_))), "removed: {removed:?}");
    }
}

/// A token pairing under a waiting machine's ID drops every entry under
/// that ID, whatever its key, in the pairing's own step; entries under
/// other IDs stay.
async fn a_token_pairing_drops_the_entries_under_its_id(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(paired), Some(own), Some(other_key), Some(nas)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        waiting(1, "laptop", 1),
        key(77),
        waiting(2, "nas", 2),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    let stranger = IntakeRequest {
        key: other_key,
        from: IntakeFrom::Proxied,
        ..own.clone()
    };
    take(registry.as_ref(), &own, at(1)).await;
    take(registry.as_ref(), &stranger, at(2)).await;
    take(registry.as_ref(), &nas, at(3)).await;
    let Some(summary) =
        alias("left").map(|left| domain::fleet::PairingSummary::new(vec![], false, vec![left]))
    else {
        return;
    };
    for entry in [&own, &stranger, &nas] {
        ok(
            registry
                .record_intake_summary(entry.agent_id, &entry.key, &summary)
                .await,
            "recording a waiting machine's summary",
        );
    }
    add(registry.as_ref(), &spent).await;
    assert!(matches!(
        pair(registry.as_ref(), &paired, at(5)).await,
        Some(Ok(Pairing::New(_)))
    ));
    assert_eq!(
        listed(registry.as_ref(), at(5)).await.entries,
        [entered(&nas, at(3))]
    );
    assert_eq!(
        ok(registry.summaries().await, "listing summaries"),
        Some(vec![(nas.agent_id, nas.key, summary)])
    );
}

/// A machine waiting, its entry read or not, makes the registry used, so
/// `hub-recover` never takes the kit's path over it (decision 185).
async fn a_waiting_machine_makes_the_registry_used(harness: &dyn AgentRegistryHarness) {
    let Some(laptop) = waiting(1, "laptop", 1) else {
        return;
    };
    let registry = harness.empty().await;
    assert_eq!(used(registry.as_ref()).await, Some(false));
    take(registry.as_ref(), &laptop, at(1)).await;
    assert_eq!(
        used(registry.as_ref()).await,
        Some(true),
        "a waiting machine"
    );
    let registry = harness.empty().await;
    harness.plant_unreadable_intake(at(1)).await;
    assert_eq!(
        used(registry.as_ref()).await,
        Some(true),
        "an entry it can't read"
    );
}

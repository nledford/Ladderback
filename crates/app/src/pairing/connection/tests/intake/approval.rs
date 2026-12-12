//! Tests of a person's approval or rejection of a machine waiting after a
//! recovery from the Recovery Kit (§16, decision 185): it is approved or
//! dropped through the same paths as a paired machine, by its machine ID
//! and key; an approval drops the others under its name or ID, and a
//! rejection keeps no tombstone.

use domain::fleet::{ApprovalRefused, IntakeFlags, Removal, RemovalRefused};

use super::*;
use crate::pairing::{NamedForApproval, RemovalAsk};

/// Machine `n` waiting under `hostname`, from its own address, on a
/// connection numbered `n`.
async fn waits_as(hub: &Hub, n: u8, hostname: &str) {
    let proving = Proving::opened(hub, agent_id(u128::from(n)), n).await;
    let hello = domain::fleet::Hello {
        hostname: Hostname::parse(hostname).unwrap(),
        ..hello(n)
    };
    let answer = proving
        .welcome_waiting(hub, &machine_seed(n), from(n), &hello)
        .await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{hostname} waits: {answer:?}"
    );
}

/// The record a person sees in the row of machine `n` waiting: its machine
/// ID and key.
fn row(n: u8) -> AgentRecord {
    AgentRecord {
        agent_id: agent_id(u128::from(n)),
        key: agent_key(&machine_seed(n)),
        hostname: hostname(u128::from(n)),
        status: AgentStatus::Pending {
            since: Timestamp::UNIX_EPOCH,
        },
        counter: 0,
        last_seen: Timestamp::UNIX_EPOCH,
        zone: None,
        version: None,
    }
}

/// The lines the hub's pairing logged at `level` since this was last asked.
fn logged(level: log::Level) -> Vec<String> {
    crate::test_log::logged_by("app::pairing")
        .into_iter()
        .filter(|(at, _)| *at == level)
        .map(|(_, line)| line)
        .collect()
}

/// A person approves a waiting machine by its machine ID and key: it is
/// approved now in the registry, logged and told as any approval is, it no
/// longer waits, and its next proof takes the registry's path.
#[tokio::test]
async fn an_approved_machine_is_registered_logged_told_and_proves_as_registered() {
    let (hub, told) = waiting_hub().await;
    waits_as(&hub, 1, "laptop").await;
    told.taken();
    crate::test_log::capture_the_log();
    let approved = hub.pairing.approve(&row(1)).await.unwrap();
    let Ok(record) = approved else {
        panic!("approved: {approved:?}");
    };
    assert_eq!(
        (record.agent_id, record.key, record.hostname.as_str()),
        (agent_id(1), agent_key(&machine_seed(1)), "laptop")
    );
    assert_eq!(
        record.status,
        AgentStatus::Approved {
            at: hub.clock.now()
        }
    );
    assert_eq!(
        hub.registry.agent(agent_id(1)).await.unwrap(),
        Some(record.clone())
    );
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
    assert!(
        told.taken().iter().any(|event| matches!(
            event,
            api::UiEvent::MachineApproved { machine, .. }
                if *machine == agent_id(1).as_uuid().to_string()
        )),
        "the browsers are told"
    );
    assert!(
        logged(log::Level::Info)
            .iter()
            .any(|line| line.contains("laptop")),
        "the approval is logged"
    );
    let proving = Proving::opened(&hub, agent_id(1), 9).await;
    let seed = machine_seed(1);
    assert!(
        matches!(
            proving.prove(&hub, &seed, &seed).await,
            ProofAnswer::Proved(_)
        ),
        "its next proof takes the registry's path"
    );
}

/// Approving one waiting machine drops the others waiting under its name
/// or its machine ID, and logs each by its machine ID; one under neither
/// stays.
#[tokio::test]
async fn an_approval_drops_the_others_under_its_name_or_id_and_logs_each() {
    let (hub, _) = waiting_hub().await;
    waits_as(&hub, 1, "laptop").await;
    waits_as(&hub, 2, "Laptop").await;
    waits_as(&hub, 3, "nas").await;
    // A stranger under the laptop's machine ID with a key of its own.
    let twin = Proving::opened(&hub, agent_id(1), 4).await;
    let answer = twin
        .welcome_waiting(&hub, &machine_seed(4), from(4), &hello(4))
        .await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "{answer:?}"
    );
    crate::test_log::capture_the_log();
    let approved = hub.pairing.approve(&row(1)).await.unwrap();
    assert!(approved.is_ok(), "{approved:?}");
    let left = hub.registry.intake(hub.clock.now()).await.unwrap().entries;
    assert_eq!(
        left.iter().map(|entry| entry.agent_id).collect::<Vec<_>>(),
        [agent_id(3)]
    );
    let lines = logged(log::Level::Info)
        .into_iter()
        .chain(logged(log::Level::Warn))
        .collect::<Vec<_>>();
    for dropped in [agent_id(2), agent_id(1)] {
        let id = dropped.as_uuid().to_string();
        assert!(
            lines.iter().filter(|line| line.contains(&id)).count() >= 1,
            "{id} dropped and logged: {lines:?}"
        );
    }
}

/// A person rejects or removes a waiting machine by its machine ID and
/// key: it is dropped with no tombstone, the browsers are told it left,
/// and the answer is the entry dropped; nothing waiting under that key is
/// unknown.
#[tokio::test]
async fn a_rejection_or_removal_of_a_waiting_machine_drops_it_with_no_tombstone() {
    let (hub, told) = waiting_hub().await;
    waits_as(&hub, 1, "laptop").await;
    waits_as(&hub, 2, "nas").await;
    told.taken();
    let other_key = RemovalAsk {
        agent_id: agent_id(1),
        agent_key: agent_key(&machine_seed(9)),
        leaving: Leaving::Rejected,
        beyond_loopback: false,
    };
    assert_eq!(
        hub.pairing.remove_asked(other_key).await,
        Ok(Err(RemovalRefused::Unknown))
    );
    crate::test_log::capture_the_log();
    for (n, leaving) in [(1, Leaving::Rejected), (2, Leaving::Removed)] {
        let ask = RemovalAsk {
            agent_id: agent_id(u128::from(n)),
            agent_key: agent_key(&machine_seed(n)),
            leaving,
            beyond_loopback: false,
        };
        let removed = hub.pairing.remove_asked(ask).await;
        let Ok(Ok(Removal::Dropped(entry))) = removed else {
            panic!("dropped: {removed:?}");
        };
        assert_eq!(
            (entry.agent_id, entry.key),
            (agent_id(u128::from(n)), agent_key(&machine_seed(n)))
        );
        let id = entry.agent_id.as_uuid().to_string();
        let fingerprint = domain::fleet::Fingerprint::of_key(&entry.key).to_string();
        let lines = logged(log::Level::Info);
        assert!(
            lines.iter().any(|line| line.contains(&id)
                && line.contains(&fingerprint)
                && line.contains("keeps no tombstone")),
            "the rejection is logged: {lines:?}"
        );
        assert_eq!(
            hub.registry
                .tombstone(agent_id(u128::from(n)))
                .await
                .unwrap(),
            None
        );
        assert!(
            told.taken().iter().any(|event| matches!(
                event,
                api::UiEvent::MachineRemoved { machine, .. }
                    if *machine == agent_id(u128::from(n)).as_uuid().to_string()
            )),
            "the browsers are told it left"
        );
    }
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
}

/// The hub lists each waiting machine after the registered ones, pending
/// since it began waiting, with its flags; its pending list holds them
/// too.
#[tokio::test]
async fn the_hub_lists_the_waiting_machines_after_the_registered_ones_with_their_flags() {
    let (hub, _) = waiting_hub().await;
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        status: AgentStatus::Approved { at: now },
        ..row(5)
    });
    waits_as(&hub, 1, "laptop").await;
    waits_as(&hub, 2, "LAPTOP").await;
    waits_as(&hub, 3, "nas").await;
    waits_as(&hub, 6, "n\u{430}s").await;
    let listed = hub.pairing.agents().await.unwrap();
    let rows: Vec<(AgentId, Option<IntakeFlags>)> = listed
        .iter()
        .map(|listed| (listed.record.agent_id, listed.intake.clone()))
        .collect();
    let shared = IntakeFlags {
        shares_name: true,
        shares_id: false,
        looks_like: None,
    };
    assert_eq!(
        rows,
        [
            (agent_id(5), None),
            (agent_id(1), Some(shared.clone())),
            (agent_id(2), Some(shared)),
            (agent_id(3), Some(IntakeFlags::default())),
            (agent_id(6), Some(IntakeFlags::default())),
        ]
    );
    // The lookalike a waiting machine is flagged with is listed where a
    // pending agent's is, for the page to show as it does a pending one's.
    let looks_like: Vec<Option<AgentId>> = listed
        .iter()
        .map(|listed| listed.looks_like.as_ref().map(|like| like.agent_id))
        .collect();
    assert_eq!(
        looks_like,
        [None, None, None, Some(agent_id(6)), Some(agent_id(3))]
    );
    let nas = listed
        .get(4)
        .and_then(|listed| listed.looks_like.as_ref())
        .expect("the lookalike's flag");
    assert_eq!((nas.hostname.as_str(), nas.last_seen), ("nas", now));
    let waiting = listed.get(1).expect("the laptop's row");
    assert_eq!(waiting.record.status, AgentStatus::Pending { since: now });
    assert_eq!(waiting.record.key, agent_key(&machine_seed(1)));
    let pending: Vec<AgentId> = hub
        .pairing
        .pending()
        .await
        .unwrap()
        .iter()
        .map(|record| record.agent_id)
        .collect();
    assert_eq!(
        pending,
        [agent_id(1), agent_id(2), agent_id(3), agent_id(6)]
    );
}

/// A machine paired with a token and still pending isn't flagged against
/// a machine waiting after the recovery whose name looks like its own: its
/// token vouched for it. The waiting machine is flagged with it.
#[tokio::test]
async fn a_pending_machine_is_not_flagged_against_a_waiting_lookalike() {
    let (hub, _) = waiting_hub().await;
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        hostname: Hostname::parse("desk").unwrap(),
        status: AgentStatus::Pending { since: now },
        ..row(7)
    });
    waits_as(&hub, 8, "d\u{435}sk").await;
    let listed = hub.pairing.agents().await.unwrap();
    let looks_like: Vec<(AgentId, Option<AgentId>)> = listed
        .iter()
        .map(|listed| {
            let like = listed.looks_like.as_ref().map(|like| like.agent_id);
            (listed.record.agent_id, like)
        })
        .collect();
    assert_eq!(
        looks_like,
        [(agent_id(7), None), (agent_id(8), Some(agent_id(7)))]
    );
}

/// At the terminal a name finds the registered machine first, else the
/// one machine waiting under it, as the agent it would become; two waiting
/// under it are told apart only on the hub's page.
#[tokio::test]
async fn a_name_at_the_terminal_finds_one_machine_or_says_it_is_shared() {
    let (hub, _) = waiting_hub().await;
    waits_as(&hub, 1, "laptop").await;
    waits_as(&hub, 2, "Laptop").await;
    waits_as(&hub, 3, "nas").await;
    let named = |name: &str| {
        let pairing = hub.pairing.clone();
        let name = Hostname::parse(name).unwrap();
        async move { pairing.named_for_approval(&name).await.unwrap() }
    };
    assert_eq!(named("LAPTOP").await, NamedForApproval::Shared);
    assert_eq!(named("desktop").await, NamedForApproval::Nobody);
    let NamedForApproval::One(nas) = named("nas").await else {
        panic!("the NAS waits alone under its name");
    };
    assert_eq!(
        (nas.agent_id, nas.key, nas.is_pending()),
        (agent_id(3), agent_key(&machine_seed(3)), true)
    );
    let now = hub.clock.now();
    hub.registry.hold(AgentRecord {
        hostname: Hostname::parse("desktop").unwrap(),
        status: AgentStatus::Approved { at: now },
        ..row(6)
    });
    let NamedForApproval::One(desktop) = named("desktop").await else {
        panic!("the registered desktop");
    };
    assert_eq!(desktop.agent_id, agent_id(6));
    // A machine waits under the approved desktop's name: the name finds
    // it, and its approval is refused naming the desktop.
    waits_as(&hub, 7, "Desktop").await;
    let NamedForApproval::One(waiting) = named("desktop").await else {
        panic!("the machine waiting under the approved desktop's name");
    };
    assert_eq!(
        (waiting.agent_id, waiting.key, waiting.is_pending()),
        (agent_id(7), agent_key(&machine_seed(7)), true)
    );
    let refused = hub.pairing.approve(&waiting).await.unwrap();
    assert!(
        matches!(
            &refused,
            Err(ApprovalRefused::HostnameTaken { holder, .. }) if holder.as_str() == "desktop"
        ),
        "{refused:?}"
    );
    // A pending machine holds the name alone, then a machine waits under
    // it too: the terminal can't tell which the person means.
    hub.registry.hold(AgentRecord {
        hostname: Hostname::parse("server").unwrap(),
        status: AgentStatus::Pending { since: now },
        ..row(8)
    });
    let NamedForApproval::One(server) = named("server").await else {
        panic!("the pending server");
    };
    assert_eq!(server.agent_id, agent_id(8));
    waits_as(&hub, 9, "server").await;
    assert_eq!(named("server").await, NamedForApproval::Shared);
}

/// The hub warns of the entries it can't read as it lists the waiting
/// machines once for each count: a page reading the list again and again
/// warns no more until the count changes.
#[tokio::test]
async fn unreadable_entries_are_warned_of_once_for_each_count() {
    let (hub, _) = waiting_hub().await;
    let now = hub.clock.now();
    hub.registry.plant_unreadable_intake(now);
    crate::test_log::capture_the_log();
    let warned = || {
        logged(log::Level::Warn)
            .into_iter()
            .filter(|line| line.contains("can't read"))
            .collect::<Vec<_>>()
    };
    hub.pairing.agents().await.unwrap();
    hub.pairing.agents().await.unwrap();
    hub.pairing.pending().await.unwrap();
    let once = warned();
    assert!(
        matches!(once.as_slice(), [line] if line.contains("can't read 1 entries")),
        "{once:?}"
    );
    hub.registry.plant_unreadable_intake(now);
    hub.pairing.agents().await.unwrap();
    hub.pairing.agents().await.unwrap();
    let again = warned();
    assert!(
        matches!(again.as_slice(), [line] if line.contains("can't read 2 entries")),
        "{again:?}"
    );
}

/// A machine waiting under the machine ID of a pending machine registered
/// under another key and name, as a pairing landing between its proof and
/// its entry leaves it: approving it by its name approves nothing, drops
/// it, and leaves the registered machine as it was.
#[tokio::test]
async fn approving_a_waiting_machine_never_approves_another_key_under_its_id() {
    let (hub, _) = waiting_hub().await;
    waits_as(&hub, 1, "laptop").await;
    let desktop = AgentRecord {
        key: agent_key(&machine_seed(5)),
        hostname: Hostname::parse("desktop").unwrap(),
        status: AgentStatus::Pending {
            since: hub.clock.now(),
        },
        ..row(1)
    };
    hub.registry.hold(desktop.clone());
    let NamedForApproval::One(laptop) = hub
        .pairing
        .named_for_approval(&Hostname::parse("laptop").unwrap())
        .await
        .unwrap()
    else {
        panic!("the laptop waits alone under its name");
    };
    assert_eq!(laptop.key, agent_key(&machine_seed(1)));
    assert_eq!(
        hub.pairing.approve(&laptop).await,
        Ok(Err(ApprovalRefused::Unknown))
    );
    assert_eq!(
        hub.registry.agent(agent_id(1)).await.unwrap(),
        Some(desktop)
    );
    assert_eq!(
        hub.registry.intake(hub.clock.now()).await.unwrap().entries,
        []
    );
}

//! Tests of what a machine's `Hello` says pairing changes on it (#2218),
//! as the hub keeps, lists and tells it, of a paired machine and of one
//! waiting after a recovery from the Recovery Kit.

use domain::RepositoryAlias;
use domain::fleet::PairingSummary;

use super::*;

/// The summary of a machine that maintains `name` itself.
fn maintaining(name: &str) -> PairingSummary {
    PairingSummary::new(vec![RepositoryAlias::parse(name).unwrap()], true, vec![])
}

/// How many times the hub told its browsers that machine 1 was noted, since
/// this was last asked.
fn noted(told: &Told) -> usize {
    let noted = api::UiEvent::MachineNoted {
        machine: agent_id(1).as_uuid().to_string(),
    };
    told.taken()
        .into_iter()
        .filter(|event| *event == noted)
        .count()
}

/// What each `Hello` of a machine says in turn, and whether the browsers
/// are told of it, so an open page reads the list again.
fn said_in_turn() -> [(Option<PairingSummary>, usize); 6] {
    [
        (None, 0),
        (Some(maintaining("photos")), 1),
        (Some(maintaining("photos")), 0),
        (Some(maintaining("docs")), 1),
        (None, 1),
        (None, 0),
    ]
}

/// A paired machine's `Hello` that changes what the hub keeps of what
/// pairing changes on it tells the browsers, its first after a pairing
/// among them; one that says the same doesn't, and one that says nothing
/// clears it.
#[tokio::test]
async fn a_paired_machine_that_says_otherwise_is_told_to_the_browsers() {
    let told = Arc::new(Told::default());
    let hub = hub_with(1, |pairing| pairing.with_events(told.clone()));
    let identity = paired(&hub, 1).await;
    for (summary, times) in said_in_turn() {
        let connector = Arc::new(LoopbackHubConnector::to(hub.pairing.clone()));
        connecting(identity.clone(), connector)
            .connect_with_summary(agent_id(1), hostname(1), None, summary.clone())
            .await
            .unwrap();
        assert_eq!(noted(&told), times, "{summary:?}");
        // This build's machine asks first, and its pin holds no consent
        // (#2220).
        let kept = summary.map(|summary| PairingSummary {
            hub_commands: false,
            ..summary.with_consent(true)
        });
        assert_eq!(hub.pairing.agents().await.unwrap()[0].summary, kept);
    }
}

/// Machine `n` under the machine ID of `id` waits, its `Hello` saying
/// `summary`.
async fn waits_saying(hub: &Hub, id: u128, n: u8, summary: Option<PairingSummary>) {
    let proving = Proving::opened(hub, agent_id(id), n).await;
    let hello = domain::fleet::Hello {
        summary,
        ..hello(n)
    };
    let answer = proving
        .welcome_waiting(hub, &machine_seed(n), from(n), &hello)
        .await;
    assert!(
        matches!(answer, Ok(HelloAnswer::Welcome { .. })),
        "machine {n} waits: {answer:?}"
    );
}

/// A waiting machine's `Hello` tells the browsers as a paired machine's
/// does.
#[tokio::test]
async fn a_waiting_machine_that_says_otherwise_is_told_to_the_browsers() {
    let (hub, told) = waiting_hub().await;
    for (summary, times) in said_in_turn() {
        waits_saying(&hub, 1, 1, summary.clone()).await;
        assert_eq!(noted(&told), times, "{summary:?}");
        assert_eq!(hub.pairing.agents().await.unwrap()[0].summary, summary);
    }
}

/// Each machine is listed, and approved, on what it said itself: neither
/// another under its machine ID nor another under its key.
#[tokio::test]
async fn machines_that_share_an_id_or_a_key_are_listed_with_their_own() {
    let (hub, _) = waiting_hub().await;
    waits_saying(&hub, 1, 1, Some(maintaining("photos"))).await;
    waits_saying(&hub, 1, 2, None).await;
    hub.registry.hold(AgentRecord {
        agent_id: agent_id(3),
        key: agent_key(&machine_seed(1)),
        hostname: hostname(3),
        status: AgentStatus::Approved {
            at: hub.clock.now(),
        },
        counter: 1,
        last_seen: hub.clock.now(),
        zone: None,
        version: None,
    });
    let listed = hub.pairing.agents().await.unwrap();
    assert_eq!(listed.len(), 3, "{listed:?}");
    for agent in listed {
        let own =
            agent.record.agent_id == agent_id(1) && agent.record.key == agent_key(&machine_seed(1));
        let said = own.then(|| maintaining("photos"));
        assert_eq!(agent.summary, said, "{:?}", agent.record);
        assert_eq!(
            hub.pairing.summary_of(&agent.record).await.unwrap(),
            said,
            "{:?}",
            agent.record
        );
    }
}

/// A summary this build can't read shows as none on its own row, the log
/// says so once, by the machine's ID alone, and every other machine is
/// listed and approved on its own.
#[tokio::test]
async fn an_unreadable_summary_is_none_on_its_row_and_logged_once() {
    let (hub, _) = waiting_hub().await;
    waits_saying(&hub, 1, 1, Some(maintaining("photos"))).await;
    waits_saying(&hub, 2, 2, Some(maintaining("docs"))).await;
    hub.registry
        .plant_unreadable_summary(agent_id(1), agent_key(&machine_seed(1)));
    crate::test_log::capture_the_log();
    for _ in 0..2 {
        let listed = hub.pairing.agents().await.unwrap();
        let said: Vec<_> = listed.iter().map(|agent| agent.summary.clone()).collect();
        assert_eq!(said, [None, Some(maintaining("docs"))]);
        assert_eq!(
            hub.pairing.summary_of(&listed[0].record).await.unwrap(),
            None
        );
    }
    let logged = crate::test_log::logged_by("app::pairing");
    let id = agent_id(1).as_uuid().to_string();
    let lines: Vec<_> = logged
        .iter()
        .filter(|(level, line)| *level == log::Level::Warn && line.contains(&id))
        .collect();
    assert_eq!(lines.len(), 1, "{logged:?}");
}

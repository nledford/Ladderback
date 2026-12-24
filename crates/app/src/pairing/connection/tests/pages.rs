//! Tests of a machine's report to its hub in pages, and the hub's grants
//! that answer it in pages (#2213): nothing is decided or taken until the
//! last page is in, and a page out of place refuses the whole report.

use api::sync::{GrantsPayload, MAX_FRAME_BYTES};
use domain::RepositoryId;
use domain::fleet::{
    BindingKind, Connect, IntakeFrom, Shape, ShapesRead, release_kind, repos_kind,
};
use domain::maintenance::RepositoryReport;
use domain::planning::Maintenance;

use super::grants::take_grant_at;
use super::leases::numbered;
use super::*;
use crate::pairing::wire::{
    PageOf, agent_envelope_frame, connect_frame, hello_payload, proof_frame, read_repos,
    repos_payload,
};
use crate::pairing::{ChannelError, HubStep, PROTOCOL_ERROR};
use crate::ports::OwnershipRegistry as _;

/// The machine asks to maintain each of `ids` itself, and its listings
/// found no other machine's snapshots on any.
async fn maintaining(leasing: &Leasing, ids: &[RepositoryId]) {
    use std::collections::BTreeMap;

    use domain::planning::{
        AgentConfig, AgentSettings, GroupBy, Hooks, RepositoryConfig, RepositorySettings,
    };
    use domain::secrets::{SecretRef, SecretValue};

    use crate::ports::ConfigStore as _;

    let repositories = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let entry = RepositoryConfig {
                locations: Default::default(),
                id: Some(id.clone()),
                settings: RepositorySettings {
                    repository: format!("/srv/{n}"),
                    repo_hot: None,
                    password: SecretRef::Inline(SecretValue::new("demo-password")),
                    options: BTreeMap::new(),
                    options_hot: BTreeMap::new(),
                    options_cold: BTreeMap::new(),
                },
                maintenance: Maintenance::Local,
                group_by: GroupBy::default(),
                hooks: Hooks::default(),
                schedules: Default::default(),
            };
            (
                domain::RepositoryAlias::parse(&format!("local-{n}")).unwrap(),
                entry,
            )
        })
        .collect();
    let config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        Vec::new(),
    )
    .unwrap();
    leasing.configs.save(&config).await.unwrap();
    for id in ids {
        leasing
            .others
            .listed(id.clone(), agent_id(1), leasing.machine_clock.now(), &[]);
    }
}

fn first(count: u8) -> Vec<RepositoryId> {
    (0..count).map(numbered).collect()
}

/// The repositories the machine holds a lease on, by ID.
async fn held(leasing: &Leasing) -> Vec<RepositoryId> {
    leasing
        .leases
        .held()
        .await
        .unwrap()
        .into_iter()
        .map(|(repository, _)| repository)
        .collect()
}

/// The repositories of `ids` the hub holds a lease on now.
async fn hub_holds(leasing: &Leasing, ids: &[RepositoryId]) -> Vec<RepositoryId> {
    let now = leasing.hub.clock.now();
    let mut held = Vec::new();
    for id in ids {
        let ownership = leasing.owners.ownership(id).await.unwrap();
        if ownership.binding(now).is_some() {
            held.push(id.clone());
        }
    }
    held
}

/// Every frame the machine sent fits [`MAX_FRAME_BYTES`].
fn every_frame_fits(leasing: &Leasing) {
    for text in leasing.connector.sent() {
        assert!(text.len() <= MAX_FRAME_BYTES, "{} bytes", text.len());
    }
}

/// Claims of `ids`, each with no floor.
fn claims(ids: &[RepositoryId]) -> Vec<RepositoryReport> {
    ids.iter()
        .map(|id| RepositoryReport {
            repository: id.clone(),
            request: Maintenance::Local,
            holds_other_agents_snapshots: false,
            floor: None,
        })
        .collect()
}

fn page(page: usize, pages: usize) -> Option<PageOf> {
    Some(PageOf::new(page, pages).unwrap())
}

/// A report of more than one page is granted whole: the machine holds a
/// lease on every repository it asks to maintain, each page within a
/// frame.
#[tokio::test]
async fn a_report_past_nine_goes_in_pages_and_every_claim_is_granted() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    maintaining(&leasing, &first(12)).await;
    leasing.sync.sync_once().await.unwrap();
    assert_eq!(held(&leasing).await, first(12));
    assert_eq!(sent_of(&leasing.connector, &repos_kind()).len(), 2);
    every_frame_fits(&leasing);
}

/// A connection that ends once the hub has the first of two pages decides
/// nothing: neither the hub nor the machine holds a lease (I1).
#[tokio::test]
async fn i1_a_connection_ending_between_pages_changes_no_lease() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    maintaining(&leasing, &first(12)).await;
    leasing.connector.end_after_report_page(1);
    let _ended = leasing.sync.sync_once().await;
    assert_eq!(sent_of(&leasing.connector, &repos_kind()).len(), 1);
    assert_eq!(held(&leasing).await, []);
    assert_eq!(hub_holds(&leasing, &first(12)).await, []);
}

/// A connection that ends once the hub has the first of two pages leaves
/// the leases an earlier sync took as they were, on both sides (I1).
#[tokio::test]
async fn i1_a_connection_ending_between_pages_keeps_the_leases_held() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    maintaining(&leasing, &first(12)).await;
    leasing.sync.sync_once().await.unwrap();
    let before = leasing.leases.held().await.unwrap();
    let sent = sent_of(&leasing.connector, &repos_kind()).len();
    leasing.machine_clock.advance(SignedDuration::from_secs(60));
    leasing.hub.clock.advance(SignedDuration::from_secs(60));
    leasing.connector.end_after_report_page(1);
    let _ended = leasing.sync.sync_once().await;
    assert_eq!(sent_of(&leasing.connector, &repos_kind()).len(), sent + 1);
    assert_eq!(leasing.leases.held().await.unwrap(), before);
    assert_eq!(hub_holds(&leasing, &first(12)).await, first(12));
}

/// The hub's second grant page lost with its connection leaves the leases
/// an earlier sync took as they were: the machine got the first page alone
/// and took nothing from it (I1).
#[tokio::test]
async fn i1_a_grant_page_lost_keeps_the_leases_held() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    maintaining(&leasing, &first(30)).await;
    leasing.sync.sync_once().await.unwrap();
    // The hub's answer to 30 claims comes in 3 pages, every one delivered.
    assert_eq!(leasing.connector.grant_pages_delivered(), 3);
    let before = leasing.leases.held().await.unwrap();
    assert_eq!(held(&leasing).await, first(30));
    leasing.machine_clock.advance(SignedDuration::from_secs(60));
    leasing.hub.clock.advance(SignedDuration::from_secs(60));
    leasing.connector.lose_grant_pages_from(2);
    let _lost = leasing.sync.sync_once().await;
    assert_eq!(leasing.connector.grant_pages_delivered(), 1);
    assert_eq!(leasing.leases.held().await.unwrap(), before);
}

/// The hub refuses the whole report, closing `protocol-error` and
/// granting nothing, when the machine sends `messages`.
async fn refuses(messages: Vec<(WireName, Vec<u8>)>) {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    for (kind, payload) in messages {
        let _ = channel.send_as_is(kind, payload).await;
    }
    let heard = channel.receive_grants().await;
    assert!(
        matches!(
            &heard,
            Err(ChannelError::Link(LinkError::Closed { reason: Some(reason) }))
                if reason == PROTOCOL_ERROR
        ),
        "{heard:?}"
    );
    assert_eq!(hub_holds(&leasing, &first(12)).await, []);
}

/// A page before the one that comes next refuses the report.
#[tokio::test]
async fn the_hub_refuses_a_page_out_of_order() {
    refuses(vec![
        (repos_kind(), repos_payload(&claims(&first(3)), page(2, 2))),
        (repos_kind(), repos_payload(&claims(&first(3)), page(1, 2))),
    ])
    .await;
}

/// A page whose count isn't the first page's refuses the report.
#[tokio::test]
async fn the_hub_refuses_a_page_of_another_count() {
    let ids = first(6);
    refuses(vec![
        (repos_kind(), repos_payload(&claims(&ids[..3]), page(1, 2))),
        (repos_kind(), repos_payload(&claims(&ids[3..]), page(2, 3))),
    ])
    .await;
}

/// A page holding more claims than a page can, as a machine fills one,
/// refuses the report.
#[tokio::test]
async fn the_hub_refuses_a_page_larger_than_a_page_holds() {
    refuses(vec![(
        repos_kind(),
        repos_payload(&claims(&first(10)), page(1, 1)),
    )])
    .await;
}

/// Another message between a report's pages refuses the report.
#[tokio::test]
async fn the_hub_refuses_another_message_between_pages() {
    let ids = first(6);
    refuses(vec![
        (repos_kind(), repos_payload(&claims(&ids[..3]), page(1, 2))),
        (release_kind(), b"{}".to_vec()),
        (repos_kind(), repos_payload(&claims(&ids[3..]), page(2, 2))),
    ])
    .await;
}

/// A repository a page names again refuses the report.
#[tokio::test]
async fn the_hub_refuses_a_repository_named_on_two_pages() {
    let ids = first(6);
    refuses(vec![
        (repos_kind(), repos_payload(&claims(&ids[..4]), page(1, 2))),
        (repos_kind(), repos_payload(&claims(&ids[3..]), page(2, 2))),
    ])
    .await;
}

/// A hub that a recovery holds answers a report in pages with
/// `GrantsWithheld`, which the machine takes for the whole answer: it
/// holds no lease, and its sync goes on (decision 185).
#[tokio::test]
async fn i1_a_paged_report_to_a_held_hub_is_answered_withheld_whole() {
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let leasing = leasing_held(start, Some(domain::fleet::RecoveryHold::new(start))).await;
    maintaining(&leasing, &first(12)).await;
    leasing.sync.sync_once().await.unwrap();
    assert_eq!(sent_of(&leasing.connector, &repos_kind()).len(), 2);
    assert_eq!(held(&leasing).await, []);
    assert_eq!(hub_holds(&leasing, &first(12)).await, []);
}

/// A hub restored from an older copy hears a floor above its counter on
/// the second page of a report: it enters recovery mode, each frame within
/// [`MAX_FRAME_BYTES`] (#1525, decision 137).
#[tokio::test]
async fn i1_a_restored_hub_enters_recovery_mode_from_a_floor_on_a_later_page() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    // `photos` sorts after the ten others, so it goes on the second page.
    let mut ids = first(10);
    ids.push(photos());
    maintaining(&leasing, &ids).await;
    leasing.sync.sync_once().await.unwrap();
    let keys = leasing.hub.pairing.keys().await.unwrap();
    take_grant_at(&leasing, &keys, 5).await;
    assert!(!leasing.hub.pairing.recovering().await.unwrap());
    leasing.machine_clock.advance(SignedDuration::from_secs(60));
    leasing.hub.clock.advance(SignedDuration::from_secs(60));
    leasing.sync.sync_once().await.unwrap();
    assert!(leasing.hub.pairing.recovering().await.unwrap());
    let pages = sent_of(&leasing.connector, &repos_kind());
    let (last, page_of) = read_repos(pages.last().unwrap()).unwrap();
    assert_eq!(page_of, page(2, 2));
    assert!(
        last.iter()
            .any(|report| report.repository == photos() && report.floor.is_some()),
        "{last:?}"
    );
    every_frame_fits(&leasing);
}

/// A hub session with machine 1 driven to its `Welcome`, the machine's
/// `Hello` listing `reads`, and how that machine signs its message
/// numbered `sequence` of `kind` and `payload` into a frame.
async fn welcomed(
    leasing: &Leasing,
    reads: ShapesRead,
) -> (
    crate::pairing::HubSession,
    impl Fn(u64, WireName, Vec<u8>) -> AgentFrame,
) {
    welcomed_with_summary(leasing, reads, None).await
}

/// [`welcomed`], with `summary` in its `Hello`.
async fn welcomed_with_summary(
    leasing: &Leasing,
    reads: ShapesRead,
    summary: Option<domain::fleet::PairingSummary>,
) -> (
    crate::pairing::HubSession,
    impl Fn(u64, WireName, Vec<u8>) -> AgentFrame,
) {
    let hub = &leasing.hub;
    let seed = leasing
        .identity
        .seed(SeedFile::AgentKey)
        .await
        .unwrap()
        .unwrap();
    let mut session = hub
        .pairing
        .session(Some(LOOPBACK_EXPORTER), IntakeFrom::Proxied)
        .await
        .unwrap();
    let connect = Connect {
        agent_id: agent_id(1),
        agent_nonce: Nonce::from_bytes([3; KEY_BYTES]),
        binding_kind: BindingKind::TlsExporter,
        reads: ShapesRead::NONE,
    };
    let step = hub
        .pairing
        .step(&mut session, &connect_frame(&connect, None))
        .await;
    let HubStep::Reply(frame) = step else {
        panic!("a challenge: {step:?}");
    };
    let Ok(HubMessage::Challenge(challenge)) = hub_message(&frame) else {
        panic!("a challenge: {frame:?}");
    };
    let keys = hub.pairing.keys().await.unwrap();
    let binding = Binding::TlsExporter(LOOPBACK_EXPORTER);
    let proved = SignedMessage::AgentProof {
        hub_key: *keys.key(),
        agent_id: agent_id(1),
        agent_key: agent_key(&seed),
        agent_nonce: connect.agent_nonce,
        hub_nonce: challenge.hub_nonce,
        binding,
        counter: 40,
    };
    let proof = domain::fleet::Proof {
        counter: 40,
        agent_key: agent_key(&seed),
        agent_proof: FakeSigning.sign(&seed, &proved.to_bytes()).unwrap(),
    };
    let step = hub.pairing.step(&mut session, &proof_frame(&proof)).await;
    assert!(matches!(step, HubStep::Wait), "{step:?}");
    let signed = move |sequence: u64, kind: WireName, payload: Vec<u8>| {
        let said = SignedMessage::AgentMessage {
            hub_key: *keys.key(),
            agent_id: agent_id(1),
            agent_nonce: connect.agent_nonce,
            hub_nonce: challenge.hub_nonce,
            binding,
            sequence,
            kind: &kind,
            payload: PayloadDigest::of(&payload),
        };
        agent_envelope_frame(&domain::fleet::AgentEnvelope {
            signature: FakeSigning.sign(&seed, &said.to_bytes()).unwrap(),
            kind,
            seq: sequence,
            payload,
        })
    };
    let hello = hello_payload(&domain::fleet::Hello {
        agent_version: "0.5.0-agent".to_owned(),
        hostname: hostname(1),
        protocols: domain::fleet::PROTOCOLS,
        clock: EpochSeconds::from_seconds(1_800_000_000),
        zone: None,
        machine: None,
        outbox: None,
        accepts: None,
        old_hub_gone: None,
        held_after_leaving: None,
        reads,
        summary,
    });
    let step = hub
        .pairing
        .step(&mut session, &signed(1, hello_kind(), hello))
        .await;
    assert!(matches!(step, HubStep::Reply(_)), "a Welcome: {step:?}");
    (session, signed)
}

/// A paired machine's summary is kept as asking first only when its `Hello`
/// lists `consent`; one that doesn't, of an earlier release, has its
/// configuration's answer kept as it said it (#2220).
#[tokio::test]
async fn a_paired_machines_summary_asks_first_only_when_it_lists_consent() {
    for (reads, asks) in [
        (ShapesRead::NONE, false),
        (ShapesRead::of([Shape::Consent]), true),
    ] {
        let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
        let summary = domain::fleet::PairingSummary::new(vec![], true, vec![]);
        let (_session, _signed) =
            welcomed_with_summary(&leasing, reads, Some(summary.clone())).await;
        let listed = leasing.hub.pairing.agents().await.unwrap();
        let recorded = listed
            .iter()
            .find(|agent| agent.record.agent_id == agent_id(1))
            .unwrap();
        assert_eq!(
            leasing
                .hub
                .pairing
                .summary_of(&recorded.record)
                .await
                .unwrap(),
            Some(summary.with_consent(asks))
        );
    }
}

/// A report page that isn't the last gets no answer from the hub: it
/// waits for the rest, granting nothing until the last page is in.
#[tokio::test]
async fn a_report_page_before_the_last_gets_no_answer() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (mut session, signed) = welcomed(
        &leasing,
        ShapesRead::of([domain::fleet::Shape::PagedReports]),
    )
    .await;
    let ids = first(6);
    let step = leasing
        .hub
        .pairing
        .step(
            &mut session,
            &signed(
                2,
                repos_kind(),
                repos_payload(&claims(&ids[..3]), page(1, 2)),
            ),
        )
        .await;
    assert!(matches!(step, HubStep::Wait), "{step:?}");
    assert_eq!(hub_holds(&leasing, &ids).await, []);
}

/// A machine before pages, whose `Hello` lists no shapes, sends its report
/// as one message naming no page, and the hub answers with its grants as
/// one message naming no page; a report in pages after it is refused, as a
/// machine that doesn't read the hub's answer in pages has no reason to send
/// one, and that answer could be larger than a frame.
#[tokio::test]
async fn an_older_machines_single_unpaged_report_is_granted() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let hub = &leasing.hub;
    let (mut session, signed) = welcomed(&leasing, ShapesRead::NONE).await;
    let report = repos_payload(&claims(&first(9)), None);
    let step = hub
        .pairing
        .step(&mut session, &signed(2, repos_kind(), report))
        .await;
    let HubStep::Reply(frame) = step else {
        panic!("one answer: {step:?}");
    };
    let Ok(HubMessage::Signed(answer)) = hub_message(&frame) else {
        panic!("a signed answer: {frame:?}");
    };
    let grants = GrantsPayload::from_bytes(&answer.payload).unwrap();
    assert_eq!((grants.page, grants.pages), (None, None));
    assert_eq!(grants.grants.len(), 9);
    assert_eq!(hub_holds(&leasing, &first(9)).await, first(9));
    // A report in pages from a machine whose Hello lists no pages is refused.
    let step = hub
        .pairing
        .step(
            &mut session,
            &signed(
                3,
                repos_kind(),
                repos_payload(&claims(&first(3)), page(1, 2)),
            ),
        )
        .await;
    assert!(
        matches!(&step, HubStep::Close(reason) if reason.as_str() == PROTOCOL_ERROR),
        "{step:?}"
    );
}

/// Whether the hub's grant pages reach the machine rewritten, one flag a
/// rewrite: only the test of that rewrite sets its flag.
static REWRITING_GRANTS: [std::sync::atomic::AtomicBool; 3] = [
    std::sync::atomic::AtomicBool::new(false),
    std::sync::atomic::AtomicBool::new(false),
    std::sync::atomic::AtomicBool::new(false),
];

/// The first page of the hub's two grant pages comes as page 2 of 2.
const SECOND_FIRST: usize = 0;
/// The second page of the hub's two comes as page 2 of 3.
const ANOTHER_COUNT: usize = 1;
/// The second page of the hub's two comes with another generation.
const ANOTHER_GENERATION: usize = 2;

/// The hub's grant pages, while `REWRITING_GRANTS[HOW]` holds, rewritten
/// as `HOW` says and signed again with the hub's key, as a hub that
/// pages wrongly would send them.
fn grant_pages_rewritten<const HOW: usize>(forge: &Forge, frame: HubFrame) -> HubFrame {
    use std::sync::atomic::Ordering;

    let Ok(HubMessage::Signed(mut envelope)) = hub_message(&frame) else {
        return frame;
    };
    if envelope.kind != domain::fleet::grants_kind()
        || !REWRITING_GRANTS[HOW].load(Ordering::SeqCst)
    {
        return frame;
    }
    let mut fields: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&envelope.payload).unwrap();
    assert_eq!(fields["pages"], 2, "the hub's answer isn't two pages");
    let first = fields["page"] == 1;
    match HOW {
        SECOND_FIRST if first => {
            fields.insert("page".to_owned(), 2.into());
        }
        ANOTHER_COUNT if !first => {
            fields.insert("pages".to_owned(), 3.into());
        }
        ANOTHER_GENERATION if !first => {
            let generation = fields["generation"].as_u64().unwrap();
            fields.insert("generation".to_owned(), (generation + 1).into());
        }
        _ => return frame,
    }
    envelope.payload = serde_json::to_vec(&fields).unwrap();
    forge.sign(envelope)
}

/// The machine, which reports 20 claims in 3 pages, hears the hub's two
/// grant pages as `HOW` rewrites them: it refuses the answer out of turn,
/// with nothing taken, rather than read a part of it as the whole.
async fn grant_pages_out_of_turn<const HOW: usize>() {
    use std::sync::atomic::Ordering;

    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(Rewriting {
            hub: leasing.hub.pairing.clone(),
            hub_identity: leasing.hub.identity.clone(),
            rewrite: grant_pages_rewritten::<HOW>,
        }),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    REWRITING_GRANTS[HOW].store(true, Ordering::SeqCst);
    let ids = first(20);
    for (at, part) in ids.chunks(9).enumerate() {
        channel
            .send_as_is(repos_kind(), repos_payload(&claims(part), page(at + 1, 3)))
            .await
            .unwrap();
    }
    let heard =
        tokio::time::timeout(std::time::Duration::from_secs(5), channel.receive_grants()).await;
    assert!(
        matches!(heard, Ok(Err(ChannelError::OutOfTurn))),
        "{heard:?}"
    );
}

/// A report of 20 claims in 3 pages is answered in the hub's grant pages,
/// which the machine joins into one answer granting every claim.
#[tokio::test]
async fn the_machine_joins_the_hubs_grant_pages_into_one_answer() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let ids = first(20);
    for (at, part) in ids.chunks(9).enumerate() {
        channel
            .send_as_is(repos_kind(), repos_payload(&claims(part), page(at + 1, 3)))
            .await
            .unwrap();
    }
    let heard = channel.receive_grants().await;
    let Ok(crate::pairing::HubGrants::Granted(grants)) = heard else {
        panic!("{heard:?}");
    };
    let granted: Vec<_> = grants
        .grants
        .iter()
        .map(|grant| grant.repository.clone())
        .collect();
    assert_eq!(granted, ids);
}

/// The hub's second grant page coming first is refused out of turn:
/// the machine takes no part of the answer.
#[tokio::test]
async fn a_grant_page_before_the_first_refuses_the_answer() {
    grant_pages_out_of_turn::<SECOND_FIRST>().await;
}

/// A grant page of another count than the page before it is refused
/// out of turn.
#[tokio::test]
async fn a_grant_page_of_another_count_refuses_the_answer() {
    grant_pages_out_of_turn::<ANOTHER_COUNT>().await;
}

/// A grant page of another generation than the page before it is refused out of turn.
#[tokio::test]
async fn a_grant_page_of_another_generation_refuses_the_answer() {
    grant_pages_out_of_turn::<ANOTHER_GENERATION>().await;
}

/// Repositories the machine claimed and now reports as asking no lease,
/// with no floor, have no entry in the hub's answer, though the hub still
/// counts their leases until they run out: an answer names only the
/// report's claims, each no larger than a claim at its largest, so it
/// never needs more pages than the report it answers.
#[tokio::test]
async fn the_answer_names_no_lease_on_a_repository_no_longer_claimed() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    let (_, mut channel) = connecting(
        leasing.identity.clone(),
        Arc::new(LoopbackHubConnector::to(leasing.hub.pairing.clone())),
    )
    .connect_channel(agent_id(1), hostname(1), None, None)
    .await
    .unwrap();
    let ids = first(18);
    for (at, part) in ids.chunks(9).enumerate() {
        channel
            .send_as_is(repos_kind(), repos_payload(&claims(part), page(at + 1, 2)))
            .await
            .unwrap();
    }
    let heard = channel.receive_grants().await;
    let Ok(crate::pairing::HubGrants::Granted(granted)) = heard else {
        panic!("{heard:?}");
    };
    assert_eq!(granted.grants.len(), 18);
    let unclaimed: Vec<_> = claims(&ids)
        .into_iter()
        .map(|report| RepositoryReport {
            request: Maintenance::None,
            ..report
        })
        .collect();
    channel
        .send_as_is(repos_kind(), repos_payload(&unclaimed, page(1, 1)))
        .await
        .unwrap();
    let heard = channel.receive_grants().await;
    let Ok(crate::pairing::HubGrants::Granted(answer)) = heard else {
        panic!("{heard:?}");
    };
    assert!(
        answer.grants.is_empty() && answer.refused.is_empty() && answer.deferred.is_empty(),
        "{answer:?}"
    );
    assert_eq!(hub_holds(&leasing, &ids).await, ids);
}

/// A machine that uses no repository reports to a hub that reads pages as
/// one empty page, which the hub answers, so its sync goes on rather than
/// wait for an answer to a report it never sent.
#[tokio::test]
async fn a_report_of_nothing_goes_as_one_empty_page() {
    let leasing = leasing(Timestamp::from_second(1_800_000_000).unwrap()).await;
    maintaining(&leasing, &[]).await;
    leasing.sync.sync_once().await.unwrap();
    let sent: Vec<_> = sent_of(&leasing.connector, &repos_kind())
        .iter()
        .map(|payload| read_repos(payload).unwrap())
        .collect();
    assert_eq!(sent, [(Vec::new(), page(1, 1))]);
    assert_eq!(held(&leasing).await, []);
}

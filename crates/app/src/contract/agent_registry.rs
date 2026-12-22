//! The `AgentRegistry` contract (§7.1; §16, decision 120, "Pairing",
//! "Pending approval" and "The handshake"): the hub's agents and pairing
//! tokens, kept between its starts, and a pairing or a proof decided and
//! applied in one step.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use domain::fleet::{
    AgentRecord, AgentStatus, ApprovalRefused, BindingKind, Fingerprint, Hostname, KEY_BYTES,
    Leaving, MachineCheck, MachineFingerprint, MachineVersion, MachineZone, PENDING_LIFE,
    PENDING_LIMIT, PairRefusal, PairRequest, Pairing, PairingSummary, ProofRefusal, ProofRequest,
    PublicKey, RemovalRefused, SecondMachine, TokenRecord, TokenUse, Tombstone,
};
use domain::maintenance::{HeardOldHubGone, OldHubGone};
use domain::{AgentId, RepositoryAlias, Timestamp, Uuid};

use crate::ports::{Added, AgentRegistry};

mod intake;
mod intake_approval;
mod intake_approvals;

/// Opens a registry: a new, empty one, or the one before opened again on
/// the same place.
#[async_trait]
pub trait AgentRegistryHarness: Send + Sync {
    /// A registry that holds nothing yet.
    async fn empty(&self) -> Arc<dyn AgentRegistry>;
    /// The registry [`empty`](Self::empty) last gave, opened again, as
    /// after a restart of the hub.
    async fn reopened(&self) -> Arc<dyn AgentRegistry>;
    /// Keeps, in the registry [`empty`](Self::empty) last gave, an entry
    /// of the intake that can't be read, which began waiting at
    /// `entered_at`, as a damaged database holds (plan review 1).
    async fn plant_unreadable_intake(&self, entered_at: Timestamp);
    /// [`plant_unreadable_intake`](Self::plant_unreadable_intake), the
    /// entry kept under `agent_id` and `key`, as a damaged row of a machine
    /// waiting holds them.
    async fn plant_unreadable_intake_under(
        &self,
        agent_id: AgentId,
        key: PublicKey,
        entered_at: Timestamp,
    );
    /// Keeps `agent` in the registry [`empty`](Self::empty) last gave,
    /// leaving the intake as it is: a pairing that landed between a waiting
    /// machine's entry and its approval, as no write through the port
    /// leaves it, since a pairing drops the entries under its machine ID.
    async fn plant_agent(&self, agent: &AgentRecord);
}

pub async fn run(harness: &dyn AgentRegistryHarness) {
    tokens_and_pairings(harness).await;
    proofs_approvals_and_machines(harness).await;
    removals_and_lapses(harness).await;
    statements_heard(harness).await;
    intake::intake(harness).await;
    intake_approval::intake_approval(harness).await;
    intake_approvals::intake_approvals(harness).await;
}

async fn removals_and_lapses(harness: &dyn AgentRegistryHarness) {
    a_removal_keeps_a_tombstone_frees_the_hostname_and_outlives_the_hub(harness).await;
    a_removed_id_is_refused_an_ordinary_token(harness).await;
    a_removed_key_is_refused_under_a_new_id(harness).await;
    a_removal_of_an_unknown_agent_or_another_key_changes_nothing(harness).await;
    racing_removals_remove_once(harness).await;
    a_rejection_leaves_an_agent_approved_first(harness).await;
    lapsed_pending_agents_are_dropped_without_a_tombstone(harness).await;
    a_registry_is_unused_until_a_token_is_spent(harness).await;
    a_used_registry_stays_used(harness).await;
}

/// Whether `registry` was used, after a failed assertion if it can't say.
async fn used(registry: &dyn AgentRegistry) -> Option<bool> {
    ok(
        registry.used().await,
        "reading whether the registry was used",
    )
}

/// A registry is unused while it holds only tokens unused or revoked, and
/// used from the first pairing on: `hub-recover` replaces the keys of an
/// unused hub only (§16, decision 185, "What counts as empty").
async fn a_registry_is_unused_until_a_token_is_spent(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(request)) =
        (token(1, 0), token(2, 0), request(1, 1, "laptop"))
    else {
        return;
    };
    let registry = harness.empty().await;
    assert_eq!(used(registry.as_ref()).await, Some(false), "an empty one");
    add(registry.as_ref(), &first).await;
    add(registry.as_ref(), &second).await;
    let revoked = ok(registry.revoke_token(second.id(), at(1)).await, "revoking");
    assert_eq!(revoked, Some(true));
    assert_eq!(
        used(registry.as_ref()).await,
        Some(false),
        "unused and revoked tokens"
    );
    pair(registry.as_ref(), &request, at(5)).await;
    assert_eq!(used(registry.as_ref()).await, Some(true), "a pending agent");
}

/// A registry once used stays used after its agent lapsed, after one was
/// removed, and after the hub restarts (decision 185).
async fn a_used_registry_stays_used(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(lapsing), Some(removed)) = (
        token(1, 0),
        token(2, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    add(registry.as_ref(), &second).await;
    pair(registry.as_ref(), &lapsing, at(5)).await;
    let dropped = ok(
        registry.drop_lapsed(at(5) + PENDING_LIFE).await,
        "dropping lapsed agents",
    );
    assert_eq!(dropped.map(|dropped| dropped.len()), Some(1));
    assert_eq!(
        used(registry.as_ref()).await,
        Some(true),
        "a token spent on an agent that lapsed"
    );
    pair(registry.as_ref(), &removed, at(10)).await;
    approve(registry.as_ref(), &removed, at(11)).await;
    assert!(remove(registry.as_ref(), &removed, at(12)).await.is_some());
    assert_eq!(agents(registry.as_ref()).await, []);
    let reopened = harness.reopened().await;
    assert_eq!(used(reopened.as_ref()).await, Some(true), "reopened");
}

async fn tokens_and_pairings(harness: &dyn AgentRegistryHarness) {
    nothing_is_registered_at_first(harness).await;
    a_token_is_kept_as_it_was_given_while_unused(harness).await;
    unused_tokens_are_listed_oldest_first(harness).await;
    no_more_than_the_limit_are_unused(harness).await;
    a_revoked_token_pairs_no_one(harness).await;
    a_new_hub_key_voids_the_unused_tokens(harness).await;
    no_token_is_voided_while_an_agent_is_registered(harness).await;
    a_pairing_keeps_a_pending_agent_and_spends_the_token(harness).await;
    a_lost_answer_is_answered_again(harness).await;
    a_pairing_again_keeps_the_first_hostname_and_names_it(harness).await;
    a_taken_hostname_leaves_the_token_unused(harness).await;
    a_twenty_first_pending_agent_is_refused(harness).await;
    the_same_identity_keeps_its_record_and_the_greater_counter(harness).await;
    another_key_under_a_registered_id_is_refused(harness).await;
    records_outlive_the_hub(harness).await;
    racing_pairings_on_one_token_pair_one(harness).await;
}

async fn proofs_approvals_and_machines(harness: &dyn AgentRegistryHarness) {
    a_proof_keeps_the_greater_counter_and_when_it_was_seen(harness).await;
    a_proof_of_another_id_key_or_kind_changes_nothing(harness).await;
    the_first_proof_after_an_approval_says_so_once(harness).await;
    an_approval_approves_a_pending_agent_once_and_outlives_the_hub(harness).await;
    an_approval_of_an_unknown_agent_or_another_key_changes_nothing(harness).await;
    racing_approvals_approve_once(harness).await;
    the_tls_key_is_recorded_once_and_outlives_the_hub(harness).await;
    the_machine_zone_an_agent_reported_last_is_kept(harness).await;
    the_version_an_agent_gave_last_is_kept(harness).await;
    an_agents_summary_is_kept_and_dropped_with_its_row(harness).await;
    a_waiting_machines_summary_survives_single_approval(harness).await;
    a_waiting_machines_summary_survives_list_approval(harness).await;
    a_waiting_machines_summary_is_dropped_on_rejection_or_lapse(harness).await;
    when_the_hub_last_heard_from_an_agent_is_kept(harness).await;
    the_first_machine_is_kept_and_a_second_is_refused_and_listed(harness).await;
    a_refused_second_machine_leaves_the_first_taken(harness).await;
    a_machine_that_tells_no_fingerprint_changes_nothing(harness).await;
    a_forgotten_machine_lets_the_next_fingerprint_be_claimed(harness).await;
}

/// The value of `result`, after a failed assertion if it is an error.
fn ok<T, E: fmt::Debug>(result: Result<T, E>, what: &str) -> Option<T> {
    let error = result.as_ref().err();
    assert!(error.is_none(), "{what}: {error:?}");
    result.ok()
}

/// `seconds` after a fixed moment, to the millisecond as kept.
fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(1_800_000_000 + seconds, 0)
}

fn key(byte: u8) -> Option<PublicKey> {
    ok(PublicKey::from_bytes([byte; KEY_BYTES]), "a test key")
}

fn agent_id(n: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(n))
}

fn hostname(text: &str) -> Option<Hostname> {
    ok(Hostname::parse(text), "a test hostname")
}

fn zone(name: &str) -> Option<MachineZone> {
    ok(MachineZone::parse(name), "a test zone")
}

fn version(text: &str) -> Option<MachineVersion> {
    ok(MachineVersion::parse(text), "a test version")
}

fn alias(name: &str) -> Option<RepositoryAlias> {
    ok(RepositoryAlias::parse(name), "a test repository alias")
}

/// The token whose pairing key is `key(byte)`, made at `made` and lapsing
/// 15 minutes later.
fn token(byte: u8, made: i64) -> Option<TokenRecord> {
    Some(TokenRecord {
        pairing_key: key(byte)?,
        hub_key: key(200)?,
        kind: BindingKind::TlsExporter,
        made_at: at(made),
        expires_at: at(made + 900),
        state: TokenUse::Unused,
    })
}

/// Agent `n` asking to pair with token `byte` under `name`, with key
/// `key(100 + n)`.
fn request(n: u8, byte: u8, name: &str) -> Option<PairRequest> {
    Some(PairRequest {
        pairing_key: key(byte)?,
        agent_id: agent_id(u128::from(n)),
        agent_key: key(n.wrapping_add(100))?,
        hostname: hostname(name)?,
        zone: None,
        counter: u64::from(n),
        kind: BindingKind::TlsExporter,
        hub_key: key(200)?,
    })
}

async fn add(registry: &dyn AgentRegistry, token: &TokenRecord) {
    let added = registry.add_token(token, usize::MAX, token.made_at).await;
    assert_eq!(ok(added, "adding a token"), Some(Added::Kept));
}

async fn unused(registry: &dyn AgentRegistry, now: Timestamp) -> Vec<TokenRecord> {
    ok(registry.unused_tokens(now).await, "listing the tokens").unwrap_or_default()
}

async fn agents(registry: &dyn AgentRegistry) -> Vec<AgentRecord> {
    ok(registry.agents().await, "listing the agents").unwrap_or_default()
}

async fn pair(
    registry: &dyn AgentRegistry,
    request: &PairRequest,
    now: Timestamp,
) -> Option<Result<Pairing, PairRefusal>> {
    ok(registry.pair(request, now).await, "pairing")
}

async fn nothing_is_registered_at_first(harness: &dyn AgentRegistryHarness) {
    let registry = harness.empty().await;
    assert!(unused(registry.as_ref(), at(0)).await.is_empty());
    assert!(agents(registry.as_ref()).await.is_empty());
}

async fn a_token_is_kept_as_it_was_given_while_unused(harness: &dyn AgentRegistryHarness) {
    let Some(mut token) = token(1, 0) else {
        return;
    };
    token.made_at = Timestamp::constant(1_800_000_000, 123_000_000);
    token.kind = BindingKind::None;
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    assert_eq!(unused(registry.as_ref(), at(899)).await, vec![token]);
    assert!(
        unused(registry.as_ref(), at(900)).await.is_empty(),
        "a token lapses at its expiry"
    );
}

async fn unused_tokens_are_listed_oldest_first(harness: &dyn AgentRegistryHarness) {
    let (Some(later), Some(earlier)) = (token(2, 5), token(1, 0)) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &later).await;
    add(registry.as_ref(), &earlier).await;
    assert_eq!(
        unused(registry.as_ref(), at(10)).await,
        vec![earlier, later]
    );
}

async fn no_more_than_the_limit_are_unused(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(third)) = (token(1, 0), token(2, 0), token(3, 0)) else {
        return;
    };
    let registry = harness.empty().await;
    for one in [&first, &second] {
        let added = registry.add_token(one, 2, at(0)).await;
        assert_eq!(ok(added, "adding a token"), Some(Added::Kept));
    }
    let full = registry.add_token(&third, 2, at(0)).await;
    assert_eq!(ok(full, "adding a third token"), Some(Added::Full));
    assert_eq!(unused(registry.as_ref(), at(1)).await.len(), 2);
    let lapsed = registry.add_token(&third, 2, at(900)).await;
    assert_eq!(
        ok(lapsed, "adding once the others lapsed"),
        Some(Added::Kept),
        "lapsed tokens don't count"
    );
}

async fn a_revoked_token_pairs_no_one(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let revoked = registry.revoke_token(token.id(), at(1)).await;
    assert_eq!(ok(revoked, "revoking"), Some(true));
    let again = registry.revoke_token(token.id(), at(1)).await;
    assert_eq!(ok(again, "revoking again"), Some(false));
    assert!(unused(registry.as_ref(), at(1)).await.is_empty());
    assert_eq!(
        pair(registry.as_ref(), &request, at(2)).await,
        Some(Err(PairRefusal::TokenRevoked))
    );
    assert!(agents(registry.as_ref()).await.is_empty());
}

async fn a_new_hub_key_voids_the_unused_tokens(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(lapsed), Some(revoked)) =
        (token(1, 0), token(2, 0), token(3, -1000), token(4, 0))
    else {
        return;
    };
    let registry = harness.empty().await;
    for one in [&first, &second, &lapsed, &revoked] {
        add(registry.as_ref(), one).await;
    }
    let revoking = registry.revoke_token(revoked.id(), at(0)).await;
    assert_eq!(ok(revoking, "revoking"), Some(true));
    let voided = registry.void_tokens_for_new_key().await;
    assert_eq!(ok(voided, "voiding"), Some(true));
    assert!(unused(registry.as_ref(), at(1)).await.is_empty());
    for (n, byte) in [(1, 1), (2, 2), (3, 3), (4, 4)] {
        let Some(request) = request(n, byte, &format!("machine-{n}")) else {
            return;
        };
        assert_eq!(
            pair(registry.as_ref(), &request, at(2)).await,
            Some(Err(PairRefusal::TokenRevoked)),
            "token {byte}: a voided token pairs no one, though the request names its hub key"
        );
    }
    assert!(agents(registry.as_ref()).await.is_empty());
    let reopened = harness.reopened().await;
    assert!(unused(reopened.as_ref(), at(3)).await.is_empty());
}

async fn no_token_is_voided_while_an_agent_is_registered(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(unspent), Some(request)) =
        (token(1, 0), token(2, 0), request(1, 1, "laptop"))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    add(registry.as_ref(), &unspent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let before = agents(registry.as_ref()).await;
    let voided = registry.void_tokens_for_new_key().await;
    assert_eq!(ok(voided, "voiding"), Some(false));
    assert_eq!(unused(registry.as_ref(), at(11)).await, vec![unspent]);
    assert_eq!(agents(registry.as_ref()).await, before);
    assert_eq!(
        pair(registry.as_ref(), &request, at(12)).await,
        before
            .first()
            .cloned()
            .map(|agent| Ok(Pairing::Repeated(agent))),
        "the spent token still answers its own pairing"
    );
}

async fn a_pairing_keeps_a_pending_agent_and_spends_the_token(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(first), Some(second)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        request(2, 1, "desktop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let expected = AgentRecord {
        agent_id: first.agent_id,
        key: first.agent_key,
        hostname: first.hostname.clone(),
        status: AgentStatus::Pending { since: at(10) },
        counter: first.counter,
        last_seen: at(10),
        zone: None,
        version: None,
    };
    assert_eq!(
        pair(registry.as_ref(), &first, at(10)).await,
        Some(Ok(Pairing::New(expected.clone())))
    );
    assert_eq!(agents(registry.as_ref()).await, vec![expected]);
    assert!(unused(registry.as_ref(), at(11)).await.is_empty());
    assert_eq!(
        pair(registry.as_ref(), &second, at(11)).await,
        Some(Err(PairRefusal::TokenUsed))
    );
}

async fn a_lost_answer_is_answered_again(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let first = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(first, Some(Ok(Pairing::New(_)))), "{first:?}");
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        pair(registry.as_ref(), &request, at(2000)).await,
        before
            .first()
            .cloned()
            .map(|agent| Ok(Pairing::Repeated(agent)))
    );
    assert_eq!(agents(registry.as_ref()).await, before, "nothing changed");
}

/// An agent that pairs again under another hostname, on the token it spent
/// or on a new one, is registered under the hostname it first had, and the
/// answer names that one (decision 120: a pending agent can't rename
/// itself).
async fn a_pairing_again_keeps_the_first_hostname_and_names_it(harness: &dyn AgentRegistryHarness) {
    let (Some(first_token), Some(second_token)) = (token(1, 0), token(2, 0)) else {
        return;
    };
    let (Some(first), Some(other), Some(held)) = (
        request(1, 1, "laptop"),
        request(1, 1, "desktop"),
        hostname("laptop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first_token).await;
    add(registry.as_ref(), &second_token).await;
    let paired = pair(registry.as_ref(), &first, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let before = agents(registry.as_ref()).await;

    assert_eq!(
        pair(registry.as_ref(), &other, at(20)).await,
        before
            .first()
            .cloned()
            .map(|agent| Ok(Pairing::Repeated(agent))),
        "on the spent token"
    );
    assert_eq!(agents(registry.as_ref()).await, before, "nothing changed");

    let on_a_new_token = PairRequest {
        pairing_key: second_token.pairing_key,
        ..other
    };
    let again = pair(registry.as_ref(), &on_a_new_token, at(30)).await;
    assert!(matches!(again, Some(Ok(Pairing::Again(_)))), "{again:?}");
    let Some(Ok(Pairing::Again(record))) = again else {
        return;
    };
    assert_eq!(record.hostname, held, "on a new token");
    let after = agents(registry.as_ref()).await;
    assert_eq!(
        after
            .iter()
            .map(|agent| &agent.hostname)
            .collect::<Vec<_>>(),
        vec![&held]
    );
}

async fn a_taken_hostname_leaves_the_token_unused(harness: &dyn AgentRegistryHarness) {
    let (Some(first_token), Some(second_token)) = (token(1, 0), token(2, 0)) else {
        return;
    };
    let (Some(holder), Some(taker), Some(renamed)) = (
        request(1, 1, "Laptop"),
        request(2, 2, "laptop"),
        request(2, 2, "desktop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first_token).await;
    add(registry.as_ref(), &second_token).await;
    let paired = pair(registry.as_ref(), &holder, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    assert_eq!(
        pair(registry.as_ref(), &taker, at(20)).await,
        Some(Err(PairRefusal::HostnameTaken {
            holder: holder.hostname.clone(),
            last_seen: at(10),
        }))
    );
    assert_eq!(unused(registry.as_ref(), at(21)).await, vec![second_token]);
    let paired = pair(registry.as_ref(), &renamed, at(30)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    assert_eq!(agents(registry.as_ref()).await.len(), 2);
}

async fn a_twenty_first_pending_agent_is_refused(harness: &dyn AgentRegistryHarness) {
    let registry = harness.empty().await;
    let Ok(waiting) = u8::try_from(PENDING_LIMIT) else {
        return;
    };
    for n in 1..=waiting {
        let (Some(token), Some(request)) = (token(n, 0), request(n, n, &format!("machine-{n}")))
        else {
            return;
        };
        add(registry.as_ref(), &token).await;
        let paired = pair(registry.as_ref(), &request, at(10)).await;
        assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    }
    let next = waiting + 1;
    let (Some(token), Some(request)) = (token(next, 0), request(next, next, "one-more")) else {
        return;
    };
    add(registry.as_ref(), &token).await;
    assert_eq!(
        pair(registry.as_ref(), &request, at(20)).await,
        Some(Err(PairRefusal::PendingLimit))
    );
    assert_eq!(unused(registry.as_ref(), at(21)).await, vec![token]);
}

async fn the_same_identity_keeps_its_record_and_the_greater_counter(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(first_token), Some(second_token), Some(third_token)) =
        (token(1, 0), token(2, 0), token(3, 0))
    else {
        return;
    };
    let Some(mut request) = request(1, 1, "laptop") else {
        return;
    };
    let registry = harness.empty().await;
    for one in [&first_token, &second_token, &third_token] {
        add(registry.as_ref(), one).await;
    }
    request.counter = u64::MAX - 1;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    request.pairing_key = second_token.pairing_key;
    request.counter = 3;
    let again = pair(registry.as_ref(), &request, at(20)).await;
    let Some(Ok(Pairing::Again(record))) = again else {
        assert!(again.is_none(), "paired again: {again:?}");
        return;
    };
    assert_eq!(
        record.counter,
        u64::MAX - 1,
        "a lower counter is never kept"
    );
    assert_eq!(record.status, AgentStatus::Pending { since: at(10) });
    assert_eq!(record.last_seen, at(20));
    assert_eq!(agents(registry.as_ref()).await, vec![record]);
    request.pairing_key = third_token.pairing_key;
    request.counter = u64::MAX;
    let highest = pair(registry.as_ref(), &request, at(30)).await;
    assert!(
        matches!(highest, Some(Ok(Pairing::Again(_)))),
        "{highest:?}"
    );
    let kept = agents(registry.as_ref()).await;
    assert_eq!(
        kept.iter().map(|agent| agent.counter).collect::<Vec<_>>(),
        vec![u64::MAX],
        "every counter a u64 holds is kept"
    );
}

async fn another_key_under_a_registered_id_is_refused(harness: &dyn AgentRegistryHarness) {
    let (Some(first_token), Some(second_token), Some(request), Some(other_key)) =
        (token(1, 0), token(2, 0), request(1, 1, "laptop"), key(50))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first_token).await;
    add(registry.as_ref(), &second_token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let before = agents(registry.as_ref()).await;
    let taking_over = PairRequest {
        pairing_key: second_token.pairing_key,
        agent_key: other_key,
        hostname: hostname("desktop").unwrap_or(request.hostname.clone()),
        ..request
    };
    assert_eq!(
        pair(registry.as_ref(), &taking_over, at(20)).await,
        Some(Err(PairRefusal::AgentKeyMismatch))
    );
    assert_eq!(agents(registry.as_ref()).await, before);
    assert_eq!(unused(registry.as_ref(), at(21)).await, vec![second_token]);
}

/// Agent `n`'s proof with `counter`, under the key `request(n, ..)` pairs
/// with and the binding kind of every test token.
fn proof(n: u8, counter: u64) -> Option<ProofRequest> {
    Some(ProofRequest {
        agent_id: agent_id(u128::from(n)),
        agent_key: key(n.wrapping_add(100))?,
        kind: BindingKind::TlsExporter,
        counter,
    })
}

async fn a_proof_keeps_the_greater_counter_and_when_it_was_seen(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(spent), Some(request), Some(lower), Some(highest)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        proof(1, 0),
        proof(1, u64::MAX),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    let Some(Ok(Pairing::New(record))) = paired else {
        assert!(paired.is_none(), "paired: {paired:?}");
        return;
    };
    assert_eq!(
        ok(registry.agent(request.agent_id).await, "reading the agent"),
        Some(Some(record.clone()))
    );
    assert_eq!(
        ok(registry.agent(agent_id(9)).await, "reading no agent"),
        Some(None)
    );
    let seen = AgentRecord {
        last_seen: at(20),
        ..record
    };
    assert_eq!(
        ok(registry.take_proof(&lower, at(20)).await, "proving")
            .map(|answer| answer.map(|proved| proved.agent)),
        Some(Ok(seen.clone())),
        "a lower counter is never kept"
    );
    let reopened = harness.reopened().await;
    assert_eq!(agents(reopened.as_ref()).await, vec![seen.clone()]);
    let raised = AgentRecord {
        counter: u64::MAX,
        last_seen: at(30),
        ..seen
    };
    assert_eq!(
        ok(reopened.take_proof(&highest, at(30)).await, "proving")
            .map(|answer| answer.map(|proved| proved.agent)),
        Some(Ok(raised.clone()))
    );
    assert_eq!(agents(reopened.as_ref()).await, vec![raised]);
}

async fn a_proof_of_another_id_key_or_kind_changes_nothing(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(request), Some(proof), Some(other_key)) =
        (token(1, 0), request(1, 1, "laptop"), proof(1, 5), key(50))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let before = agents(registry.as_ref()).await;
    for refused in [
        ProofRequest {
            agent_id: agent_id(9),
            ..proof
        },
        ProofRequest {
            agent_key: other_key,
            ..proof
        },
        ProofRequest {
            kind: BindingKind::None,
            ..proof
        },
    ] {
        assert_eq!(
            ok(registry.take_proof(&refused, at(20)).await, "proving"),
            Some(Err(ProofRefusal::ProofRefused)),
            "{refused:?}"
        );
    }
    assert_eq!(agents(registry.as_ref()).await, before);
}

/// Whether `proving` at `now` is the agent's first proof since a person
/// approved it, as the registry answers it.
async fn first_since_approval(
    registry: &dyn AgentRegistry,
    proving: &ProofRequest,
    now: Timestamp,
) -> Option<Result<bool, ProofRefusal>> {
    ok(registry.take_proof(proving, now).await, "proving")
        .map(|answer| answer.map(|proved| proved.first_since_approval))
}

/// A proof is the agent's first since a person approved it once: not while
/// the agent waits, the first after the approval, and none after that,
/// across a restart too (#1342).
async fn the_first_proof_after_an_approval_says_so_once(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(request), Some(proving)) =
        (token(1, 0), request(1, 1, "laptop"), proof(1, 5))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    assert_eq!(
        first_since_approval(registry.as_ref(), &proving, at(15)).await,
        Some(Ok(false)),
        "while it waits"
    );
    let approved = approve(registry.as_ref(), &request, at(20)).await;
    assert!(matches!(approved, Some(Ok(_))), "{approved:?}");
    let reopened = harness.reopened().await;
    assert_eq!(
        first_since_approval(reopened.as_ref(), &proving, at(30)).await,
        Some(Ok(true)),
        "the first after the approval"
    );
    assert_eq!(
        first_since_approval(reopened.as_ref(), &proving, at(40)).await,
        Some(Ok(false)),
        "the next one"
    );
}

async fn records_outlive_the_hub(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(unspent), Some(request)) =
        (token(1, 0), token(2, 0), request(1, 1, "laptop"))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    add(registry.as_ref(), &unspent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    let before = agents(registry.as_ref()).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let reopened = harness.reopened().await;
    assert_eq!(agents(reopened.as_ref()).await, before);
    assert_eq!(unused(reopened.as_ref(), at(11)).await, vec![unspent]);
    assert_eq!(
        pair(reopened.as_ref(), &request, at(12)).await,
        before
            .first()
            .cloned()
            .map(|agent| Ok(Pairing::Repeated(agent))),
        "the spent token remembers whom it paired"
    );
}

/// The machine zone an agent reported last is the one kept, none included:
/// the one it paired with, then each one a `Hello` reports, across a
/// restart (#114). A report for an ID it doesn't hold changes nothing.
async fn the_machine_zone_an_agent_reported_last_is_kept(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request), Some(proving), Some(chicago), Some(berlin)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        proof(1, 5),
        zone("America/Chicago"),
        zone("Europe/Berlin"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let reported = PairRequest {
        zone: Some(chicago.clone()),
        ..request
    };
    let paired = pair(registry.as_ref(), &reported, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let zone_of = async |registry: &dyn AgentRegistry| {
        let found = ok(registry.agent(reported.agent_id).await, "reading the agent");
        found.flatten().map(|agent| agent.zone)
    };
    assert_eq!(
        zone_of(registry.as_ref()).await,
        Some(Some(chicago.clone()))
    );
    prove_and_approve(registry.as_ref(), &proving, &reported).await;
    assert_eq!(
        zone_of(registry.as_ref()).await,
        Some(Some(chicago)),
        "a proof and an approval keep the zone"
    );
    ok(
        registry.record_zone(reported.agent_id, Some(&berlin)).await,
        "recording a zone",
    );
    let reopened = harness.reopened().await;
    assert_eq!(zone_of(reopened.as_ref()).await, Some(Some(berlin)));
    let before = agents(reopened.as_ref()).await;
    ok(
        reopened.record_zone(agent_id(9), None).await,
        "recording the zone of no agent",
    );
    assert_eq!(agents(reopened.as_ref()).await, before);
    ok(
        reopened.record_zone(reported.agent_id, None).await,
        "recording no zone",
    );
    assert_eq!(zone_of(reopened.as_ref()).await, Some(None));
}

/// The version of Ladderback an agent's latest `Hello` gave is the one
/// kept, none included: none from its pairing, then each one a `Hello`
/// gives, across a restart, through its proofs and its approval (#1707). A
/// version for an ID it doesn't hold changes nothing.
async fn the_version_an_agent_gave_last_is_kept(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request), Some(proving), Some(older), Some(newer)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        proof(1, 5),
        version("0.6.0"),
        version("0.7.0+3f937cf"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let version_of = async |registry: &dyn AgentRegistry| {
        let found = ok(registry.agent(request.agent_id).await, "reading the agent");
        found.flatten().map(|agent| agent.version)
    };
    assert_eq!(
        version_of(registry.as_ref()).await,
        Some(None),
        "a pairing gives no version"
    );
    ok(
        registry
            .record_version(request.agent_id, Some(&older))
            .await,
        "recording a version",
    );
    prove_and_approve(registry.as_ref(), &proving, &request).await;
    assert_eq!(
        version_of(registry.as_ref()).await,
        Some(Some(older)),
        "a proof and an approval keep the version"
    );
    ok(
        registry
            .record_version(request.agent_id, Some(&newer))
            .await,
        "recording a newer version",
    );
    let reopened = harness.reopened().await;
    assert_eq!(version_of(reopened.as_ref()).await, Some(Some(newer)));
    let before = agents(reopened.as_ref()).await;
    ok(
        reopened.record_version(agent_id(9), None).await,
        "recording the version of no agent",
    );
    assert_eq!(agents(reopened.as_ref()).await, before);
    ok(
        reopened.record_version(request.agent_id, None).await,
        "recording no version",
    );
    assert_eq!(version_of(reopened.as_ref()).await, Some(None));
}

/// The summary a machine's `Hello` gives of what pairing changes on it is
/// kept on the row of a registered agent, across a restart and an
/// approval, and dropped with its row (#2218).
async fn an_agents_summary_is_kept_and_dropped_with_its_row(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request), Some(proving), Some(photos), Some(spare)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        proof(1, 5),
        alias("photos"),
        alias("spare"),
    ) else {
        return;
    };
    let summary = PairingSummary::new(vec![photos], true, vec![spare]);
    let registry = harness.empty().await;
    ok(
        registry.record_summary(agent_id(9), &summary).await,
        "recording the summary of no agent",
    );
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    ok(
        registry.record_summary(request.agent_id, &summary).await,
        "recording a summary",
    );
    let expected = vec![(request.agent_id, request.agent_key, summary.clone())];
    assert_eq!(
        ok(registry.summaries().await, "listing summaries"),
        Some(expected.clone())
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ok(reopened.summaries().await, "listing summaries"),
        Some(expected)
    );
    prove_and_approve(reopened.as_ref(), &proving, &request).await;
    assert_eq!(
        ok(
            reopened.summaries().await,
            "listing an approved machine's summary"
        ),
        Some(vec![(request.agent_id, request.agent_key, summary)])
    );
    assert!(remove(reopened.as_ref(), &request, at(40)).await.is_some());
    assert_eq!(
        ok(
            reopened.summaries().await,
            "listing summaries after removal"
        ),
        Some(vec![])
    );
}

/// The summary a waiting machine's `Hello` gives stays on its row when
/// the machine is approved, singly or in a list, across a restart (#2218).
async fn a_waiting_machines_summary_survives_single_approval(harness: &dyn AgentRegistryHarness) {
    let (Some(single), Some(left)) = (intake::waiting(2, "single", 2), alias("left")) else {
        return;
    };
    let summary = PairingSummary::new(vec![], false, vec![left]);
    let registry = harness.empty().await;
    if let Some(key) = key(9) {
        ok(
            registry
                .record_intake_summary(agent_id(9), &key, &summary)
                .await,
            "recording the summary of no waiting machine",
        );
    }
    assert_eq!(
        ok(registry.summaries().await, "listing summaries"),
        Some(vec![])
    );
    crate::contract::agent_registry::intake::take(registry.as_ref(), &single, at(10)).await;
    ok(
        registry
            .record_intake_summary(single.agent_id, &single.key, &summary)
            .await,
        "recording a waiting machine's summary",
    );
    let approved = ok(
        registry
            .approve_intake(single.agent_id, single.key, at(20))
            .await,
        "approving a waiting machine",
    );
    assert!(
        matches!(
            approved,
            Some(domain::fleet::IntakeApproval {
                approved: Ok(_),
                ..
            })
        ),
        "{approved:?}"
    );
    let expected = vec![(single.agent_id, single.key, summary)];
    assert_eq!(
        ok(
            registry.summaries().await,
            "listing the approved machine's summary"
        ),
        Some(expected.clone())
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ok(
            reopened.summaries().await,
            "listing the approved machine's summary"
        ),
        Some(expected)
    );
}

async fn a_waiting_machines_summary_survives_list_approval(harness: &dyn AgentRegistryHarness) {
    let (Some(listed), Some(left)) = (intake::waiting(3, "listed", 3), alias("left")) else {
        return;
    };
    let summary = PairingSummary::new(vec![], false, vec![left]);
    let registry = harness.empty().await;
    crate::contract::agent_registry::intake::take(registry.as_ref(), &listed, at(10)).await;
    ok(
        registry
            .record_intake_summary(listed.agent_id, &listed.key, &summary)
            .await,
        "recording a listed waiting machine's summary",
    );
    let chosen = ok(
        domain::fleet::ApprovalSelection::new(vec![(listed.agent_id, listed.key)]),
        "a selection",
    );
    let Some(chosen) = chosen else {
        return;
    };
    let approved = ok(
        registry.approve_intake_list(&chosen, at(20)).await,
        "approving a list",
    );
    assert!(
        matches!(
            approved,
            Some(domain::fleet::IntakeApprovals::Applied { .. })
        ),
        "{approved:?}"
    );
    let expected = vec![(listed.agent_id, listed.key, summary)];
    assert_eq!(
        ok(registry.summaries().await, "listing summaries"),
        Some(expected.clone())
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        ok(reopened.summaries().await, "listing summaries"),
        Some(expected)
    );
}

/// A waiting machine's summary is dropped when the machine is rejected
/// or its entry lapses (#2218).
async fn a_waiting_machines_summary_is_dropped_on_rejection_or_lapse(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(rejected), Some(lapsed), Some(left)) = (
        intake::waiting(2, "rejected", 2),
        intake::waiting(3, "lapsed", 3),
        alias("left"),
    ) else {
        return;
    };
    let summary = PairingSummary::new(vec![], false, vec![left]);
    let registry = harness.empty().await;
    crate::contract::agent_registry::intake::take(registry.as_ref(), &rejected, at(10)).await;
    ok(
        registry
            .record_intake_summary(rejected.agent_id, &rejected.key, &summary)
            .await,
        "recording a waiting machine's summary",
    );
    let dropped = ok(
        registry
            .reject_intake(rejected.agent_id, rejected.key, at(20))
            .await,
        "rejecting a waiting machine",
    );
    assert!(dropped.is_some());
    assert_eq!(
        ok(
            registry.summaries().await,
            "listing summaries after rejection"
        ),
        Some(vec![])
    );
    crate::contract::agent_registry::intake::take(registry.as_ref(), &lapsed, at(10)).await;
    ok(
        registry
            .record_intake_summary(lapsed.agent_id, &lapsed.key, &summary)
            .await,
        "recording a waiting machine's summary",
    );
    crate::contract::agent_registry::intake::take(
        registry.as_ref(),
        &lapsed,
        at(10) + PENDING_LIFE,
    )
    .await;
    assert_eq!(
        ok(registry.summaries().await, "listing summaries after lapse"),
        Some(vec![])
    );
}

fn machine(byte: u8) -> Option<MachineFingerprint> {
    ok(
        MachineFingerprint::from_hex(&format!("{byte:02x}").repeat(KEY_BYTES)),
        "a test fingerprint",
    )
}

async fn check(
    registry: &dyn AgentRegistry,
    agent: AgentId,
    presented: Option<&MachineFingerprint>,
    now: Timestamp,
) -> Option<Option<MachineCheck>> {
    ok(
        registry.check_machine(agent, presented, now).await,
        "checking a machine",
    )
}

async fn second_machines(registry: &dyn AgentRegistry) -> Vec<SecondMachine> {
    ok(registry.second_machines().await, "listing second machines").unwrap_or_default()
}

/// A registry with one agent paired, and that agent's ID.
async fn one_paired(
    harness: &dyn AgentRegistryHarness,
) -> Option<(Arc<dyn AgentRegistry>, AgentId)> {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return None;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    Some((registry, request.agent_id))
}

/// The first fingerprint under an agent's ID is kept through a restart;
/// the same one again is the same machine, and another is a second
/// computer, whose last refusal is listed, through a restart too
/// (decision 150).
async fn the_first_machine_is_kept_and_a_second_is_refused_and_listed(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some((registry, agent)), Some(first), Some(second)) =
        (one_paired(harness).await, machine(0x11), machine(0x22))
    else {
        return;
    };
    assert_eq!(
        check(registry.as_ref(), agent, Some(&first), at(20)).await,
        Some(Some(MachineCheck::Claimed))
    );
    let reopened = harness.reopened().await;
    assert_eq!(
        check(reopened.as_ref(), agent, Some(&first), at(30)).await,
        Some(Some(MachineCheck::Same))
    );
    assert!(second_machines(reopened.as_ref()).await.is_empty());
    assert_eq!(
        check(reopened.as_ref(), agent, Some(&second), at(40)).await,
        Some(Some(MachineCheck::Second))
    );
    assert_eq!(
        check(reopened.as_ref(), agent, Some(&second), at(50)).await,
        Some(Some(MachineCheck::Second)),
        "a refused computer stays refused"
    );
    let listed = vec![SecondMachine {
        agent_id: agent,
        at: at(50),
    }];
    assert_eq!(second_machines(reopened.as_ref()).await, listed);
    assert_eq!(
        second_machines(harness.reopened().await.as_ref()).await,
        listed
    );
}

/// A second computer's refusal changes no record and leaves the first
/// machine taken as before; an ID the registry doesn't hold claims nothing
/// (decision 150).
async fn a_refused_second_machine_leaves_the_first_taken(harness: &dyn AgentRegistryHarness) {
    let (Some((registry, agent)), Some(first), Some(second)) =
        (one_paired(harness).await, machine(0x11), machine(0x22))
    else {
        return;
    };
    check(registry.as_ref(), agent, Some(&first), at(20)).await;
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        check(registry.as_ref(), agent, Some(&second), at(40)).await,
        Some(Some(MachineCheck::Second))
    );
    assert_eq!(
        agents(registry.as_ref()).await,
        before,
        "a refusal changes no record"
    );
    assert_eq!(
        check(registry.as_ref(), agent, Some(&first), at(60)).await,
        Some(Some(MachineCheck::Same)),
        "the first machine is taken as before"
    );
    assert_eq!(
        check(registry.as_ref(), agent_id(9), Some(&second), at(70)).await,
        Some(None)
    );
    assert_eq!(
        check(registry.as_ref(), agent_id(9), Some(&first), at(80)).await,
        Some(None),
        "an ID it doesn't hold claims nothing"
    );
}

/// A `Hello` with no fingerprint is taken and claims nothing: the first
/// fingerprint after it is still the one kept.
async fn a_machine_that_tells_no_fingerprint_changes_nothing(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request), Some(first), Some(second)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        machine(0x11),
        machine(0x22),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let agent = request.agent_id;
    assert_eq!(
        check(registry.as_ref(), agent, None, at(20)).await,
        Some(Some(MachineCheck::Untold))
    );
    assert_eq!(
        check(registry.as_ref(), agent, Some(&first), at(30)).await,
        Some(Some(MachineCheck::Claimed))
    );
    assert_eq!(
        check(registry.as_ref(), agent, None, at(40)).await,
        Some(Some(MachineCheck::Untold))
    );
    assert_eq!(
        check(registry.as_ref(), agent, Some(&second), at(50)).await,
        Some(Some(MachineCheck::Second))
    );
}

/// Forgetting the fingerprint held under an agent's ID, the way back for a
/// refused computer, clears its last refusal too, and the next fingerprint
/// is claimed in its place; an ID it doesn't hold is answered `false`
/// (decision 150).
async fn a_forgotten_machine_lets_the_next_fingerprint_be_claimed(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(token), Some(request), Some(first), Some(second)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        machine(0x11),
        machine(0x22),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let agent = request.agent_id;
    check(registry.as_ref(), agent, Some(&first), at(20)).await;
    check(registry.as_ref(), agent, Some(&second), at(30)).await;
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        ok(registry.forget_machine(agent).await, "forgetting a machine"),
        Some(true)
    );
    assert_eq!(
        ok(
            registry.forget_machine(agent_id(9)).await,
            "forgetting an unknown machine"
        ),
        Some(false)
    );
    let reopened = harness.reopened().await;
    assert!(second_machines(reopened.as_ref()).await.is_empty());
    assert_eq!(agents(reopened.as_ref()).await, before, "no record changes");
    assert_eq!(
        check(reopened.as_ref(), agent, Some(&second), at(40)).await,
        Some(Some(MachineCheck::Claimed))
    );
    assert_eq!(
        check(reopened.as_ref(), agent, Some(&first), at(50)).await,
        Some(Some(MachineCheck::Second))
    );
}

/// Takes `proving` at `at(20)` and approves the agent of `request` at
/// `at(30)`, each of which must succeed.
async fn prove_and_approve(
    registry: &dyn AgentRegistry,
    proving: &ProofRequest,
    request: &PairRequest,
) {
    let proven = ok(registry.take_proof(proving, at(20)).await, "proving");
    assert!(matches!(proven, Some(Ok(_))), "{proven:?}");
    let approved = approve(registry, request, at(30)).await;
    assert!(matches!(approved, Some(Ok(_))), "{approved:?}");
}

/// When the hub last heard from an agent, the end of its live connection,
/// is kept over the time of its last proof and outlives the hub; an ID it
/// doesn't hold changes nothing (§16, decision 159).
async fn when_the_hub_last_heard_from_an_agent_is_kept(harness: &dyn AgentRegistryHarness) {
    let (Some(spent), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &spent).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    let Some(Ok(Pairing::New(record))) = paired else {
        assert!(paired.is_none(), "paired: {paired:?}");
        return;
    };
    ok(
        registry.record_seen(request.agent_id, at(40)).await,
        "recording when the agent was heard from",
    );
    let heard = AgentRecord {
        last_seen: at(40),
        ..record
    };
    let reopened = harness.reopened().await;
    assert_eq!(agents(reopened.as_ref()).await, vec![heard.clone()]);
    ok(
        reopened.record_seen(agent_id(9), at(50)).await,
        "recording when no agent was heard from",
    );
    assert_eq!(agents(reopened.as_ref()).await, vec![heard]);
}

/// The first record of the TLS key stands: a second, of another key, is
/// no replacement, and a restart reads the first.
async fn the_tls_key_is_recorded_once_and_outlives_the_hub(harness: &dyn AgentRegistryHarness) {
    let first = Fingerprint::from_digest([0x3c; KEY_BYTES]);
    let other = Fingerprint::from_digest([0x5a; KEY_BYTES]);
    let registry = harness.empty().await;
    assert_eq!(ok(registry.tls_key().await, "reading"), Some(None));
    ok(registry.record_tls_key(first).await, "recording");
    ok(registry.record_tls_key(other).await, "recording again");
    assert_eq!(ok(registry.tls_key().await, "reading"), Some(Some(first)));
    let reopened = harness.reopened().await;
    assert_eq!(ok(reopened.tls_key().await, "reading"), Some(Some(first)));
}

async fn racing_pairings_on_one_token_pair_one(harness: &dyn AgentRegistryHarness) {
    let Some(token) = token(1, 0) else {
        return;
    };
    let racers: Vec<PairRequest> = (1..9)
        .filter_map(|n| request(n, 1, &format!("machine-{n}")))
        .collect();
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let pairings = racers.iter().map(|one| registry.pair(one, at(10)));
    let results = futures::future::join_all(pairings).await;
    let paired = results
        .iter()
        .filter(|result| matches!(result, Ok(Ok(Pairing::New(_)))))
        .count();
    let used = results
        .iter()
        .filter(|result| matches!(result, Ok(Err(PairRefusal::TokenUsed))))
        .count();
    assert_eq!((paired, used), (1, racers.len() - 1), "{results:?}");
    assert_eq!(agents(registry.as_ref()).await.len(), 1);
}

async fn approve(
    registry: &dyn AgentRegistry,
    request: &PairRequest,
    now: Timestamp,
) -> Option<Result<AgentRecord, ApprovalRefused>> {
    ok(
        registry
            .approve(request.agent_id, request.agent_key, now)
            .await,
        "approving",
    )
}

/// A pending agent is approved once, at the time given to the millisecond
/// as kept; the record answered is the one kept, and a restart reads it.
async fn an_approval_approves_a_pending_agent_once_and_outlives_the_hub(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    let paired = pair(registry.as_ref(), &request, at(10)).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    let when = Timestamp::constant(1_800_000_020, 123_456_789);
    let answered = approve(registry.as_ref(), &request, when).await;
    assert!(matches!(answered, Some(Ok(_))), "{answered:?}");
    let Some(Ok(approved)) = answered else {
        return;
    };
    assert_eq!(
        approved.status,
        AgentStatus::Approved {
            at: Timestamp::constant(1_800_000_020, 123_000_000)
        }
    );
    assert_eq!(
        (approved.hostname.as_str(), approved.key, approved.last_seen),
        ("laptop", request.agent_key, at(10)),
        "nothing else changes"
    );
    assert_eq!(agents(registry.as_ref()).await, vec![approved.clone()]);
    assert_eq!(
        approve(registry.as_ref(), &request, at(30)).await,
        Some(Err(ApprovalRefused::AlreadyApproved))
    );
    let reopened = harness.reopened().await;
    assert_eq!(agents(reopened.as_ref()).await, vec![approved]);
}

async fn an_approval_of_an_unknown_agent_or_another_key_changes_nothing(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(token), Some(request), Some(stranger), Some(other_key)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        request(2, 1, "desktop"),
        key(55),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    assert_eq!(
        approve(registry.as_ref(), &request, at(5)).await,
        Some(Err(ApprovalRefused::Unknown)),
        "an empty registry approves no one"
    );
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &request, at(10)).await;
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        approve(registry.as_ref(), &stranger, at(20)).await,
        Some(Err(ApprovalRefused::Unknown))
    );
    let rekeyed = PairRequest {
        agent_key: other_key,
        ..request
    };
    assert_eq!(
        approve(registry.as_ref(), &rekeyed, at(20)).await,
        Some(Err(ApprovalRefused::Unknown))
    );
    assert_eq!(agents(registry.as_ref()).await, before);
}

async fn racing_approvals_approve_once(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &request, at(10)).await;
    let approvals =
        (0..8).map(|n| registry.approve(request.agent_id, request.agent_key, at(20 + n)));
    let results = futures::future::join_all(approvals).await;
    let approved = results
        .iter()
        .filter(|result| matches!(result, Ok(Ok(_))))
        .count();
    let refused = results
        .iter()
        .filter(|result| matches!(result, Ok(Err(ApprovalRefused::AlreadyApproved))))
        .count();
    assert_eq!((approved, refused), (1, 7), "{results:?}");
}

async fn remove(
    registry: &dyn AgentRegistry,
    request: &PairRequest,
    now: Timestamp,
) -> Option<Result<Tombstone, RemovalRefused>> {
    leave(registry, request, Leaving::Removed, now).await
}

async fn leave(
    registry: &dyn AgentRegistry,
    request: &PairRequest,
    leaving: Leaving,
    now: Timestamp,
) -> Option<Result<Tombstone, RemovalRefused>> {
    ok(
        registry
            .remove(request.agent_id, request.agent_key, leaving, now)
            .await,
        "removing",
    )
}

async fn tombstone(registry: &dyn AgentRegistry, id: AgentId) -> Option<Tombstone> {
    ok(registry.tombstone(id).await, "reading a tombstone").flatten()
}

async fn a_removal_keeps_a_tombstone_frees_the_hostname_and_outlives_the_hub(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(first), Some(second), Some(request), Some(other)) = (
        token(1, 0),
        token(2, 40),
        request(1, 1, "laptop"),
        request(2, 2, "laptop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    pair(registry.as_ref(), &request, at(10)).await;
    approve(registry.as_ref(), &request, at(20)).await;
    let kept = Tombstone {
        agent_id: request.agent_id,
        hostname: request.hostname.clone(),
        key: request.agent_key,
        removed_at: at(30),
    };
    assert_eq!(
        remove(registry.as_ref(), &request, at(30)).await,
        Some(Ok(kept.clone()))
    );
    assert_eq!(agents(registry.as_ref()).await, []);
    assert_eq!(
        tombstone(registry.as_ref(), request.agent_id).await,
        Some(kept.clone())
    );
    assert_eq!(tombstone(registry.as_ref(), other.agent_id).await, None);
    after_reopening_the_tombstone_holds_and_the_name_is_free(harness, &kept, &other, &second).await;
}

async fn after_reopening_the_tombstone_holds_and_the_name_is_free(
    harness: &dyn AgentRegistryHarness,
    kept: &Tombstone,
    other: &PairRequest,
    second: &TokenRecord,
) {
    let registry = harness.reopened().await;
    assert_eq!(
        tombstone(registry.as_ref(), kept.agent_id).await,
        Some(kept.clone()),
        "a tombstone outlives the hub"
    );
    assert_eq!(
        ok(registry.agent(kept.agent_id).await, "reading the agent"),
        Some(None)
    );
    add(registry.as_ref(), second).await;
    assert!(
        matches!(
            pair(registry.as_ref(), other, at(50)).await,
            Some(Ok(Pairing::New(_)))
        ),
        "a removed agent's hostname is free"
    );
    assert!(
        matches!(remove(registry.as_ref(), other, at(60)).await, Some(Ok(_))),
        "the machine that took the name is removed in turn"
    );
    assert_eq!(
        tombstone(registry.as_ref(), kept.agent_id).await,
        Some(kept.clone()),
        "each removed agent keeps its own tombstone"
    );
}

async fn a_removed_id_is_refused_an_ordinary_token(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(request)) =
        (token(1, 0), token(2, 40), request(1, 1, "laptop"))
    else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    pair(registry.as_ref(), &request, at(10)).await;
    remove(registry.as_ref(), &request, at(20)).await;
    add(registry.as_ref(), &second).await;
    let again = PairRequest {
        pairing_key: second.pairing_key,
        ..request
    };
    assert_eq!(
        pair(registry.as_ref(), &again, at(50)).await,
        Some(Err(PairRefusal::AgentRemoved))
    );
    assert_eq!(agents(registry.as_ref()).await, []);
    assert_eq!(
        unused(registry.as_ref(), at(50)).await,
        [second],
        "the refusal leaves the token unused"
    );
}

/// A removed agent's key is refused under a new agent ID, and the token
/// stays unused; a new key under that ID pairs as a new agent.
async fn a_removed_key_is_refused_under_a_new_id(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(request), Some(renewed)) = (
        token(1, 0),
        token(2, 40),
        request(1, 1, "laptop"),
        request(3, 2, "laptop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    pair(registry.as_ref(), &request, at(10)).await;
    approve(registry.as_ref(), &request, at(15)).await;
    remove(registry.as_ref(), &request, at(20)).await;
    add(registry.as_ref(), &second).await;
    let same_key = PairRequest {
        agent_key: request.agent_key,
        ..renewed.clone()
    };
    assert_eq!(
        pair(registry.as_ref(), &same_key, at(50)).await,
        Some(Err(PairRefusal::AgentKeyRemoved))
    );
    assert_eq!(agents(registry.as_ref()).await, []);
    assert_eq!(
        unused(registry.as_ref(), at(50)).await,
        [second],
        "the refusal leaves the token unused"
    );
    assert!(
        matches!(
            pair(registry.as_ref(), &renewed, at(60)).await,
            Some(Ok(Pairing::New(_)))
        ),
        "a new key under the new ID pairs"
    );
}

async fn a_removal_of_an_unknown_agent_or_another_key_changes_nothing(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some(token), Some(request), Some(stranger), Some(other_key)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        request(2, 1, "desktop"),
        key(55),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    assert_eq!(
        remove(registry.as_ref(), &request, at(5)).await,
        Some(Err(RemovalRefused::Unknown)),
        "an empty registry removes no one"
    );
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &request, at(10)).await;
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        remove(registry.as_ref(), &stranger, at(20)).await,
        Some(Err(RemovalRefused::Unknown))
    );
    let rekeyed = PairRequest {
        agent_key: other_key,
        ..request.clone()
    };
    assert_eq!(
        remove(registry.as_ref(), &rekeyed, at(20)).await,
        Some(Err(RemovalRefused::Unknown))
    );
    assert_eq!(agents(registry.as_ref()).await, before);
    assert_eq!(tombstone(registry.as_ref(), request.agent_id).await, None);
}

async fn racing_removals_remove_once(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request)) = (token(1, 0), request(1, 1, "laptop")) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &request, at(10)).await;
    let removals = (0..8).map(|n| {
        registry.remove(
            request.agent_id,
            request.agent_key,
            Leaving::Removed,
            at(20 + n),
        )
    });
    let results = futures::future::join_all(removals).await;
    let removed = results
        .iter()
        .filter(|result| matches!(result, Ok(Ok(_))))
        .count();
    let refused = results
        .iter()
        .filter(|result| matches!(result, Ok(Err(RemovalRefused::Unknown))))
        .count();
    assert_eq!((removed, refused), (1, 7), "{results:?}");
}

/// A rejection takes a waiting agent, and leaves one approved before it,
/// as from another tab, approved and with no tombstone. Racing, the
/// approval and the rejection decide on the same record: one of them wins.
async fn a_rejection_leaves_an_agent_approved_first(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(waiting), Some(approved)) = (
        token(1, 0),
        token(2, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    add(registry.as_ref(), &second).await;
    pair(registry.as_ref(), &waiting, at(10)).await;
    pair(registry.as_ref(), &approved, at(10)).await;
    approve(registry.as_ref(), &approved, at(15)).await;
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        leave(registry.as_ref(), &approved, Leaving::Rejected, at(20)).await,
        Some(Err(RemovalRefused::Approved))
    );
    assert_eq!(agents(registry.as_ref()).await, before);
    assert_eq!(tombstone(registry.as_ref(), approved.agent_id).await, None);
    assert!(matches!(
        leave(registry.as_ref(), &waiting, Leaving::Rejected, at(20)).await,
        Some(Ok(_))
    ));
    assert!(
        tombstone(registry.as_ref(), waiting.agent_id)
            .await
            .is_some()
    );

    let (Some(third), Some(racing)) = (token(3, 0), request(3, 3, "tablet")) else {
        return;
    };
    add(registry.as_ref(), &third).await;
    pair(registry.as_ref(), &racing, at(30)).await;
    let (approval, rejection) = futures::join!(
        registry.approve(racing.agent_id, racing.agent_key, at(40)),
        registry.remove(racing.agent_id, racing.agent_key, Leaving::Rejected, at(40)),
    );
    let kept = tombstone(registry.as_ref(), racing.agent_id).await;
    let one_wins = match (&approval, &rejection) {
        (Ok(Ok(_)), Ok(Err(RemovalRefused::Approved))) => kept.is_none(),
        (Ok(Err(ApprovalRefused::Unknown)), Ok(Ok(_))) => kept.is_some(),
        _ => false,
    };
    assert!(
        one_wins,
        "one of the approval and the rejection wins: {approval:?}, {rejection:?}, {kept:?}"
    );
}

async fn lapsed_pending_agents_are_dropped_without_a_tombstone(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(third), Some(early), Some(later), Some(approved)) = (
        token(1, 0),
        token(2, 0),
        token(3, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
        request(3, 3, "server"),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    for token in [&first, &second, &third] {
        add(registry.as_ref(), token).await;
    }
    pair(registry.as_ref(), &approved, at(5)).await;
    approve(registry.as_ref(), &approved, at(6)).await;
    pair(registry.as_ref(), &early, at(10)).await;
    pair(registry.as_ref(), &later, at(20)).await;
    let lapsed = |now: Timestamp| registry.drop_lapsed(now);
    let just_before = at(10) + PENDING_LIFE - domain::SignedDuration::from_millis(1);
    assert_eq!(
        ok(lapsed(just_before).await, "dropping lapsed agents"),
        Some(vec![])
    );
    assert_eq!(agents(registry.as_ref()).await.len(), 3);
    let dropped = ok(
        lapsed(at(20) + PENDING_LIFE).await,
        "dropping lapsed agents",
    )
    .unwrap_or_default();
    let ids: Vec<_> = dropped.iter().map(|agent| agent.agent_id).collect();
    assert_eq!(ids, [early.agent_id, later.agent_id], "oldest first");
    let left = agents(registry.as_ref()).await;
    assert_eq!(
        left.iter().map(|agent| agent.agent_id).collect::<Vec<_>>(),
        [approved.agent_id],
        "an approved agent never lapses"
    );
    assert!(matches!(
        left.first().map(|agent| &agent.status),
        Some(AgentStatus::Approved { .. })
    ));
    assert_eq!(tombstone(registry.as_ref(), early.agent_id).await, None);
    assert_eq!(
        ok(
            lapsed(at(20) + PENDING_LIFE).await,
            "dropping lapsed agents"
        ),
        Some(vec![])
    );
}

async fn statements_heard(harness: &dyn AgentRegistryHarness) {
    a_statement_heard_is_kept_with_when_it_stops_showing_and_outlives_the_hub(harness).await;
    hearing_a_statement_again_moves_nothing_and_another_replaces_it(harness).await;
    a_statement_from_a_clock_a_year_ahead_is_kept_as_said(harness).await;
    a_statement_under_an_id_not_held_keeps_nothing(harness).await;
    removing_or_rejecting_a_machine_drops_its_statement(harness).await;
    a_lapsed_machine_drops_its_statement(harness).await;
    a_lapsed_machine_pairing_again_shows_no_old_statement(harness).await;
    statements_are_listed_oldest_agent_first(harness).await;
}

/// The statement that the hub a machine left is gone, naming that hub's
/// key `key(hub)` or none, made at `stated` and ending a hold that would
/// have run until `until`, or one that couldn't be read.
fn said(hub: Option<u8>, stated: Timestamp, until: Option<Timestamp>) -> Option<OldHubGone> {
    Some(OldHubGone {
        hub: match hub {
            Some(byte) => Some(key(byte)?),
            None => None,
        },
        stated_at: stated,
        hold_until: until,
    })
}

async fn record_heard(
    registry: &dyn AgentRegistry,
    agent_id: AgentId,
    statement: OldHubGone,
    shown_until: Timestamp,
) -> Option<bool> {
    ok(
        registry
            .record_old_hub_gone(&HeardOldHubGone {
                agent_id,
                statement,
                shown_until,
            })
            .await,
        "recording a statement",
    )
}

async fn heard(registry: &dyn AgentRegistry) -> Vec<HeardOldHubGone> {
    ok(registry.old_hubs_gone().await, "listing the statements").unwrap_or_default()
}

/// `at(seconds)` and `millis` more, as a `Hello` never sends but a hub
/// keeps.
fn at_ms(seconds: i64, millis: i64) -> Timestamp {
    at(seconds) + domain::SignedDuration::from_millis(millis)
}

/// `at` and `nanos` nanoseconds more: a time below the millisecond, as a
/// hub's own clock reads, which the registry keeps to the millisecond.
fn and_nanos(at: Timestamp, nanos: i64) -> Timestamp {
    at + domain::SignedDuration::from_nanos(nanos)
}

/// A statement a machine's `Hello` carried is kept, with when the hub stops
/// showing it, to the millisecond, through a restart, and changes no record
/// of the machine; one said in the same millisecond is the same statement
/// (#2078).
async fn a_statement_heard_is_kept_with_when_it_stops_showing_and_outlives_the_hub(
    harness: &dyn AgentRegistryHarness,
) {
    let (Some((registry, agent)), Some(statement), Some(same_millisecond)) = (
        one_paired(harness).await,
        said(
            Some(0x31),
            and_nanos(at(20), 250_000),
            Some(and_nanos(at(3_620), 750_000)),
        ),
        said(
            Some(0x31),
            and_nanos(at(20), 900_000),
            Some(and_nanos(at(3_620), 750_000)),
        ),
    ) else {
        return;
    };
    assert!(heard(registry.as_ref()).await.is_empty());
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        record_heard(
            registry.as_ref(),
            agent,
            statement,
            and_nanos(at_ms(3_630, 250), 400_000)
        )
        .await,
        Some(true)
    );
    let kept = vec![HeardOldHubGone {
        agent_id: agent,
        statement: OldHubGone {
            stated_at: at(20),
            hold_until: Some(at(3_620)),
            ..statement
        },
        shown_until: at_ms(3_630, 250),
    }];
    assert_eq!(heard(registry.as_ref()).await, kept);
    assert_eq!(
        record_heard(registry.as_ref(), agent, same_millisecond, at(9_000)).await,
        Some(false),
        "said in the same millisecond"
    );
    assert_eq!(heard(registry.as_ref()).await, kept);
    assert_eq!(agents(registry.as_ref()).await, before, "no record changes");
    assert_eq!(heard(harness.reopened().await.as_ref()).await, kept);
}

/// The same statement heard again, when the hub's clock moved on, moves
/// nothing: the note stands no longer for being said again. Another
/// statement replaces the one kept whole, its hub and its end none
/// included: one said at the same time but naming another hub, or another
/// end, is another statement, as two said within one second of the wire
/// are (#2078).
async fn hearing_a_statement_again_moves_nothing_and_another_replaces_it(
    harness: &dyn AgentRegistryHarness,
) {
    let (
        Some((registry, agent)),
        Some(first),
        Some(other_hub),
        Some(no_hub),
        Some(other_end),
        Some(no_end),
        Some(later),
    ) = (
        one_paired(harness).await,
        said(Some(0x31), at(20), Some(at(3_620))),
        said(Some(0x32), at(20), Some(at(3_620))),
        said(None, at(20), Some(at(3_620))),
        said(None, at(20), Some(at(3_600))),
        said(None, at(20), None),
        said(None, at(40), None),
    )
    else {
        return;
    };
    record_heard(registry.as_ref(), agent, first, at(1_000)).await;
    assert_eq!(
        record_heard(registry.as_ref(), agent, first, at(5_000)).await,
        Some(false)
    );
    assert_eq!(
        heard(registry.as_ref()).await,
        vec![HeardOldHubGone {
            agent_id: agent,
            statement: first,
            shown_until: at(1_000),
        }]
    );
    for (shown, statement) in [
        (2_000, other_hub),
        (3_000, no_hub),
        (4_000, other_end),
        (6_000, no_end),
        (900, later),
    ] {
        assert_eq!(
            record_heard(registry.as_ref(), agent, statement, at(shown)).await,
            Some(true),
            "{statement:?}"
        );
        let replaced = vec![HeardOldHubGone {
            agent_id: agent,
            statement,
            shown_until: at(shown),
        }];
        assert_eq!(heard(registry.as_ref()).await, replaced);
        assert_eq!(heard(harness.reopened().await.as_ref()).await, replaced);
    }
}

/// A machine whose clock runs a year ahead of the hub's is kept as it said
/// it, its times on its own clock, and the hub stops showing it when the
/// hub said, on the hub's (#2078).
async fn a_statement_from_a_clock_a_year_ahead_is_kept_as_said(harness: &dyn AgentRegistryHarness) {
    let year = 365 * 24 * 3_600;
    let (Some((registry, agent)), Some(statement)) = (
        one_paired(harness).await,
        said(Some(0x31), at(year), Some(at(year + 3_600))),
    ) else {
        return;
    };
    record_heard(registry.as_ref(), agent, statement, at(3_620)).await;
    assert_eq!(
        heard(harness.reopened().await.as_ref()).await,
        vec![HeardOldHubGone {
            agent_id: agent,
            statement,
            shown_until: at(3_620),
        }]
    );
}

/// A statement under an ID the registry doesn't hold keeps nothing.
async fn a_statement_under_an_id_not_held_keeps_nothing(harness: &dyn AgentRegistryHarness) {
    let (Some((registry, _)), Some(statement)) = (
        one_paired(harness).await,
        said(Some(0x31), at(20), Some(at(3_620))),
    ) else {
        return;
    };
    let before = agents(registry.as_ref()).await;
    assert_eq!(
        record_heard(registry.as_ref(), agent_id(9), statement, at(3_620)).await,
        Some(false)
    );
    assert!(heard(registry.as_ref()).await.is_empty());
    assert_eq!(agents(registry.as_ref()).await, before);
}

/// Removing a machine, or rejecting it while it waits, drops its
/// statement with it; another machine's stays (#2078).
async fn removing_or_rejecting_a_machine_drops_its_statement(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(third), Some(removed), Some(rejected), Some(kept)) = (
        token(1, 0),
        token(2, 0),
        token(3, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
        request(3, 3, "tablet"),
    ) else {
        return;
    };
    let Some(statement) = said(Some(0x31), at(20), Some(at(3_620))) else {
        return;
    };
    let registry = harness.empty().await;
    for token in [&first, &second, &third] {
        add(registry.as_ref(), token).await;
    }
    for request in [&removed, &rejected, &kept] {
        pair(registry.as_ref(), request, at(10)).await;
        record_heard(registry.as_ref(), request.agent_id, statement, at(3_620)).await;
    }
    approve(registry.as_ref(), &removed, at(15)).await;
    assert!(matches!(
        remove(registry.as_ref(), &removed, at(20)).await,
        Some(Ok(_))
    ));
    assert!(matches!(
        leave(registry.as_ref(), &rejected, Leaving::Rejected, at(20)).await,
        Some(Ok(_))
    ));
    let left = vec![HeardOldHubGone {
        agent_id: kept.agent_id,
        statement,
        shown_until: at(3_620),
    }];
    assert_eq!(heard(registry.as_ref()).await, left);
    assert_eq!(heard(harness.reopened().await.as_ref()).await, left);
}

/// A waiting machine dropped as lapsed drops its statement with it.
async fn a_lapsed_machine_drops_its_statement(harness: &dyn AgentRegistryHarness) {
    let (Some(token), Some(request), Some(statement)) = (
        token(1, 0),
        request(1, 1, "laptop"),
        said(Some(0x31), at(20), Some(at(3_620))),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &token).await;
    pair(registry.as_ref(), &request, at(10)).await;
    record_heard(registry.as_ref(), request.agent_id, statement, at(3_620)).await;
    let dropped = ok(
        registry.drop_lapsed(at(10) + PENDING_LIFE).await,
        "dropping lapsed agents",
    )
    .unwrap_or_default();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert!(heard(registry.as_ref()).await.is_empty());
}

/// A waiting machine dropped as lapsed that pairs again under its ID shows
/// none of what it said before (#2078).
async fn a_lapsed_machine_pairing_again_shows_no_old_statement(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(request), Some(statement)) = (
        token(1, 0),
        token(2, 0),
        request(1, 1, "laptop"),
        said(Some(0x31), at(20), Some(at(3_620))),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    pair(registry.as_ref(), &request, at(10)).await;
    record_heard(registry.as_ref(), request.agent_id, statement, at(3_620)).await;
    let lapsed = at(10) + PENDING_LIFE;
    ok(registry.drop_lapsed(lapsed).await, "dropping lapsed agents");
    let again = PairRequest {
        pairing_key: second.pairing_key,
        ..request
    };
    add(
        registry.as_ref(),
        &TokenRecord {
            made_at: lapsed,
            expires_at: lapsed + domain::SignedDuration::from_secs(900),
            ..second
        },
    )
    .await;
    let paired = pair(registry.as_ref(), &again, lapsed).await;
    assert!(matches!(paired, Some(Ok(Pairing::New(_)))), "{paired:?}");
    assert!(heard(registry.as_ref()).await.is_empty());
    assert!(heard(harness.reopened().await.as_ref()).await.is_empty());
}

/// The statements are listed oldest agent first, whichever was heard
/// first.
async fn statements_are_listed_oldest_agent_first(harness: &dyn AgentRegistryHarness) {
    let (Some(first), Some(second), Some(older), Some(newer)) = (
        token(1, 0),
        token(2, 0),
        request(1, 1, "laptop"),
        request(2, 2, "desktop"),
    ) else {
        return;
    };
    let (Some(one), Some(two)) = (
        said(Some(0x31), at(20), Some(at(3_620))),
        said(None, at(30), None),
    ) else {
        return;
    };
    let registry = harness.empty().await;
    add(registry.as_ref(), &first).await;
    add(registry.as_ref(), &second).await;
    pair(registry.as_ref(), &older, at(10)).await;
    pair(registry.as_ref(), &newer, at(11)).await;
    record_heard(registry.as_ref(), newer.agent_id, two, at(900)).await;
    record_heard(registry.as_ref(), older.agent_id, one, at(800)).await;
    assert_eq!(
        heard(registry.as_ref()).await,
        vec![
            HeardOldHubGone {
                agent_id: older.agent_id,
                statement: one,
                shown_until: at(800),
            },
            HeardOldHubGone {
                agent_id: newer.agent_id,
                statement: two,
                shown_until: at(900),
            },
        ]
    );
}

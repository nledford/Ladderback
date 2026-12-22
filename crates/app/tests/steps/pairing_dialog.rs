//! Steps for `features/fleet/pairing_dialog.feature`,
//! `features/fleet/approving_on_the_hubs_page.feature` and
//! `features/fleet/same_sitting_approval.feature`: a pairing token asked
//! for, and a waiting agent approved, on the hub's web page, with the
//! step-up or in the sitting that made the token (§16, decision 120, "Who
//! may make a token, approve or re-key"; decision 121, "The hub's dialog",
//! "Waiting for approval"; decision 193, answer 1).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use api::UiEvent;
use app::access::Access;
use app::fakes::{
    FakeSigning, InMemoryAdminPassword, InMemoryApiTokenStore, InMemorySessionStore, SeededRandom,
};
use app::pairing::{ApprovalAsk, TokenAsk, TokenAskRefused};
use app::ports::{AgentRegistry, Clock, Signing};
use cucumber::{given, then, when};
use domain::SignedDuration;
use domain::access::step_up::StepUpConfirmation;
use domain::access::{Password, Token};
use domain::fleet::{
    AgentStatus, ApprovalRefused, Fingerprint, HubAddress, PublicKey, SigningSeed, TokenId,
    TokenTls,
};
use futures::{FutureExt as _, StreamExt as _};

use super::{Agent, Hub, Machine, PairingWorld};

const PASSWORD: &str = "demo-admin-pass";
const ADDRESS: &str = "https://hub.example:9443";

/// The fingerprint of the certificate the hub's built-in TLS serves.
const CERTIFICATE: Fingerprint = Fingerprint::from_digest([0x3c; 32]);

/// The hub's sign-in, when it is on, and the sessions the person signed in
/// with, oldest first: the first is the one that made the token.
#[derive(Default)]
pub(super) struct Sittings {
    access: Option<Arc<Access>>,
    sessions: Vec<Token>,
}

impl Sittings {
    /// A new session of the person's, signed in from `from`.
    async fn sign_in(&mut self, from: IpAddr) {
        let access = self.access.as_ref().expect("a hub with sign-in on");
        let password = Password::parse(PASSWORD.to_owned()).expect("a password");
        let signed_in = access
            .sign_in(from, &password, false, false)
            .await
            .expect("a session");
        self.sessions.push(signed_in.token);
    }

    /// The session that made the token.
    fn first(&self) -> Option<Token> {
        self.sessions.first().cloned()
    }
}

impl PairingWorld {
    /// Asks the hub for a token as its page does, from beyond loopback or
    /// not, confirmed by `confirmation`, for an address behind a certificate
    /// authority's certificate; a token made becomes the world's.
    async fn ask_for_token(&mut self, beyond_loopback: bool, confirmation: &str) {
        self.ask_for_token_of(beyond_loopback, confirmation, TokenTls::Ca)
            .await;
    }

    /// Asks as [`Self::ask_for_token`] does, for an address of `tls`'s kind.
    async fn ask_for_token_of(&mut self, beyond_loopback: bool, confirmation: &str, tls: TokenTls) {
        let ask = TokenAsk {
            address: HubAddress::parse(ADDRESS).expect("a hub address"),
            tls,
            life: None,
            peer: if beyond_loopback {
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7))
            } else {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            },
            beyond_loopback,
            confirmation: StepUpConfirmation::parse(confirmation.to_owned()).ok(),
            session: self.sittings.first(),
        };
        let asked = self.hub().pairing.make_token_asked(ask).await;
        if let Ok(made) = &asked {
            self.token = Some(made.token.clone());
        }
        self.asked = Some(asked);
    }

    /// The hub key's fingerprint, as every screen shows it.
    fn fingerprint(&self) -> String {
        Fingerprint::of_key(self.hub().keys.key()).to_string()
    }

    /// The hub key's key ID, which a step-up with sign-in off asked for
    /// before the fingerprint (#1344): the first 8 hex digits of its SHA-256.
    fn former_key_id(&self) -> String {
        let digest = Fingerprint::of_key(self.hub().keys.key()).full_hex();
        digest.get(..8).expect("8 hex digits").to_uppercase()
    }

    fn ask_refusal(&self) -> &TokenAskRefused {
        match self.asked.as_ref().expect("a token asked for") {
            Err(refused) => refused,
            Ok(made) => panic!("a token was made: {:?}", made.id),
        }
    }

    /// Asks the hub to approve the agent registered as `hostname`, as its
    /// page does, under `key` or the key it registered.
    async fn ask_to_approve(
        &mut self,
        hostname: &str,
        beyond_loopback: bool,
        key: Option<PublicKey>,
        confirmation: &str,
    ) {
        self.ask_to_approve_in(hostname, beyond_loopback, key, confirmation, None)
            .await;
    }

    /// Asks as [`Self::ask_to_approve`] does, from loopback, in `session`.
    async fn ask_to_approve_in(
        &mut self,
        hostname: &str,
        beyond_loopback: bool,
        key: Option<PublicKey>,
        confirmation: &str,
        session: Option<Token>,
    ) {
        let record = self.agent_named(hostname).await;
        let ask = ApprovalAsk {
            agent_id: record.agent_id,
            agent_key: key.unwrap_or(record.key),
            peer: peer(beyond_loopback),
            beyond_loopback,
            confirmation: StepUpConfirmation::parse(confirmation.to_owned()).ok(),
            session,
        };
        self.approved = Some(self.hub().pairing.approve_asked(ask).await);
    }

    pub(super) async fn agent_named(&self, hostname: &str) -> domain::fleet::AgentRecord {
        self.agents()
            .await
            .into_iter()
            .find(|agent| agent.hostname.as_str() == hostname)
            .unwrap_or_else(|| panic!("an agent named {hostname}"))
    }

    fn approval(
        &self,
    ) -> &Result<Result<domain::fleet::AgentRecord, ApprovalRefused>, TokenAskRefused> {
        self.approved.as_ref().expect("an approval asked for")
    }
}

fn peer(beyond_loopback: bool) -> IpAddr {
    if beyond_loopback {
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7))
    } else {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }
}

#[given("a hub with sign-in on")]
async fn sign_in_on(agent: &mut Agent) {
    let clock = Arc::new(domain_clock());
    let access = Arc::new(Access::new(
        Arc::new(InMemoryAdminPassword::with(PASSWORD)),
        Arc::new(SeededRandom::new(3)),
        clock,
        Arc::new(InMemoryApiTokenStore::new()),
        Arc::new(InMemorySessionStore::new()),
    ));
    agent.pairing.sittings.access = Some(Arc::clone(&access));
    agent.pairing.hub = Some(Hub::with_access(1, Some(access)).await);
}

fn domain_clock() -> app::fakes::FakeClock {
    app::fakes::FakeClock::new(domain::Timestamp::from_second(1_800_000_000).unwrap())
}

#[given("a hub with sign-in off")]
async fn sign_in_off(agent: &mut Agent) {
    agent.pairing.hub = Some(Hub::new(1).await);
}

#[given("the person has made a pairing token on this machine")]
async fn made_on_this_machine(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let fingerprint = world.fingerprint();
    world.ask_for_token(false, &fingerprint).await;
    assert!(matches!(world.asked, Some(Ok(_))), "{:?}", world.asked);
}

#[given("the person has made a pairing token on this machine, which a machine used")]
async fn made_and_used(agent: &mut Agent) {
    made_on_this_machine(agent).await;
    let world = &mut agent.pairing;
    let machine = Machine::new(1, "laptop");
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
}

#[given("the person has made a pairing token on this machine, which lapsed")]
async fn made_and_lapsed(agent: &mut Agent) {
    made_on_this_machine(agent).await;
    agent
        .pairing
        .hub()
        .clock
        .advance(SignedDuration::from_mins(15));
}

#[when("the person asks for a new pairing token and confirms with a wrong password")]
async fn asks_with_wrong_password(agent: &mut Agent) {
    agent.pairing.ask_for_token(false, "not-the-password").await;
}

#[when("the person asks for a new pairing token and confirms with the admin password")]
async fn asks_with_password(agent: &mut Agent) {
    agent.pairing.ask_for_token(false, PASSWORD).await;
}

#[when(
    "the person asks for a new pairing token for the hub's own certificate and confirms with the admin password"
)]
async fn asks_pinned_with_password(agent: &mut Agent) {
    agent
        .pairing
        .ask_for_token_of(false, PASSWORD, TokenTls::Pinned(CERTIFICATE))
        .await;
}

#[when(
    "the person asks for a new pairing token from another computer, confirming with the hub key's fingerprint"
)]
async fn asks_from_afar(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let fingerprint = world.fingerprint();
    world.ask_for_token(true, &fingerprint).await;
}

#[when(
    "the person asks for a new pairing token on this machine and types a fingerprint that doesn't match"
)]
async fn asks_with_wrong_fingerprint(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let wrong = if world.fingerprint() == "0000-0000-0000-0000-0000" {
        "1111-1111-1111-1111-1111"
    } else {
        "0000-0000-0000-0000-0000"
    };
    world.ask_for_token(false, wrong).await;
}

#[when(
    "the person asks for a new pairing token on this machine and types the key ID it asked for before"
)]
async fn asks_with_former_key_id(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let key_id = world.former_key_id();
    world.ask_for_token(false, &key_id).await;
}

#[when(
    "the person asks for a new pairing token on this machine and types the hub key's fingerprint"
)]
async fn asks_with_fingerprint(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let fingerprint = world.fingerprint().to_lowercase();
    world.ask_for_token(false, &fingerprint).await;
}

#[when("the person lists the unused pairing tokens on the hub's page")]
async fn lists_on_the_page(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let listed = world.hub().pairing.unused_tokens_listed().await;
    world.listed = Some(listed.expect("the unused tokens"));
}

#[when("the person revokes the listed token on the hub's page")]
async fn revokes_listed(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let listed = world.hub().pairing.unused_tokens_listed().await;
    let listed = listed.expect("the unused tokens");
    let [token] = listed.tokens.as_slice() else {
        panic!("the page lists one token: {:?}", listed.tokens);
    };
    world.revoked = Some(
        world
            .hub()
            .pairing
            .revoke_token_asked(token.id(), false)
            .await,
    );
    assert_eq!(world.revoked, Some(Ok(true)));
}

#[when("the person revokes the token from another computer")]
async fn revokes_from_afar(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let Some(Ok(made)) = &world.asked else {
        panic!("no token was made: {:?}", world.asked);
    };
    let id = made.id;
    world.revoked = Some(world.hub().pairing.revoke_token_asked(id, true).await);
}

#[then("the page lists only the last token, with when it was made and when it lapses")]
fn lists_only_the_last(agent: &mut Agent) {
    let world = &agent.pairing;
    let Some(Ok(made)) = &world.asked else {
        panic!("no token was made: {:?}", world.asked);
    };
    let Some(listed) = &world.listed else {
        panic!("the page listed no tokens");
    };
    let now = world.hub().clock.now();
    assert_eq!(listed.at, now);
    let listed: Vec<_> = listed
        .tokens
        .iter()
        .map(|token| (token.id(), token.made_at, token.expires_at))
        .collect();
    assert_eq!(listed, vec![(made.id, now, made.expires_at)]);
}

#[then("the hub's page lists no unused pairing token")]
async fn page_lists_none(agent: &mut Agent) {
    let listed = agent.pairing.hub().pairing.unused_tokens_listed().await;
    assert_eq!(listed.expect("the unused tokens").tokens, Vec::new());
}

#[then("the hub refuses the revoke and says to set an admin password")]
fn revoke_needs_sign_in(agent: &mut Agent) {
    assert_eq!(
        agent.pairing.revoked,
        Some(Err(TokenAskRefused::NeedsSignIn))
    );
}

#[then("the hub refuses it as a step-up that failed")]
fn refused_step_up(agent: &mut Agent) {
    assert_eq!(agent.pairing.ask_refusal(), &TokenAskRefused::StepUpFailed);
}

#[then("the hub refuses it and says to set an admin password")]
fn refused_needs_sign_in(agent: &mut Agent) {
    assert_eq!(agent.pairing.ask_refusal(), &TokenAskRefused::NeedsSignIn);
}

#[then("the hub shows a token for its own key and the address asked for")]
async fn shows_token(agent: &mut Agent) {
    let world = &agent.pairing;
    let Some(Ok(made)) = &world.asked else {
        panic!("no token was made: {:?}", world.asked);
    };
    let hub = world.hub();
    assert_eq!(made.hub_key, *hub.keys.key());
    assert_eq!(made.token.hub_key(), hub.keys.key());
    assert_eq!(made.token.address().as_str(), ADDRESS);
    let pairing_key = FakeSigning.public_key(made.token.pairing_seed()).unwrap();
    assert_eq!(made.id, TokenId::of_pairing_key(&pairing_key));
    assert_eq!(made.left, SignedDuration::from_mins(15));
    assert_eq!(hub.clock.now().duration_until(made.expires_at), made.left);
}

#[given(expr = "the hub's registry takes {int} seconds to keep a token")]
async fn registry_takes(agent: &mut Agent, seconds: i64) {
    let hub = agent.pairing.hub();
    hub.registry
        .takes_to_keep(hub.clock.clone(), SignedDuration::from_secs(seconds));
}

#[then(expr = "the token is shown with {int} seconds of its life left")]
async fn shown_with_left(agent: &mut Agent, seconds: i64) {
    let world = &agent.pairing;
    let Some(Ok(made)) = &world.asked else {
        panic!("no token was made: {:?}", world.asked);
    };
    assert_eq!(made.left, SignedDuration::from_secs(seconds));
    assert_eq!(
        world.hub().clock.now().duration_until(made.expires_at),
        made.left,
        "the life left is counted from the hub's answer"
    );
}

#[then("the token pins the certificate of the hub's built-in TLS")]
fn pins_the_certificate(agent: &mut Agent) {
    let Some(Ok(made)) = &agent.pairing.asked else {
        panic!("no token was made: {:?}", agent.pairing.asked);
    };
    assert_eq!(made.token.tls(), TokenTls::Pinned(CERTIFICATE));
}

#[then(regex = r"^the hub lists (\d+) unused tokens?$")]
async fn unused_tokens(agent: &mut Agent, count: usize) {
    let hub = agent.pairing.hub();
    let unused = hub.registry.unused_tokens(hub.clock.now()).await;
    assert_eq!(unused.expect("the unused tokens").len(), count);
}

#[when(
    regex = r#"^the person approves "([^"]+)" (on the hub's page|from another computer) with (the key it showed|another key), confirming with (the admin password|a wrong password|the hub key's fingerprint)$"#
)]
async fn approves_on_the_page(
    agent: &mut Agent,
    hostname: String,
    from: String,
    key: String,
    confirmation: String,
) {
    let world = &mut agent.pairing;
    let key = (key == "another key").then(|| {
        FakeSigning
            .public_key(&SigningSeed::from_bytes([0x5a; 32]))
            .expect("a key")
    });
    let confirmation = match confirmation.as_str() {
        "the admin password" => PASSWORD.to_owned(),
        "a wrong password" => "not-the-password".to_owned(),
        _ => world.fingerprint(),
    };
    world
        .ask_to_approve(&hostname, from != "on the hub's page", key, &confirmation)
        .await;
}

#[given(expr = "the person approved {string} on the hub's page")]
async fn approved_before(agent: &mut Agent, hostname: String) {
    let world = &mut agent.pairing;
    let fingerprint = world.fingerprint();
    world
        .ask_to_approve(&hostname, false, None, &fingerprint)
        .await;
    assert!(
        matches!(world.approval(), Ok(Ok(_))),
        "{:?}",
        world.approved
    );
}

#[then(expr = "the hub lists {string} as approved")]
async fn listed_approved(agent: &mut Agent, hostname: String) {
    let world = &agent.pairing;
    let Ok(Ok(approved)) = world.approval() else {
        panic!("nothing was approved: {:?}", world.approved);
    };
    let listed = world.agent_named(&hostname).await;
    assert_eq!(&listed, approved);
    assert_eq!(
        listed.status,
        AgentStatus::Approved {
            at: world.hub().clock.now()
        }
    );
}

#[then(expr = "the hub lists {string} as waiting for approval")]
async fn listed_waiting(agent: &mut Agent, hostname: String) {
    let listed = agent.pairing.agent_named(&hostname).await;
    assert!(listed.is_pending(), "{listed:?}");
}

#[then(
    regex = r#"^the hub lists "([^"]+)" as pausing "([^"]+)" and "([^"]+)", asking first whether the hub may run its commands, and leaving "([^"]+)" out$"#
)]
async fn lists_summary(
    agent: &mut Agent,
    hostname: String,
    first: String,
    second: String,
    left: String,
) {
    let listed = agent
        .pairing
        .hub()
        .pairing
        .agents()
        .await
        .expect("the hub lists its machines");
    let machine = listed
        .into_iter()
        .find(|listed| listed.record.hostname.as_str() == hostname)
        .unwrap_or_else(|| panic!("the hub lists {hostname}"));
    let summary = machine
        .summary
        .unwrap_or_else(|| panic!("the hub heard no summary"));
    assert!(summary.asks_consent(), "the machine asks first");
    assert!(summary.hub_commands, "hub commands are on");
    let names = |aliases: &[domain::RepositoryAlias]| -> Vec<String> {
        aliases
            .iter()
            .map(|alias| alias.as_str().to_owned())
            .collect()
    };
    assert_eq!(names(&summary.pausing), [first, second]);
    assert_eq!(summary.pausing_more, 0);
    assert_eq!(names(&summary.left_out), [left]);
    assert_eq!(summary.left_out_more, 0);
}

#[then(
    regex = r#"^the hub refuses the approval (as a step-up that failed|and says to set an admin password|because no such machine waits|because "[^"]+" is approved already)$"#
)]
fn approval_refused(agent: &mut Agent, why: String) {
    let expected = match why.as_str() {
        "as a step-up that failed" => Err(TokenAskRefused::StepUpFailed),
        "and says to set an admin password" => Err(TokenAskRefused::NeedsSignIn),
        "because no such machine waits" => Ok(Err(ApprovalRefused::Unknown)),
        _ => Ok(Err(ApprovalRefused::AlreadyApproved)),
    };
    assert_eq!(agent.pairing.approval(), &expected);
}

#[when("a second agent pairs with a token of its own")]
async fn second_pairs_with_its_own(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.new_token().await;
    let machine = Machine::new(2, "desktop");
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    world.second = Some(machine);
}

impl PairingWorld {
    /// The token ID the hub's browsers heard `machine` start waiting with,
    /// once: reading what they heard since the last step that read it.
    fn heard_waiting_with(&mut self, machine: &Machine) -> String {
        let heard = Arc::clone(&self.hub().heard);
        {
            let mut stream = heard.lock().unwrap();
            while let Some(Some(event)) = stream.next().now_or_never() {
                if let UiEvent::MachinePending {
                    machine,
                    token: Some(token),
                    ..
                } = event
                {
                    self.heard_waiting.push((machine, token));
                }
            }
        }
        let id = machine.agent_id.as_uuid().to_string();
        let heard: Vec<&String> = self
            .heard_waiting
            .iter()
            .filter(|(waiting, _)| *waiting == id)
            .map(|(_, token)| token)
            .collect();
        let [token] = heard.as_slice() else {
            panic!("{id} heard waiting once: {:?}", self.heard_waiting);
        };
        (*token).clone()
    }

    /// The token ID of the world's token, the last one made.
    fn token_id(&self) -> String {
        let token = self.token.as_ref().expect("a token");
        let key = FakeSigning
            .public_key(token.pairing_seed())
            .expect("the pairing key");
        TokenId::of_pairing_key(&key).to_string()
    }
}

#[then("the hub's browsers heard the agent start waiting, paired with the token the page made")]
fn heard_first_with_the_pages_token(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let made = match world.asked.as_ref().expect("a token asked for") {
        Ok(made) => made.id.to_string(),
        Err(refused) => panic!("no token was made: {refused:?}"),
    };
    let first = world.first.clone().expect("the agent");
    assert_eq!(world.heard_waiting_with(&first), made);
}

#[then("the hub's browsers heard the second agent start waiting, paired with another token")]
fn heard_second_with_another(agent: &mut Agent) {
    let world = &mut agent.pairing;
    let made = match world.asked.as_ref().expect("a token asked for") {
        Ok(made) => made.id.to_string(),
        Err(refused) => panic!("no token was made: {refused:?}"),
    };
    let second = world.second.clone().expect("the second agent");
    let heard = world.heard_waiting_with(&second);
    assert_eq!(heard, world.token_id());
    assert_ne!(heard, made);
}

/// Another key than any agent's.
fn another_key() -> PublicKey {
    FakeSigning
        .public_key(&SigningSeed::from_bytes([0x5a; 32]))
        .expect("a key")
}

#[given("the person signed in and made a pairing token with the admin password")]
async fn made_in_a_session(agent: &mut Agent) {
    let world = &mut agent.pairing;
    world.sittings.sign_in(peer(false)).await;
    world.ask_for_token(false, PASSWORD).await;
    assert!(matches!(world.asked, Some(Ok(_))), "{:?}", world.asked);
}

#[given("the person signed in again elsewhere")]
async fn signed_in_again(agent: &mut Agent) {
    agent
        .pairing
        .sittings
        .sign_in(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)))
        .await;
}

#[given("the person signed out of that session")]
async fn signed_out(agent: &mut Agent) {
    let sittings = &agent.pairing.sittings;
    let access = sittings.access.as_ref().expect("a hub with sign-in on");
    let session = sittings.first().expect("a session");
    access.sign_out(&session).await.expect("signed out");
}

#[given(regex = r#"^an agent paired with (that|another) token under the hostname "([^"]+)"$"#)]
async fn paired_with(agent: &mut Agent, which: String, hostname: String) {
    let world = &mut agent.pairing;
    let machine = if which == "that" {
        Machine::new(1, &hostname)
    } else {
        // A token made at the hub's terminal, which no session made.
        world.new_token().await;
        Machine::new(2, &hostname)
    };
    world.pair_and_keep(&machine).await;
    assert!(matches!(world.outcome, Some(Ok(_))), "{:?}", world.outcome);
    world.first = Some(machine);
}

#[given("the token's life has passed")]
async fn token_lapsed(agent: &mut Agent) {
    agent
        .pairing
        .hub()
        .clock
        .advance(SignedDuration::from_mins(15));
}

#[when(
    regex = r#"^the person approves "([^"]+)" in (that|the new) session( with another key,)? without a step-up$"#
)]
async fn approves_in_a_session(agent: &mut Agent, hostname: String, which: String, key: String) {
    let world = &mut agent.pairing;
    let session = if which == "that" {
        world.sittings.first()
    } else {
        world.sittings.sessions.last().cloned()
    };
    let key = (!key.is_empty()).then(another_key);
    world
        .ask_to_approve_in(&hostname, false, key, "", session)
        .await;
}

#[given(expr = "the person approved {string} in that session without a step-up")]
async fn approved_in_a_session(agent: &mut Agent, hostname: String) {
    let world = &mut agent.pairing;
    let session = world.sittings.first();
    world
        .ask_to_approve_in(&hostname, false, None, "", session)
        .await;
    assert!(
        matches!(world.approval(), Ok(Ok(_))),
        "{:?}",
        world.approved
    );
}

#[when(expr = "the person approves {string} in that session, confirming with the admin password")]
async fn approves_with_password_in_a_session(agent: &mut Agent, hostname: String) {
    let world = &mut agent.pairing;
    let session = world.sittings.first();
    world
        .ask_to_approve_in(&hostname, false, None, PASSWORD, session)
        .await;
}

#[when(expr = "the person approves {string} on this machine without a step-up")]
async fn approves_without_step_up(agent: &mut Agent, hostname: String) {
    agent
        .pairing
        .ask_to_approve(&hostname, false, None, "")
        .await;
}

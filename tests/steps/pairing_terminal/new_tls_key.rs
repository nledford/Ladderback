//! A hub rebuilt with a new TLS key at the same name, its hub key intact,
//! gets its machines back (§16, decision 186): the machine tries the
//! address again without the pin and pins the key the hub's proof
//! vouches for.

use app::ports::AgentRegistry as _;
use cucumber::{given, then, when};
use domain::fleet::{Fingerprint, HubAddress, HubPin, TokenTls};
use store::SqliteStore;

use super::hub::{hub_serving, serve_hub};
use super::hub_terminal::{TLS_TOKEN_ADDRESS, make_token};
use super::machine_terminal::pair;
use super::{hub_root, machine_root, other_hub_root, said};
use crate::Agent;

/// The address at the hub's name the machine paired at, and the
/// certificate key the hub serves once rebuilt.
#[derive(Debug, Default)]
pub struct Named {
    address: Option<String>,
    new_key: Option<Fingerprint>,
}

#[given(expr = "a laptop paired with a hub over built-in TLS at the name {string}")]
async fn laptop_paired_at_name(agent: &mut Agent, name: String) {
    make_token(agent, TLS_TOKEN_ADDRESS).await;
    hub_serving(agent).await;
    let port = agent
        .pairing_terminal
        .address
        .expect("a serving hub")
        .port();
    let address = format!("https://{name}:{port}");
    pair(agent, "e2e-laptop", &address).await;
    let said = said(agent);
    assert!(said.success, "{said:?}");
    agent.pairing_terminal.named.address = Some(address);
}

/// The TLS key fingerprint the store at `root` recorded.
async fn recorded_tls_key(root: &std::path::Path) -> Option<Fingerprint> {
    let database = testkit::daemon::data_dir(root).join("ladderback.db");
    let store = SqliteStore::open(&database).await.expect("the hub's store");
    let recorded = store.tls_key().await.expect("the recorded TLS key");
    store.close().await;
    recorded
}

#[when("the hub is rebuilt with a new TLS key at the same name, with its hub key intact")]
async fn rebuilt_with_new_tls_key(agent: &mut Agent) {
    let address = agent.pairing_terminal.address.expect("a serving hub");
    // Dropping the daemon ends it and waits for it.
    agent.pairing_terminal.hub = None;
    // A new TLS key, made as a hub's first start makes one, on folders of
    // its own.
    let (made, _, _) = serve_hub(agent, other_hub_root(agent), "127.0.0.1:0").await;
    drop(made);
    let new_key = recorded_tls_key(&other_hub_root(agent))
        .await
        .expect("the new hub recorded its TLS key");
    let old_key = recorded_tls_key(&hub_root(agent)).await;
    assert_ne!(old_key, Some(new_key));
    // The rebuilt hub keeps its hub key and its machines, and serves the
    // new TLS key, recorded as its own.
    let hub_data = testkit::daemon::data_dir(&hub_root(agent));
    std::fs::copy(
        testkit::daemon::data_dir(&other_hub_root(agent)).join("hub-tls-key"),
        hub_data.join("hub-tls-key"),
    )
    .expect("the new TLS key copied");
    let database = hub_data.join("ladderback.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", database.display()))
        .await
        .expect("the hub's database");
    sqlx::query("UPDATE hub_tls_key SET fingerprint = ? WHERE id = 1")
        .bind(new_key.digest().as_slice())
        .execute(&pool)
        .await
        .expect("the new TLS key recorded");
    pool.close().await;
    let (child, again, log) = serve_hub(agent, hub_root(agent), &address.to_string()).await;
    assert_eq!(again, address);
    agent.pairing_terminal.hub = Some(child);
    agent.pairing_terminal.hub_log = Some(log);
    agent.pairing_terminal.named.new_key = Some(new_key);
}

#[then("the laptop pins the certificate key the rebuilt hub serves, at the hub's name")]
fn pins_the_new_key(agent: &mut Agent) {
    let named = &agent.pairing_terminal.named;
    let address =
        HubAddress::parse(named.address.as_deref().expect("a named address")).expect("an address");
    let new_key = named.new_key.expect("a rebuilt hub");
    let path = testkit::daemon::data_dir(&machine_root(agent)).join("hub-pin");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let pin = HubPin::parse(&text).expect("a pin");
    assert_eq!(pin.tls_at(&address), TokenTls::Pinned(new_key));
}

/// What `ladderback pairing-token` says of an address that is an IP
/// address (decision 186, Decided 4).
const NAME_OVER_IP: &str = "The token's address is an IP address.";

#[then("the terminal recommends a name kept pointing at the hub over the token's IP address")]
fn recommends_a_name(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(said.stderr.contains(NAME_OVER_IP), "{said:?}");
}

#[then("the terminal recommends no name over an IP address")]
fn recommends_no_name(agent: &mut Agent) {
    let said = said(agent);
    assert!(said.success, "{said:?}");
    assert!(!said.stderr.contains(NAME_OVER_IP), "{said:?}");
}

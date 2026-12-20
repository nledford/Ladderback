//! A pairing attempt kept in the machine's database, as one under way or
//! one whose process died leaves it, and `ladderback pair` meeting it (I1,
//! #2215).

use app::ports::DeletionGuard as _;
use cucumber::{given, then};
use domain::fleet::{DeletionMarker, PairingAttempt, PairingAttemptId};
use domain::{OperationId, RepositoryAlias, SignedDuration, Timestamp, Uuid};

use super::deleting::machine_store;
use crate::Agent;

/// Keeps the attempt of another pairing of the machine, renewed `ago`
/// before now.
async fn attempt_renewed(agent: &Agent, ago: SignedDuration) {
    let store = machine_store(agent).await;
    let renewed = Timestamp::now().checked_sub(ago).expect("a time");
    store
        .begin_pairing(&PairingAttempt {
            holder: PairingAttemptId::from_uuid(Uuid::from_u128(0xa77e)),
            renewed,
        })
        .await
        .expect("the attempt is kept")
        .expect("nothing stops the pairing");
    store.close().await;
}

#[given("the machine's database holds the attempt of a pairing renewed a moment ago")]
async fn renewed_a_moment_ago(agent: &mut Agent) {
    attempt_renewed(agent, SignedDuration::ZERO).await;
}

#[given("the machine's database holds the attempt of a pairing renewed 11 minutes ago")]
async fn renewed_long_ago(agent: &mut Agent) {
    attempt_renewed(agent, SignedDuration::from_mins(11)).await;
}

#[then("the machine isn't paired, as another pairing of it is under way")]
fn refused_underway(agent: &mut Agent) {
    let said = super::said(agent);
    assert!(!said.success, "{said:?}");
    assert!(
        said.stderr
            .contains("Another pairing of this machine is under way"),
        "{said:?}"
    );
}

/// Whether a prune of the machine that came to its first delete now would
/// be marked, and so may delete.
async fn prune_begins(agent: &Agent) -> bool {
    let store = machine_store(agent).await;
    let begun = store
        .begin_deletion(&DeletionMarker {
            operation: OperationId::from_uuid(Uuid::from_u128(
                0x0190_0000_0000_7000_8000_0000_0000_00dd,
            )),
            repository: RepositoryAlias::parse("demo").expect("an alias"),
            since: Timestamp::now(),
        })
        .await
        .expect("the guard reads");
    store.close().await;
    begun.is_ok()
}

#[then("a prune of the machine that comes to its first delete deletes nothing")]
async fn prune_refused(agent: &mut Agent) {
    assert!(!prune_begins(agent).await, "the prune was marked");
}

#[then("a prune of the machine that comes to its first delete may delete")]
async fn prune_may_delete(agent: &mut Agent) {
    assert!(prune_begins(agent).await, "the prune met a pairing");
}

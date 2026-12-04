//! Where a machine stands as its hub refuses it, or takes it, as a second
//! computer under its machine ID (decision 150; #1462).

use super::*;

/// Where a machine that stood at `standing` stands after `change`.
fn after(standing: Standing, change: fn(&MachineStanding)) -> Standing {
    let held = MachineStanding::new(standing);
    change(&held);
    held.get()
}

#[test]
fn only_a_machine_standing_as_usual_takes_its_hubs_refusal() {
    let refused = MachineStanding::hub_refused;
    assert_eq!(after(Standing::Same, refused), Standing::RefusedByHub);
    assert_eq!(
        after(Standing::RefusedByHub, refused),
        Standing::RefusedByHub
    );
    // A copy stays one, and says so; a machine that took a new ID uses it
    // from its next start; one whose identifier couldn't be read sends no
    // fingerprint for its hub to refuse.
    assert_eq!(after(Standing::Copied, refused), Standing::Copied);
    assert_eq!(after(Standing::NewIdTaken, refused), Standing::NewIdTaken);
    assert_eq!(after(Standing::Unread, refused), Standing::Unread);
}

#[test]
fn its_hub_taking_the_machine_again_clears_only_the_refusal() {
    let took = MachineStanding::hub_took;
    assert_eq!(after(Standing::RefusedByHub, took), Standing::Same);
    assert_eq!(after(Standing::Same, took), Standing::Same);
    // A copied data folder stays stopped whatever its hub says (I1), and a
    // new ID taken stays taken.
    assert_eq!(after(Standing::Copied, took), Standing::Copied);
    assert_eq!(after(Standing::NewIdTaken, took), Standing::NewIdTaken);
    assert_eq!(after(Standing::Unread, took), Standing::Unread);
}

#[test]
fn a_machine_its_hub_refused_maintains_as_before() {
    // It may be the original computer: its hub's lease, which a hub that
    // refuses it never grants, is what stops its maintenance.
    assert!(Standing::RefusedByHub.maintains());
    assert!(!Standing::Copied.maintains());
    assert!(!Standing::NewIdTaken.maintains());
}

/// A machine its hub removed, or rejected while it waited (#1489): the hub
/// never takes its ID again, so it may take a new one, whether it stood as
/// usual or refused as a second computer before.
#[test]
fn a_machine_its_hub_removed_stands_removed() {
    let removed = MachineStanding::hub_removed;
    assert_eq!(after(Standing::Same, removed), Standing::RemovedByHub);
    assert_eq!(
        after(Standing::RefusedByHub, removed),
        Standing::RemovedByHub
    );
    assert_eq!(
        after(Standing::RemovedByHub, removed),
        Standing::RemovedByHub
    );
    // A copy stays one, a new ID taken stays taken, and a machine whose
    // identifier couldn't be read can't take a new ID without one.
    assert_eq!(after(Standing::Copied, removed), Standing::Copied);
    assert_eq!(after(Standing::NewIdTaken, removed), Standing::NewIdTaken);
    assert_eq!(after(Standing::Unread, removed), Standing::Unread);
}

/// A hub that takes the machine, or refuses it only as a second computer,
/// got past its proof: it no longer holds the machine removed.
#[test]
fn its_hub_taking_or_refusing_the_machine_clears_the_removal() {
    assert_eq!(
        after(Standing::RemovedByHub, MachineStanding::hub_took),
        Standing::Same
    );
    assert_eq!(
        after(Standing::RemovedByHub, MachineStanding::hub_refused),
        Standing::RefusedByHub
    );
}

#[test]
fn a_machine_its_hub_removed_may_take_a_new_id_and_maintains_as_before() {
    // Its hub grants it no lease, which is what stops its maintenance, as
    // for a machine its hub refused.
    assert!(Standing::RemovedByHub.offers_new_id());
    assert!(Standing::RemovedByHub.maintains());
    assert!(Standing::RefusedByHub.offers_new_id());
    assert!(!Standing::Same.offers_new_id());
    assert!(!Standing::NewIdTaken.offers_new_id());
    assert!(!Standing::Unread.offers_new_id());
}

/// Taking a new ID answers where the machine it was given stands now, as
/// its hub moves it.
#[test]
fn taking_a_new_id_reads_where_the_machine_stands_now() {
    use crate::fakes::{FakeThisMachine, InMemoryConfigStore, InMemoryOperationStore};

    let standing = Arc::new(MachineStanding::new(Standing::Same));
    let take = TakeNewId::new(
        Arc::new(FakeThisMachine::new(Some("this-computer"))),
        Arc::clone(&standing),
        Arc::new(InMemoryConfigStore::default()),
        Arc::new(InMemoryOperationStore::default()),
        Arc::default(),
    );
    standing.hub_refused();
    assert_eq!(take.standing(), Standing::RefusedByHub);
}

/// A hub copied from another computer takes no new machine ID: that would
/// record this computer and end its recovery mode at the next start, which
/// only the recovery handover may (decision 137). Nothing changes.
#[tokio::test]
async fn a_hub_on_another_computer_takes_no_new_id() {
    use crate::fakes::{FakeThisMachine, InMemoryConfigStore, InMemoryOperationStore};

    let machine = Arc::new(FakeThisMachine::new(Some("this-computer")).with_recorded("that-one"));
    let standing = Arc::new(MachineStanding::new(Standing::Copied));
    let take = TakeNewId::new(
        Arc::clone(&machine) as Arc<dyn crate::ports::ThisMachine>,
        Arc::clone(&standing),
        Arc::new(InMemoryConfigStore::default()),
        Arc::new(InMemoryOperationStore::default()),
        Arc::default(),
    );
    standing.serve_as_hub();
    assert_eq!(take.take().await, Err(NewIdError::Hub));
    assert_eq!(machine.renewed_id(), None);
    assert_eq!(take.standing(), Standing::Copied);
}

/// A hub's data folder takes no new machine ID while its hub mode is off,
/// as it may be with no machine paired: the folder holds the hub's
/// recovery key, and its next start as a hub would record this computer
/// with no recovery handover (decision 137). A machine's folder, which
/// holds none, takes one.
#[tokio::test]
async fn a_hubs_data_folder_takes_no_new_id_while_hub_mode_is_off() {
    use crate::fakes::{
        FakeThisMachine, InMemoryConfigStore, InMemoryIdentity, InMemoryOperationStore,
        SeededRandom,
    };
    use crate::ports::Identity as _;

    for hub in [true, false] {
        let machine =
            Arc::new(FakeThisMachine::new(Some("this-computer")).with_recorded("that-one"));
        let identity = Arc::new(InMemoryIdentity::default());
        if hub {
            identity
                .keep_recovery_key(domain::fleet::PublicKey::from_bytes([0x52; 32]).unwrap())
                .await
                .unwrap();
        }
        let take = TakeNewId::new(
            Arc::clone(&machine) as Arc<dyn crate::ports::ThisMachine>,
            Arc::new(MachineStanding::new(Standing::Copied)),
            Arc::new(InMemoryConfigStore::default()),
            Arc::new(InMemoryOperationStore::default()),
            Arc::default(),
        )
        .with_agent_key(identity, Arc::new(SeededRandom::new(1468)));
        assert_eq!(take.is_hub().await, Ok(hub));
        let taken = take.take().await;
        if hub {
            assert_eq!(taken, Err(NewIdError::Hub));
            assert_eq!(machine.renewed_id(), None);
            assert_eq!(take.standing(), Standing::Copied);
        } else {
            assert!(taken.is_ok(), "{taken:?}");
        }
    }
}

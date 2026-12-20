//! Whether this machine's data folder was copied from another computer
//! (technical design §7.1; §16, decision 144; #296), or its hub refused it
//! as a second computer under its machine ID (decision 150; #1462), or
//! removed it (decision 154; #1489). The machine ID lives in the data
//! folder, so a copy of the folder on another
//! computer (a restored backup of a home folder, a cloned disk or virtual
//! machine) runs under the same ID, and its forget would take the first
//! machine's snapshots for its own (I1, I6). The machine identifier the
//! system gives the computer is recorded beside the ID and compared at each
//! start: a copy keeps backing up and stops maintaining until the person
//! takes a new machine ID. A copy made before the identifier was kept
//! recorded its own computer's, so only its hub's signed refusal tells it,
//! and the person may take a new machine ID on it too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use domain::fleet::{IdentifierMatch, KeyFile, SigningSeed};
use domain::maintenance::Ownership;
use domain::{AgentId, OperationId};

use crate::ports::{
    ConfigError, ConfigStore, Identity, IdentityError, MachineError, OperationStore, Problem,
    Random, StoreError, ThisMachine,
};
use crate::repositories::ConfigWrites;

/// Where this machine stands, as the check at start found it and as a new
/// machine ID taken since leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// The data folder is on the computer it was made on, or was made
    /// before the identifier was kept and has it recorded now.
    #[default]
    Same,
    /// The data folder came from another computer: backups run, and
    /// maintenance is refused.
    Copied,
    /// A new machine ID was taken for the copy. It is used from the next
    /// start; until then maintenance stays refused, since this run still
    /// tags and selects snapshots under the old ID.
    NewIdTaken,
    /// The hub this machine paired with refused it, signed, as a second
    /// computer under its machine ID (`identity-conflict`): backups run, and
    /// the person may take a new machine ID. It may be the original
    /// computer, so it maintains as before; its hub grants it nothing while
    /// it refuses it. Its hub taking it again sets it back to [`Self::Same`].
    RefusedByHub,
    /// The hub this machine paired with removed it, or rejected it while it
    /// waited for approval, signed (`machine-removed`): it never takes the
    /// machine's ID again. Backups run, and the person may take a new
    /// machine ID and pair again under it. It maintains as before, as a
    /// machine its hub refused does: its hub grants it nothing.
    RemovedByHub,
    /// This computer's identifier couldn't be read, so a copy can't be
    /// told: the machine runs as usual.
    Unread,
}

impl Standing {
    /// Whether the machine runs the maintenance its configuration asks for.
    pub fn maintains(self) -> bool {
        matches!(
            self,
            Self::Same | Self::RefusedByHub | Self::RemovedByHub | Self::Unread
        )
    }

    /// Whether the person may take a new machine ID: on a copied data
    /// folder, or on a machine its hub refused as a second computer or
    /// removed.
    pub fn offers_new_id(self) -> bool {
        matches!(self, Self::Copied | Self::RefusedByHub | Self::RemovedByHub)
    }

    /// Where the machine stands once the hub it paired with refused it,
    /// signed, as a second computer: refused, when it stood as usual or
    /// removed (a hub that got that far no longer holds it removed). A copy
    /// stays one, a new ID taken stays taken, and a machine whose identifier
    /// couldn't be read at its start ignores the refusal: it can't take a
    /// new ID without one.
    fn refused_by_hub(self) -> Self {
        match self {
            Self::Same | Self::RemovedByHub => Self::RefusedByHub,
            other => other,
        }
    }

    /// Where the machine stands once the hub it paired with removed it, or
    /// rejected it while it waited, signed: removed, when it stood as usual
    /// or refused. A copy stays one, a new ID taken stays taken, and a
    /// machine whose identifier couldn't be read can't take a new ID
    /// without one.
    fn removed_by_hub(self) -> Self {
        match self {
            Self::Same | Self::RefusedByHub => Self::RemovedByHub,
            other => other,
        }
    }

    /// Where the machine stands once the hub it paired with took it: as
    /// usual, when it stood refused or removed. A copied data folder stays
    /// stopped whatever its hub says (I1).
    fn taken_by_hub(self) -> Self {
        match self {
            Self::RefusedByHub | Self::RemovedByHub => Self::Same,
            other => other,
        }
    }
}

/// The standing every part of a running daemon reads: set once at start,
/// by [`TakeNewId`], and by the sync with its hub; and whether the daemon
/// serves as a hub, set once hub mode is decided.
#[derive(Debug, Default)]
pub struct MachineStanding(Mutex<Standing>, AtomicBool);

impl MachineStanding {
    pub fn new(standing: Standing) -> Self {
        Self(Mutex::new(standing), AtomicBool::new(false))
    }

    /// The daemon serves as a hub: on another machine than its data
    /// folder records, only the recovery handover ends its recovery mode,
    /// so it takes no new machine ID (decision 137).
    pub fn serve_as_hub(&self) {
        self.1.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_hub(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    pub fn get(&self) -> Standing {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, standing: Standing) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = standing;
    }

    /// Changes the standing under one lock, so a sync's change and a new ID
    /// taken never undo each other.
    fn change(&self, change: fn(Standing) -> Standing) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *held = change(*held);
    }

    /// The hub this machine paired with refused it, signed, as a second
    /// computer under its machine ID.
    pub fn hub_refused(&self) {
        self.change(Standing::refused_by_hub);
    }

    /// The hub this machine paired with removed it, or rejected it while it
    /// waited for approval, signed.
    pub fn hub_removed(&self) {
        self.change(Standing::removed_by_hub);
    }

    /// The hub this machine paired with took it.
    pub fn hub_took(&self) {
        self.change(Standing::taken_by_hub);
    }

    /// Whether the machine runs the maintenance its configuration asks for.
    pub fn maintains(&self) -> bool {
        self.get().maintains()
    }
}

/// What the check at start found, for the daemon's log: the system's own
/// words where something couldn't be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The recorded identifier is this computer's.
    Same,
    /// None was recorded, and this computer's is now.
    Recorded,
    /// None was recorded, and this computer's couldn't be: the next start
    /// tries again.
    RecordFailed(MachineError),
    /// The recorded identifier is another computer's.
    Copied,
    /// This computer's identifier, or the one recorded, couldn't be read.
    Unread(MachineError),
}

impl Found {
    /// Where the machine stands after the check.
    pub fn standing(&self) -> Standing {
        match self {
            Self::Same | Self::Recorded | Self::RecordFailed(_) => Standing::Same,
            Self::Copied => Standing::Copied,
            Self::Unread(_) => Standing::Unread,
        }
    }

    /// Where a hub stands after the check: as [`standing`](Self::standing)
    /// says, but a hub whose identifier, or the one its data folder
    /// records, couldn't be read doesn't start, with the system's words
    /// (decision 137, `hub-machine-identifier-unreadable`): it couldn't
    /// tell a copy of itself on another computer, which would grant under
    /// its key beside the original. A machine that isn't a hub runs on as
    /// usual.
    pub fn hub_standing(&self) -> Result<Standing, MachineError> {
        match self {
            Self::Unread(error) => Err(error.clone()),
            found => Ok(found.standing()),
        }
    }
}

/// Compares the identifier recorded beside the machine ID with this
/// computer's, recording it in a data folder that has none (an upgrade,
/// never a copy). Never refuses the start: a check that can't tell
/// leaves the machine running as usual.
pub fn check_at_start(machine: &dyn ThisMachine) -> Found {
    let current = match machine.identifier() {
        Ok(current) => current,
        Err(error) => return Found::Unread(error),
    };
    let recorded = match machine.recorded() {
        Ok(recorded) => recorded,
        Err(error) => return Found::Unread(error),
    };
    match IdentifierMatch::of(recorded.as_ref(), Some(&current)) {
        IdentifierMatch::Same | IdentifierMatch::Unread => Found::Same,
        IdentifierMatch::Differs => Found::Copied,
        IdentifierMatch::Unrecorded => match machine.record(&current) {
            Ok(()) => Found::Recorded,
            Err(error) => Found::RecordFailed(error),
        },
    }
}

/// Why a new machine ID wasn't taken. A typed code, never a sentence.
#[derive(Debug, PartialEq)]
pub enum NewIdError {
    /// The data folder isn't a copy and its hub hasn't refused it as a
    /// second computer nor removed it, or a new ID was taken already: the
    /// ID stays.
    NotCopied,
    /// The data folder is a hub's: the daemon serves as a hub, or the
    /// folder holds a hub's recovery key, as one whose hub mode is off with
    /// no machine paired does. On another machine than it records, only
    /// `hub-recover`, the recovery handover, ends the hub's recovery mode,
    /// which a new ID recording this computer would end without one at
    /// its next start as a hub (decision 137). Nothing changed.
    Hub,
    /// The configuration couldn't be read or written: nothing changed.
    Config(ConfigError),
    /// A maintenance operation, `running`, runs here on a repository this
    /// machine maintains, so it keeps maintaining it until that one ends
    /// (I1): nothing changed.
    Busy { running: OperationId },
    /// The operation log, which says what maintenance runs, couldn't be
    /// read: nothing changed.
    Log(StoreError),
    /// This computer's identifier couldn't be read, and nothing changed; or
    /// the new ID couldn't be written whole, once maintenance was given up:
    /// the ID stays, or a new one was written without this computer's
    /// identifier beside it, which the next start finds a copy still.
    Machine(MachineError),
    /// The new agent key couldn't be drawn, or the key files couldn't be
    /// read to tell whether the data folder is a hub's, and nothing
    /// changed; or the key couldn't be written, once maintenance was given
    /// up: the machine ID and the agent key stay as they were.
    AgentKey(IdentityError),
}

/// Taking a new machine ID, for a copied data folder, a machine its hub
/// refused as a second computer, or one its hub removed: the machine gives
/// up maintaining every repository it maintained, so it and another
/// computer under its machine ID never both maintain one (I1), then takes
/// a new machine ID and records this computer's identifier beside it. It
/// makes a new agent key too, in a build that pairs: a copy holds the
/// original's key, and a removed machine's key is refused by its hub under
/// any ID (decision 154). Its plans stay; its backups carry the new ID from
/// the next start, and the snapshots under the old ID stay under it (I6):
/// the other computer's, or, for a removed machine, until the person adopts
/// them.
pub struct TakeNewId {
    machine: Arc<dyn ThisMachine>,
    standing: Arc<MachineStanding>,
    config: Arc<dyn ConfigStore>,
    operations: Arc<dyn OperationStore>,
    writes: Arc<ConfigWrites>,
    /// Where the agent key is kept, and what draws a new one's seed; `None`
    /// until [`with_agent_key`](Self::with_agent_key) gives them.
    agent_key: Option<(Arc<dyn Identity>, Arc<dyn Random>)>,
}

impl TakeNewId {
    pub fn new(
        machine: Arc<dyn ThisMachine>,
        standing: Arc<MachineStanding>,
        config: Arc<dyn ConfigStore>,
        operations: Arc<dyn OperationStore>,
        writes: Arc<ConfigWrites>,
    ) -> Self {
        Self {
            machine,
            standing,
            config,
            operations,
            writes,
            agent_key: None,
        }
    }

    /// Taking a new machine ID makes a new agent key too, its seed drawn
    /// from `random` and kept by `identity`.
    #[must_use]
    pub fn with_agent_key(mut self, identity: Arc<dyn Identity>, random: Arc<dyn Random>) -> Self {
        self.agent_key = Some((identity, random));
        self
    }

    /// Where the machine stands now.
    pub fn standing(&self) -> Standing {
        self.standing.get()
    }

    /// Whether the data folder is a hub's, where only `hub-recover` records
    /// this computer (decision 137): the daemon serves as a hub, or the
    /// folder holds a hub's recovery key, which every hub makes at its
    /// first start and keeps while hub mode is off. Without the key files,
    /// as in a build that doesn't pair, only serving as a hub tells.
    pub async fn is_hub(&self) -> Result<bool, IdentityError> {
        if self.standing.is_hub() {
            return Ok(true);
        }
        match &self.agent_key {
            Some((identity, _)) => Ok(identity.recovery_key().await?.is_some()),
            None => Ok(false),
        }
    }

    /// Takes the new ID, answering it. Under the configuration's write lock,
    /// so two requests can't both take one and no change of who maintains a
    /// repository runs between the two writes. A maintenance operation still
    /// running on a repository it maintains refuses the whole take, as
    /// turning that maintenance off would be ([`Ownership::give_up`], I1).
    #[expect(
        clippy::result_large_err,
        reason = "the configuration store's own error, which the route maps to its code"
    )]
    pub async fn take(&self) -> Result<AgentId, NewIdError> {
        let _writing = self.writes.lock().await;
        if !self.standing.get().offers_new_id() {
            return Err(NewIdError::NotCopied);
        }
        if self.is_hub().await.map_err(NewIdError::AgentKey)? {
            return Err(NewIdError::Hub);
        }
        // Read before anything is written: a computer whose identifier can't
        // be read now keeps its ID and its maintenance as they are.
        let identifier = self.machine.identifier().map_err(NewIdError::Machine)?;
        let agent_key = match &self.agent_key {
            Some((identity, random)) => {
                let bytes = random.token().map_err(|unavailable| {
                    NewIdError::AgentKey(IdentityError::Unavailable {
                        file: KeyFile::AgentKey,
                        detail: unavailable.0,
                    })
                })?;
                Some((identity, SigningSeed::from_bytes(bytes)))
            }
            None => None,
        };
        let loaded = self.config.load().await.map_err(NewIdError::Config)?;
        let mut repositories = loaded.repositories().clone();
        let mut gave_up = false;
        for entry in repositories.values_mut() {
            if Ownership::owned_here(entry.maintenance) {
                // An entry that records no ID can't tell its maintenance
                // apart from another repository's: any running here keeps it.
                let running = self
                    .operations
                    .running_maintenance(entry.id.as_ref())
                    .await
                    .map_err(NewIdError::Log)?;
                entry.maintenance =
                    Ownership::give_up(running).map_err(|running| NewIdError::Busy { running })?;
                gave_up = true;
            }
        }
        // Maintenance is given up first: a new ID that then can't be written
        // leaves the copy maintaining nothing, the safe direction (I1).
        if gave_up {
            let changed = loaded
                .replacing(
                    loaded.agent().clone(),
                    loaded.hooks().clone(),
                    repositories,
                    loaded.plans().to_vec(),
                )
                .map_err(|violation| {
                    NewIdError::Config(ConfigError::Invalid {
                        file: String::new(),
                        key: None,
                        at: None,
                        problem: Problem::Violation(violation),
                        detail: String::new(),
                    })
                })?;
            self.config
                .save(&changed)
                .await
                .map_err(NewIdError::Config)?;
        }
        // The key before the ID: a write cut short between the two leaves
        // the old ID with a new key, and a copy finds itself one again at
        // its next start; never a new ID with the old key, which a hub that
        // removed the machine refuses under any ID.
        if let Some((identity, seed)) = agent_key {
            identity
                .renew_agent_key(seed)
                .await
                .map_err(NewIdError::AgentKey)?;
        }
        let id = self
            .machine
            .renew(&identifier)
            .map_err(NewIdError::Machine)?;
        self.standing.set(Standing::NewIdTaken);
        Ok(id)
    }
}

#[cfg(test)]
mod tests;

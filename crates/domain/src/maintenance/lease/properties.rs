//! A property of lease transitions (invariant I1; technical design §7.3,
//! §13.3; #2354): whatever the order of claims, renewals, releases, time
//! passing, holds after leaving, `old-hub-gone`, hub restarts and restores,
//! recovery mode and its confirmation, among a hub and one to three paired
//! machines over one or two repositories, at most one of them maintains a
//! repository at any instant.
//!
//! The hub is built from the domain's rules as the in-memory registry and
//! `RepositoryOwners` compose them in `app`: each report decided under the
//! start window and the holds after leaving the hub keeps, its answer
//! granting, renewing or leaving out each lease, or withheld in recovery
//! mode. Each machine takes the answer into its [`HeldLeases`] and is judged
//! by [`maintenance_needs`] and [`HeldLeases::holds`], the hub's own
//! maintenance by [`RepositoryOwnership::own_maintenance`]. One clock serves
//! every machine. A machine may start the history just after leaving
//! another hub for this one, its hold after leaving still running, so the
//! hub hears holds over repositories other machines lease from the first
//! steps. A restore of a copy that decision 207 lists as a known
//! limit (one missing a machine's first report of a repository, or one older
//! than a confirmation of recovery mode) is left out of the histories.
//!
//! The holds after leaving are checked against the model's own times, not
//! the code under test: each machine's hold runs [`HELD_FOR`] from when it
//! last left (decision 213), and the hub honors each hold it heard in a
//! `Hello` until the end the model computed for it (decision 218).

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use crate::fleet::{GENERATION, KEY_BYTES, PublicKey, SIGNATURE_BYTES, Signature};
use crate::maintenance::{
    ClaimOutcome, Grant, HeardHoldAfterLeaving, HeldLeases, HoldAfterLeaving, HoldEnding,
    HubRecovery, LEASE_GRACE, LEASE_LIFE, Lease, LeaseEpoch, MaintenanceNeeds, OldHubGone, Others,
    PinnedHub, ProvenFloor, RepoGrants, RepositoryOwnership, RepositoryReport, RepositoryReports,
    StartWindow, held_epoch, held_over, latest_among, maintenance_needs, report_counts,
};
use crate::planning::Maintenance;
use crate::{AgentId, RepositoryId, SignedDuration, Timestamp, Uuid};

/// The most machines paired with the hub, the hub not counted.
const MOST_MACHINES: usize = 3;

/// The most repositories they share.
const MOST_REPOSITORIES: usize = 2;

/// The most steps in one history.
const MOST_STEPS: usize = 50;

/// How long a machine's hold after leaving runs, as decision 213 states it:
/// a lease's life of 7 days and the hour the hub counts a lease past its
/// expiry, written apart from the code under test.
const HELD_FOR: SignedDuration = SignedDuration::from_hours(7 * 24 + 1);

/// How far the clock moves in one step: a little, up to the hour of grace,
/// days, and a lease's life with and without its grace, so expiries, the
/// grace, the hold after leaving and the start window are each crossed and
/// met exactly.
const SPANS: [SignedDuration; 7] = [
    SignedDuration::from_mins(1),
    SignedDuration::from_mins(59),
    SignedDuration::from_hours(1),
    SignedDuration::from_hours(24),
    SignedDuration::from_hours(3 * 24),
    LEASE_LIFE,
    LEASE_LIFE.saturating_add(LEASE_GRACE),
];

fn agent(number: u128) -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(number))
}

/// The machine the hub runs as.
fn the_hub() -> AgentId {
    agent(100)
}

fn repository(index: usize) -> RepositoryId {
    let digit = ["a", "b"][index];
    RepositoryId::parse(&digit.repeat(64)).expect("a repository ID")
}

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; KEY_BYTES]).expect("a key")
}

/// The hub of the history, the same key across its restores.
fn our_hub() -> PublicKey {
    key(0x11)
}

/// A hub a machine paired with before it came to this one.
fn another_hub() -> PublicKey {
    key(0x22)
}

/// The hub's signature over each lease entry: a machine shows it back as
/// the proof of its floor, and the hub, its key unchanged, always checks it.
fn signature() -> Signature {
    Signature::from_bytes([0; SIGNATURE_BYTES]).expect("a signature")
}

/// One event of a lease history. A machine or repository index wraps
/// around the history's own count.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// The clock moves on by one of [`SPANS`].
    Wait(usize),
    /// A machine asks for `request` on a repository, or stops using it.
    Ask {
        machine: usize,
        repository: usize,
        request: Option<Maintenance>,
    },
    /// A paired machine's daemon syncs: its `Hello`, its report of every
    /// repository it uses, and the hub's answer taken.
    Sync(usize),
    /// A paired machine syncs, and the hub decides its report, but the
    /// answer is lost: the machine keeps the leases it held, as a dropped
    /// call leaves them (decision 194).
    Lost(usize),
    /// A paired machine's connection ends after its `Hello`.
    Hello(usize),
    /// A paired machine lets go of its lease on a repository, and the hub
    /// takes its release; or, when `stale`, a release the machine sent
    /// before a restore reaches the hub after it, naming the epoch the hub
    /// now gave another agent.
    Release {
        machine: usize,
        repository: usize,
        stale: bool,
    },
    /// A paired machine's pin keeps a forked recovery, or can't be read, or
    /// is whole again.
    Pin { machine: usize, pinned: PinnedHub },
    /// The hub's own maintenance of a repository starts, claiming it.
    HubClaims(usize),
    /// A paired machine leaves the hub with `ladderback unpair`.
    Unpair(usize),
    /// A machine that isn't paired pairs with another hub and leaves it.
    LeaveAnotherHub(usize),
    /// A machine that isn't paired pairs with the hub.
    Pair(usize),
    /// A machine's person says, with `ladderback old-hub-gone`, that the hub
    /// its hold after leaving names is gone.
    OldHubGone(usize),
    /// The hub's database is copied.
    Backup,
    /// The hub restarts on one of the copies.
    Restore(usize),
    /// The hub restarts on its own database.
    Restart,
    /// A person confirms the old hub is stopped or gone, ending recovery
    /// mode.
    EndRecovery,
}

fn request() -> impl Strategy<Value = Option<Maintenance>> {
    prop_oneof![
        3 => Just(Some(Maintenance::Local)),
        1 => Just(Some(Maintenance::Hub)),
        1 => Just(Some(Maintenance::None)),
        1 => Just(None),
    ]
}

fn pinned() -> impl Strategy<Value = PinnedHub> {
    prop_oneof![
        2 => Just(PinnedHub::Hub { forked: false }),
        1 => Just(PinnedHub::Hub { forked: true }),
        1 => Just(PinnedHub::Unreadable),
    ]
}

/// Syncs, the hub's claims, backups and restores are weighted up, and waits
/// down, so a hold heard while another machine holds a lease (the
/// withdrawal), a restore that rewinds a live lease (recovery mode) and the
/// hub's claim in its start window are each reached in many of the cases.
fn step() -> impl Strategy<Value = Step> {
    let machine = 0..MOST_MACHINES;
    let repository = 0..MOST_REPOSITORIES;
    prop_oneof![
        3 => (0..SPANS.len()).prop_map(Step::Wait),
        2 => (machine.clone(), repository.clone(), request()).prop_map(
            |(machine, repository, request)| Step::Ask { machine, repository, request }
        ),
        10 => machine.clone().prop_map(Step::Sync),
        2 => machine.clone().prop_map(Step::Lost),
        1 => machine.clone().prop_map(Step::Hello),
        1 => (machine.clone(), repository.clone(), any::<bool>())
            .prop_map(|(machine, repository, stale)| Step::Release { machine, repository, stale }),
        1 => (machine.clone(), pinned())
            .prop_map(|(machine, pinned)| Step::Pin { machine, pinned }),
        4 => repository.prop_map(Step::HubClaims),
        1 => machine.clone().prop_map(Step::Unpair),
        1 => machine.clone().prop_map(Step::LeaveAnotherHub),
        1 => machine.clone().prop_map(Step::Pair),
        1 => machine.prop_map(Step::OldHubGone),
        3 => Just(Step::Backup),
        3 => (0..4usize).prop_map(Step::Restore),
        1 => Just(Step::Restart),
        1 => Just(Step::EndRecovery),
    ]
}

/// A paired machine and what it keeps.
#[derive(Debug)]
struct Machine {
    id: AgentId,
    paired: bool,
    /// Its pin: [`PinnedHub::NoHub`] while it isn't paired.
    pinned: PinnedHub,
    /// What it asks for on each repository; none when it doesn't use it.
    asks: [Option<Maintenance>; MOST_REPOSITORIES],
    leases: HeldLeases,
    left: Option<HoldAfterLeaving>,
    said: Option<OldHubGone>,
}

/// A hold after leaving as the hub keeps it.
#[derive(Clone, Copy, Debug)]
struct KeptHold {
    until: Timestamp,
    /// Whether the machine reported since the hold began.
    reported: bool,
}

/// What the hub's database keeps, as the in-memory registry does, and a
/// copy of it restores.
#[derive(Clone, Debug, Default)]
struct Registry {
    owners: BTreeMap<RepositoryId, RepositoryOwnership>,
    /// Each machine's last report, and when the hub took it.
    reports: BTreeMap<AgentId, (Vec<RepositoryId>, Timestamp)>,
    /// Every machine whose reports ever named each repository.
    reporters: BTreeMap<RepositoryId, BTreeSet<AgentId>>,
    recovery: HubRecovery,
    holds: BTreeMap<AgentId, KeptHold>,
}

impl Registry {
    /// Every hold that runs at `now`, each awaited while its machine,
    /// among `approved`, hasn't reported since it began.
    fn running(&self, approved: &BTreeSet<AgentId>, now: Timestamp) -> Vec<HeardHoldAfterLeaving> {
        self.holds
            .iter()
            .map(|(agent, hold)| HeardHoldAfterLeaving {
                agent_id: *agent,
                until: hold.until,
                awaited: !hold.reported && approved.contains(agent),
            })
            .filter(|hold| hold.holds(now))
            .collect()
    }

    fn reporters(&self, repository: &RepositoryId) -> BTreeSet<AgentId> {
        self.reporters.get(repository).cloned().unwrap_or_default()
    }

    fn ownership(&self, repository: &RepositoryId) -> RepositoryOwnership {
        self.owners
            .get(repository)
            .cloned()
            .unwrap_or_else(|| RepositoryOwnership::new(repository.clone()))
    }

    fn ownership_mut(&mut self, repository: &RepositoryId) -> &mut RepositoryOwnership {
        self.owners
            .entry(repository.clone())
            .or_insert_with(|| RepositoryOwnership::new(repository.clone()))
    }

    /// Keeps that `agent` is held after leaving until `until`, the later
    /// end of a hold that still runs winning; a new hold waits for the
    /// machine's report again.
    fn hear_hold(&mut self, agent: AgentId, until: Timestamp, now: Timestamp) {
        let running = self
            .holds
            .get(&agent)
            .map(|hold| hold.until)
            .filter(|end| now < *end);
        let hold = match running {
            Some(end) => KeptHold {
                until: end.max(until),
                reported: self.holds.get(&agent).is_some_and(|hold| hold.reported),
            },
            None => KeptHold {
                until,
                reported: false,
            },
        };
        self.holds.insert(agent, hold);
    }
}

/// A copy of the hub's database, how many confirmations of recovery mode
/// came before it, and what the model knew the hub kept then.
#[derive(Debug)]
struct Saved {
    registry: Registry,
    confirmations: u32,
    heard: BTreeMap<AgentId, HeardHold>,
    epochs: BTreeMap<RepositoryId, (LeaseEpoch, AgentId)>,
}

#[derive(Debug)]
struct Hub {
    registry: Registry,
    window: StartWindow,
    started: Timestamp,
    copies: Vec<Saved>,
}

/// The lease the hub's last answer taken told a machine of.
#[derive(Clone, Copy, Debug)]
struct Told {
    epoch: LeaseEpoch,
    expires_at: Timestamp,
    /// How many restores of the hub came before it.
    restores: u32,
}

/// A machine's hold after leaving as the model computes it, apart from the
/// code under test; or the statement that ended one.
#[derive(Clone, Copy, Debug)]
struct Left {
    /// When it ends: [`HELD_FOR`] after the machine last left.
    until: Timestamp,
    /// The hub it names: the one left, when the machine could read its pin
    /// and no earlier hold naming another still ran.
    hub: Option<PublicKey>,
}

/// A hold after leaving the hub heard in a `Hello`, as the model computes
/// it.
#[derive(Clone, Copy, Debug)]
struct HeardHold {
    /// When the machine's hold ends, by the model.
    until: Timestamp,
    /// Whether the machine reported since the hub first heard it.
    reported: bool,
}

/// What the history did, as the invariants need it apart from what the hub
/// and the machines keep.
#[derive(Debug, Default)]
struct Model {
    /// Each machine's hold after leaving.
    left: BTreeMap<AgentId, Left>,
    /// When each machine last left this hub, until its person says the hub
    /// it left is gone.
    unpaired: BTreeMap<AgentId, Timestamp>,
    /// Each machine's statement that the hub its hold named is gone.
    said: BTreeMap<AgentId, Left>,
    /// The holds after leaving the hub heard in `Hello`s.
    heard: BTreeMap<AgentId, HeardHold>,
    /// When the hub last granted or renewed each holder's lease at each
    /// epoch of each repository.
    renewed: BTreeMap<(RepositoryId, AgentId, LeaseEpoch), Timestamp>,
    /// The latest epoch the hub gave on each repository since it was last
    /// restored, and its holder.
    epochs: BTreeMap<RepositoryId, (LeaseEpoch, AgentId)>,
    told: BTreeMap<(AgentId, RepositoryId), Told>,
    /// The latest expiry the hub's own claims gave each epoch of each
    /// repository.
    own: BTreeMap<(RepositoryId, LeaseEpoch), Timestamp>,
    restores: u32,
    confirmations: u32,
    /// The step at which each machine last took the hub's answer.
    taken: BTreeMap<AgentId, usize>,
    /// The step since which a hold the hub keeps for a machine has covered
    /// each repository that machine reported.
    covered: BTreeMap<(AgentId, RepositoryId), usize>,
}

impl Model {
    /// When `machine`'s hold after leaving ends, while it runs at `now`.
    fn held(&self, machine: AgentId, now: Timestamp) -> Option<Left> {
        self.left
            .get(&machine)
            .copied()
            .filter(|left| now < left.until)
    }

    /// `machine` leaves `hub`, none when it can't read its pin, at `now`:
    /// held for [`HELD_FOR`], never less than a hold that still runs, which
    /// keeps naming the hub only when both name it.
    fn leave(&mut self, machine: AgentId, hub: Option<PublicKey>, now: Timestamp) {
        let until = now.checked_add(HELD_FOR).expect("a time");
        let left = match self.held(machine, now) {
            Some(earlier) => Left {
                until: earlier.until.max(until),
                hub: hub.filter(|_| earlier.hub == hub),
            },
            None => Left { until, hub },
        };
        self.left.insert(machine, left);
        self.said.remove(&machine);
    }

    /// A paired machine's `Hello` at `now`: the hub hears its running hold,
    /// unless the hold names this hub, whose leases it knows; a new one
    /// awaits its report, a later end extends one that runs. With no hold
    /// running, its statement that another hub is gone, while it stands,
    /// drops the hold the hub kept.
    fn hello(&mut self, machine: AgentId, now: Timestamp) {
        match self.held(machine, now) {
            Some(left) if left.hub == Some(our_hub()) => {}
            Some(left) => {
                let hold = match self.heard.get(&machine).filter(|hold| now < hold.until) {
                    Some(running) => HeardHold {
                        until: running.until.max(left.until),
                        reported: running.reported,
                    },
                    None => HeardHold {
                        until: left.until,
                        reported: false,
                    },
                };
                self.heard.insert(machine, hold);
            }
            None => {
                let gone = self
                    .said
                    .get(&machine)
                    .is_some_and(|said| now < said.until && said.hub != Some(our_hub()));
                if gone {
                    self.heard.remove(&machine);
                }
            }
        }
    }

    /// The hold the hub heard that covers a repository `reporters` named,
    /// at `now`: one that runs, of a machine that reported it, or that
    /// hasn't reported since the hub first heard the hold.
    fn heard_over(
        &self,
        reporters: &BTreeSet<AgentId>,
        now: Timestamp,
    ) -> Option<(AgentId, HeardHold)> {
        self.heard
            .iter()
            .find(|(agent, hold)| now < hold.until && (!hold.reported || reporters.contains(agent)))
            .map(|(agent, hold)| (*agent, *hold))
    }

    /// The hub gives `holder` `lease` on `repository` at `now`: a new
    /// lease when `granted`, renewed when `renewed`. Between restores a
    /// repository's epochs only rise, and each names one holder.
    fn given(
        &mut self,
        repository: &RepositoryId,
        holder: AgentId,
        lease: Lease,
        granted: bool,
        renewed: bool,
        now: Timestamp,
    ) -> Result<(), TestCaseError> {
        if let Some((epoch, by)) = self.epochs.get(repository).copied() {
            prop_assert!(
                lease.epoch > epoch || (!granted && lease.epoch == epoch && by == holder),
                "the hub gave {holder:?} {repository:?} at epoch {:?} after it gave {by:?} \
                 epoch {epoch:?}",
                lease.epoch
            );
        }
        self.epochs
            .insert(repository.clone(), (lease.epoch, holder));
        if renewed {
            self.renewed
                .insert((repository.clone(), holder, lease.epoch), now);
        }
        Ok(())
    }
}

/// What a machine may do on a repository now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Permit {
    Refused,
    /// It isn't paired, and maintains what it asks for: no hub's lease
    /// counts it.
    Alone,
    Lease(LeaseEpoch),
}

impl Permit {
    /// The epoch of the lease that permits, if one does.
    const fn epoch(self) -> Option<LeaseEpoch> {
        match self {
            Self::Lease(epoch) => Some(epoch),
            Self::Refused | Self::Alone => None,
        }
    }
}

#[derive(Debug)]
struct World {
    now: Timestamp,
    step: usize,
    machines: Vec<Machine>,
    repositories: Vec<RepositoryId>,
    /// Every machine, approved before the history starts; the hub doesn't
    /// remove one.
    approved: BTreeSet<AgentId>,
    hub: Hub,
    model: Model,
}

impl World {
    /// A hub and `machines` paired machines over `repositories`; the
    /// machines `arrived` marks paired with it just after leaving another
    /// hub, their holds after leaving running.
    fn new(machines: usize, repositories: usize, arrived: &[bool]) -> Self {
        let now = Timestamp::from_second(1_800_000_000).expect("a time");
        let machines: Vec<Machine> = (1..=machines)
            .zip(arrived)
            .map(|(number, arrived)| Machine {
                id: agent(u128::try_from(number).expect("a machine number")),
                paired: true,
                pinned: PinnedHub::Hub { forked: false },
                asks: [Some(Maintenance::Local); MOST_REPOSITORIES],
                leases: HeldLeases::default(),
                left: arrived.then(|| HoldAfterLeaving::on_leaving(Some(another_hub()), now)),
                said: None,
            })
            .collect();
        let mut model = Model::default();
        for machine in machines.iter().filter(|machine| machine.left.is_some()) {
            model.leave(machine.id, Some(another_hub()), now);
        }
        Self {
            now,
            step: 0,
            approved: machines.iter().map(|machine| machine.id).collect(),
            machines,
            repositories: (0..repositories).map(repository).collect(),
            hub: Hub {
                registry: Registry::default(),
                window: StartWindow::default(),
                started: now,
                copies: Vec::new(),
            },
            model,
        }
    }

    fn machine(&self, index: usize) -> usize {
        index % self.machines.len()
    }

    fn repository(&self, index: usize) -> RepositoryId {
        self.repositories[index % self.repositories.len()].clone()
    }

    fn apply(&mut self, step: Step) -> Result<(), TestCaseError> {
        match step {
            Step::Wait(span) => {
                self.now = self.now.checked_add(SPANS[span]).expect("a time");
            }
            Step::Ask {
                machine,
                repository,
                request,
            } => {
                let machine = self.machine(machine);
                let repository = repository % self.repositories.len();
                self.machines[machine].asks[repository] = request;
            }
            Step::Sync(machine) => self.sync(self.machine(machine), true)?,
            Step::Lost(machine) => self.sync(self.machine(machine), false)?,
            Step::Hello(machine) => self.hello(self.machine(machine)),
            Step::Release {
                machine,
                repository,
                stale: true,
            } => {
                let repository = self.repository(repository);
                let id = self.machines[self.machine(machine)].id;
                if let Some(ownership) = self.hub.registry.owners.get_mut(&repository)
                    && let Some(lease) = ownership.lease
                    && lease.holder != id
                {
                    // Refused: the machine doesn't hold that lease, which
                    // stays as it was.
                    let released = ownership.release(id, lease.epoch);
                    prop_assert!(
                        released.is_err() && ownership.lease == Some(lease),
                        "{id:?}'s release of {repository:?} at {:?}, which {:?} holds, left {:?}",
                        lease.epoch,
                        lease.holder,
                        ownership.lease
                    );
                }
            }
            Step::Release {
                machine,
                repository,
                stale: false,
            } => {
                let repository = self.repository(repository);
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                if let Some(lease) = machine.leases.lease(&repository).copied() {
                    machine.leases.released(&repository, lease.epoch);
                    if let Some(ownership) = self.hub.registry.owners.get_mut(&repository) {
                        // The holder's release of the lease the hub keeps
                        // ends it; a release of an epoch the hub doesn't
                        // count changes nothing.
                        let kept = ownership.lease;
                        let own = kept.is_some_and(|kept| {
                            kept.holder == machine.id && kept.epoch == lease.epoch
                        });
                        let released = ownership.release(machine.id, lease.epoch);
                        prop_assert_eq!(
                            (released.is_ok(), ownership.lease),
                            if own { (true, None) } else { (false, kept) },
                            "{:?}'s release of {:?} at {:?}",
                            machine.id,
                            repository,
                            lease.epoch
                        );
                    }
                    self.model.told.remove(&(machine.id, repository));
                }
            }
            Step::Pin { machine, pinned } => {
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                if machine.paired {
                    machine.pinned = pinned;
                }
            }
            Step::HubClaims(repository) => self.hub_claims(&self.repository(repository))?,
            Step::Unpair(machine) => {
                let now = self.now;
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                if machine.paired {
                    // The hold names the hub left only when the pin reads.
                    let hub = (machine.pinned != PinnedHub::Unreadable).then(our_hub);
                    machine.paired = false;
                    machine.pinned = PinnedHub::NoHub;
                    machine.leases = HeldLeases::default();
                    machine.left = Some(HoldAfterLeaving::on_leaving(hub, now).after(machine.left));
                    machine.said = None;
                    let id = machine.id;
                    self.model.leave(id, hub, now);
                    self.model.unpaired.insert(id, now);
                    self.model.told.retain(|(holder, _), _| *holder != id);
                }
            }
            Step::LeaveAnotherHub(machine) => {
                let now = self.now;
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                if !machine.paired {
                    machine.left = Some(
                        HoldAfterLeaving::on_leaving(Some(another_hub()), now).after(machine.left),
                    );
                    machine.said = None;
                    self.model.leave(machine.id, Some(another_hub()), now);
                }
            }
            Step::Pair(machine) => {
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                if !machine.paired {
                    machine.paired = true;
                    machine.pinned = PinnedHub::Hub { forked: false };
                    machine.leases = HeldLeases::default();
                    if machine.said.is_some_and(|said| said.hub == Some(our_hub())) {
                        machine.said = None;
                    }
                    let id = machine.id;
                    if self
                        .model
                        .said
                        .get(&id)
                        .is_some_and(|said| said.hub == Some(our_hub()))
                    {
                        self.model.said.remove(&id);
                    }
                }
            }
            Step::OldHubGone(machine) => {
                let now = self.now;
                let index = self.machine(machine);
                let machine = &mut self.machines[index];
                // Refused while the machine pins the hub its hold names.
                if let Some(left) = self.model.held(machine.id, now)
                    && !(machine.paired && left.hub == Some(our_hub()))
                {
                    if let Some(hold) = machine.left {
                        machine.said = Some(OldHubGone::stated(&HoldEnding::Kept(hold), now));
                    }
                    machine.left = None;
                    self.model.left.remove(&machine.id);
                    self.model.unpaired.remove(&machine.id);
                    self.model.said.insert(machine.id, left);
                }
            }
            Step::Backup => self.hub.copies.push(Saved {
                registry: self.hub.registry.clone(),
                confirmations: self.model.confirmations,
                heard: self.model.heard.clone(),
                epochs: self.model.epochs.clone(),
            }),
            Step::Restore(copy) => self.restore(copy),
            Step::Restart => self.restart(),
            Step::EndRecovery => {
                let registry = &mut self.hub.registry;
                let recovery = std::mem::take(&mut registry.recovery);
                for floor in recovery.floors() {
                    registry.ownership_mut(&floor.repository).recover(floor);
                }
                if recovery.is_on() {
                    self.model.confirmations += 1;
                }
            }
        }
        Ok(())
    }

    /// The hub restarts on its own database: its start window opens.
    fn restart(&mut self) {
        let registry = &self.hub.registry;
        let uses = registry.reports.iter().flat_map(|(agent, (named, _))| {
            named.iter().map(|repository| (*agent, repository.clone()))
        });
        self.hub.window = StartWindow::new(uses, self.approved.iter().copied());
        self.hub.started = self.now;
    }

    /// The hub restarts on one of its copies, unless decision 207 lists
    /// that restore as a known limit: a copy missing a machine's first
    /// report of a repository, or older than a confirmation of recovery
    /// mode, may give the hub its own lease on a repository a machine
    /// holds, until the machine's next report finds it.
    fn restore(&mut self, copy: usize) {
        let Some(copy) = self.hub.copies.get(copy % self.hub.copies.len().max(1)) else {
            return;
        };
        let reporters_kept = self
            .hub
            .registry
            .reporters
            .iter()
            .all(|(repository, live)| live.is_subset(&copy.registry.reporters(repository)));
        if copy.confirmations != self.model.confirmations || !reporters_kept {
            return;
        }
        self.hub.registry = copy.registry.clone();
        self.model.heard = copy.heard.clone();
        self.model.epochs = copy.epochs.clone();
        self.model.restores += 1;
        self.restart();
    }

    /// The start window as a report or claim of `agent` finds it now.
    fn window(&mut self, agent: AgentId) -> StartWindow {
        self.hub
            .window
            .pass(self.now.duration_since(self.hub.started));
        let mut window = self.hub.window.clone();
        window.heard(agent);
        window
    }

    /// A paired machine's `Hello`: what is left of its hold after leaving,
    /// and its statement that the hub the hold named is gone.
    fn hello(&mut self, machine: usize) {
        let now = self.now;
        let machine = &self.machines[machine];
        if !matches!(machine.pinned, PinnedHub::Hub { .. }) {
            return;
        }
        self.model.hello(machine.id, now);
        let held = machine.left.and_then(|hold| hold.reported(now));
        let gone = machine
            .said
            .is_some_and(|said| said.stands(now) && said.hub != Some(our_hub()));
        match held {
            // The machine left this hub, whose leases it knows.
            Some(held) if held.hub() == Some(our_hub()) => {}
            Some(held) => self
                .hub
                .registry
                .hear_hold(machine.id, held.until(now), now),
            None if gone => {
                self.hub.registry.holds.remove(&machine.id);
            }
            None => {}
        }
    }

    /// `index`'s sync; the hub's answer reaches it only when `answered`.
    fn sync(&mut self, index: usize, answered: bool) -> Result<(), TestCaseError> {
        if !matches!(self.machines[index].pinned, PinnedHub::Hub { .. }) {
            return Ok(());
        }
        self.hello(index);
        let now = self.now;
        let machine = &self.machines[index];
        let id = machine.id;
        if let Some(hold) = self.model.heard.get_mut(&id) {
            hold.reported = true;
        }
        let reports =
            RepositoryReports::new(self.repositories.iter().zip(machine.asks).filter_map(
                |(repository, ask)| {
                    ask.map(|request| RepositoryReport {
                        repository: repository.clone(),
                        request,
                        holds_other_agents_snapshots: false,
                        floor: machine.leases.reported_floor(repository, now),
                    })
                },
            ));
        let Some(given) = self.decide(id, &reports)? else {
            return Ok(());
        };
        for (repository, _) in &given {
            self.no_other_maintains(repository, id)?;
        }
        if !answered {
            return Ok(());
        }
        let grants = RepoGrants {
            generation: GENERATION,
            signed_at: now,
            grants: given
                .iter()
                .map(|(repository, lease)| Grant {
                    repository: repository.clone(),
                    epoch: lease.epoch,
                    expires_at: lease.expires_at,
                    signature: signature(),
                })
                .collect(),
            refused: Vec::new(),
            deferred: Vec::new(),
        };
        self.machines[index].leases.take(&grants, 0, now);
        self.model.taken.insert(id, self.step);
        self.model.told.retain(|(holder, _), _| *holder != id);
        for (repository, lease) in given {
            let told = Told {
                epoch: lease.epoch,
                expires_at: lease.expires_at,
                restores: self.model.restores,
            };
            self.model.told.insert((id, repository), told);
        }
        Ok(())
    }

    /// The hub decides `agent`'s `reports` and answers with every lease it
    /// then holds and claimed; none in recovery mode, when it withholds
    /// its grants.
    fn decide(
        &mut self,
        agent: AgentId,
        reports: &RepositoryReports,
    ) -> Result<Option<Vec<(RepositoryId, Lease)>>, TestCaseError> {
        let now = self.now;
        let window = self.window(agent);
        let proven: Vec<ProvenFloor> = reports
            .entries()
            .iter()
            .filter_map(|entry| {
                entry.floor.map(|floor| ProvenFloor {
                    repository: entry.repository.clone(),
                    holder: agent,
                    epoch: floor.epoch,
                    expires_at: floor.expires_at,
                    held: floor.held,
                    outranked: false,
                })
            })
            .collect();
        let registry = &mut self.hub.registry;
        if let Some(hold) = registry.holds.get_mut(&agent) {
            hold.reported = true;
        }
        let holds = registry.running(&self.approved, now);
        for floor in &proven {
            let ownership = registry.ownership(&floor.repository);
            registry.recovery.hear(&ownership, floor);
        }
        let named = reports
            .entries()
            .iter()
            .map(|entry| entry.repository.clone());
        registry.reports.insert(agent, (named.collect(), now));
        for entry in reports.entries() {
            registry
                .reporters
                .entry(entry.repository.clone())
                .or_default()
                .insert(agent);
        }
        let mut given = Vec::new();
        for entry in reports.entries() {
            let outcome = if registry.recovery.is_on() {
                registry.recovery.decide(entry.request)
            } else {
                let others_report = registry.reports.iter().any(|(other, (named, at))| {
                    *other != agent && report_counts(*at, now) && named.contains(&entry.repository)
                });
                let others = Others {
                    shared: entry.shared(others_report),
                    held: held_over(&holds, &registry.reporters(&entry.repository), agent, now),
                };
                let held = held_epoch(&proven, &entry.repository);
                registry.ownership_mut(&entry.repository).claim_proving(
                    &window,
                    agent,
                    entry.request,
                    others,
                    held,
                    now,
                )
            };
            let (lease, granted, renewed) = match outcome {
                ClaimOutcome::Granted(lease) => (lease, true, true),
                ClaimOutcome::Renewed(lease) => (lease, false, true),
                ClaimOutcome::Unrenewed(lease) => (lease, false, false),
                ClaimOutcome::Refused(_) | ClaimOutcome::NoClaim => continue,
            };
            if granted {
                // No new lease while another machine's hold the hub heard
                // runs and that machine hasn't reported since, as the hub
                // can't yet tell which repositories it uses (#2078).
                let awaited = self
                    .model
                    .heard
                    .iter()
                    .find(|(held, hold)| **held != agent && now < hold.until && !hold.reported);
                prop_assert!(
                    awaited.is_none(),
                    "the hub granted {agent:?} {:?} while {awaited:?} hasn't reported",
                    entry.repository
                );
            }
            self.model
                .given(&entry.repository, agent, lease, granted, renewed, now)?;
            given.push((entry.repository.clone(), lease));
        }
        self.hub.window.heard(agent);
        Ok((!self.hub.registry.recovery.is_on()).then_some(given))
    }

    /// The hub's own maintenance of `repository` starts, claiming it in the
    /// registry; nothing in recovery mode.
    fn hub_claims(&mut self, repository: &RepositoryId) -> Result<(), TestCaseError> {
        if self.hub.registry.recovery.is_on() {
            return Ok(());
        }
        let now = self.now;
        let window = self.window(the_hub());
        let registry = &mut self.hub.registry;
        let reporters = registry.reporters(repository);
        let held = latest_among(
            &registry.running(&self.approved, now),
            &reporters,
            the_hub(),
            now,
        );
        let granted = registry.ownership(repository).binding(now).is_none();
        let claimed = registry.ownership_mut(repository).claim_by_hub(
            &window,
            &reporters,
            held,
            the_hub(),
            now,
        );
        if let Ok(lease) = claimed {
            // No hold the hub heard covers what it gives itself (#2078).
            let covering = self.model.heard_over(&reporters, now);
            prop_assert!(
                covering.is_none(),
                "the hub gave itself {repository:?} while {covering:?} holds it"
            );
            self.model
                .given(repository, the_hub(), lease, granted, true, now)?;
            self.no_other_maintains(repository, the_hub())?;
            let expiry = self
                .model
                .own
                .entry((repository.clone(), lease.epoch))
                .or_insert(lease.expires_at);
            *expiry = (*expiry).max(lease.expires_at);
        }
        Ok(())
    }

    /// What `machine` may do on `repository` now: a check when
    /// `reads_only`, other maintenance otherwise.
    fn permit(&self, machine: &Machine, repository: &RepositoryId, reads_only: bool) -> Permit {
        match maintenance_needs(machine.left.as_ref(), machine.pinned, reads_only, self.now) {
            Err(_) => Permit::Refused,
            Ok(MaintenanceNeeds::Nothing) => Permit::Alone,
            Ok(MaintenanceNeeds::Lease) => machine
                .leases
                .holds(repository, self.now)
                .map_or(Permit::Refused, Permit::Lease),
        }
    }

    /// The epoch of the lease under which `machine` may maintain
    /// `repository` now, by either path: a check, or other maintenance.
    fn leased(&self, machine: &Machine, repository: &RepositoryId) -> Option<LeaseEpoch> {
        self.permit(machine, repository, true)
            .epoch()
            .or_else(|| self.permit(machine, repository, false).epoch())
    }

    /// The epoch the hub's own maintenance of `repository` runs under now,
    /// judged as a prune's first delete judges it; none when it may not.
    fn hub_permit(&self, repository: &RepositoryId) -> Option<LeaseEpoch> {
        let registry = &self.hub.registry;
        if registry.recovery.is_on() {
            return None;
        }
        let held = latest_among(
            &registry.running(&self.approved, self.now),
            &registry.reporters(repository),
            the_hub(),
            self.now,
        );
        registry
            .ownership(repository)
            .own_maintenance(held, the_hub(), self.now)
            .ok()
            .flatten()
    }

    /// The hub's view and the machines' never both grant: as the hub gives
    /// `grantee` a lease on `repository`, the hub's own or in an answer,
    /// nobody else maintains it.
    fn no_other_maintains(
        &self,
        repository: &RepositoryId,
        grantee: AgentId,
    ) -> Result<(), TestCaseError> {
        for machine in self.machines.iter().filter(|machine| machine.id != grantee) {
            let leased = self.leased(machine, repository);
            prop_assert!(
                leased.is_none(),
                "the hub gave {grantee:?} {repository:?} while {:?} holds it at {leased:?}",
                machine.id
            );
        }
        if grantee != the_hub() {
            prop_assert_eq!(
                self.hub_permit(repository),
                None,
                "the hub gave {:?} {:?} while its own maintenance holds it",
                grantee,
                repository
            );
        }
        Ok(())
    }

    /// Notes since when each hold the hub heard covers each repository its
    /// machine reported, then checks every invariant at this instant.
    fn check(&mut self) -> Result<(), TestCaseError> {
        let now = self.now;
        let registry = &self.hub.registry;
        let covered: BTreeSet<(AgentId, RepositoryId)> = self
            .model
            .heard
            .iter()
            .filter(|(_, hold)| now < hold.until)
            .flat_map(|(agent, _)| {
                self.repositories
                    .iter()
                    .filter(|repository| registry.reporters(repository).contains(agent))
                    .map(|repository| (*agent, repository.clone()))
            })
            .collect();
        self.model.covered.retain(|pair, _| covered.contains(pair));
        for pair in covered {
            self.model.covered.entry(pair).or_insert(self.step);
        }
        for repository in &self.repositories {
            let reporters = registry.reporters(repository);
            let mut owners = Vec::new();
            if let Some(epoch) = self.hub_permit(repository) {
                owners.push((the_hub(), epoch));
                // The hub's own lease permits only while it binds, an hour
                // past its expiry (decision 207).
                let expiry = self.model.own.get(&(repository.clone(), epoch));
                prop_assert!(
                    expiry.is_some_and(|expiry| expiry
                        .checked_add(LEASE_GRACE)
                        .is_ok_and(|end| now < end)),
                    "the hub maintains {repository:?} under epoch {epoch:?}, which its claims \
                     didn't give it until now"
                );
                // A hold the hub heard of a machine that reported the
                // repository, or that hasn't reported since, holds its own
                // maintenance until the hold's end (decision 218).
                let covering = self.model.heard_over(&reporters, now);
                prop_assert!(
                    covering.is_none(),
                    "the hub maintains {repository:?} while {covering:?} holds it"
                );
            }
            // Machines that maintain alone, their holds over, and when each
            // last left this hub.
            let mut alone = Vec::new();
            for machine in &self.machines {
                let check = self.permit(machine, repository, true);
                let run = self.permit(machine, repository, false);
                if let Some(left) = self.model.held(machine.id, now) {
                    // Held after leaving, it maintains nothing, paired or
                    // not, whatever it holds (decision 213).
                    prop_assert!(
                        check == Permit::Refused && run == Permit::Refused,
                        "{:?} is held after leaving until {:?}, but may check ({check:?}) or \
                         maintain ({run:?})",
                        machine.id,
                        left.until
                    );
                } else if !machine.paired {
                    prop_assert!(
                        check == Permit::Alone && run == Permit::Alone,
                        "{:?} isn't paired or held, but may check ({check:?}) or maintain \
                         ({run:?})",
                        machine.id
                    );
                    if let Some(left_at) = self.model.unpaired.get(&machine.id) {
                        alone.push((machine.id, *left_at));
                    }
                } else {
                    // A paired machine needs a lease; with its pin forked or
                    // unreadable it may only check (decision 212).
                    prop_assert!(
                        check != Permit::Alone && run != Permit::Alone,
                        "{:?} is paired, but needs no lease to check ({check:?}) or maintain \
                         ({run:?})",
                        machine.id
                    );
                    if machine.pinned != (PinnedHub::Hub { forked: false }) {
                        prop_assert_eq!(
                            run,
                            Permit::Refused,
                            "{:?} maintains beyond a check with its pin {:?}",
                            machine.id,
                            machine.pinned
                        );
                    }
                }
                // Counted once, whichever path its lease permits.
                let Some(epoch) = check.epoch().or(run.epoch()) else {
                    continue;
                };
                owners.push((machine.id, epoch));
                // An expired lease never permits: only the epoch the hub's
                // last answer told, before its expiry.
                let told = self.model.told.get(&(machine.id, repository.clone()));
                prop_assert!(
                    told.is_some_and(|told| told.epoch == epoch && now < told.expires_at),
                    "{:?} maintains {repository:?} under epoch {epoch:?}, the hub told it \
                     {told:?}",
                    machine.id
                );
                // The machine's view and the hub's name the same holder,
                // unless the hub was restored since the machine took it.
                if told.is_some_and(|told| told.restores == self.model.restores) {
                    let binding = registry
                        .owners
                        .get(repository)
                        .and_then(|ownership| ownership.binding(now));
                    prop_assert!(
                        binding.is_some_and(|lease| lease.holder == machine.id && lease.epoch == epoch),
                        "{:?} maintains {repository:?} under epoch {epoch:?} while the hub binds \
                         {binding:?}",
                        machine.id
                    );
                }
                // A hold the hub heard of another machine that reported the
                // repository withdraws the lease at the holder's next answer.
                for (held, hold) in self.model.heard.iter().filter(|(held, hold)| {
                    **held != machine.id && now < hold.until && reporters.contains(held)
                }) {
                    let since = self.model.covered.get(&(*held, repository.clone()));
                    let taken = self.model.taken.get(&machine.id);
                    prop_assert!(
                        taken.zip(since).is_some_and(|(taken, since)| taken < since),
                        "{:?} still maintains {repository:?}, taken at step {taken:?}, though \
                         {held:?}'s hold {hold:?} covers it since step {since:?}",
                        machine.id
                    );
                }
            }
            // A machine whose hold ran out maintains alone only once every
            // lease this hub granted or renewed before it left has run out
            // (decision 213).
            for (holder, epoch) in &owners {
                let renewed = self
                    .model
                    .renewed
                    .get(&(repository.clone(), *holder, *epoch));
                for (machine, left_at) in &alone {
                    prop_assert!(
                        renewed.is_none_or(|renewed| left_at < renewed),
                        "{machine:?} maintains {repository:?} alone, having left at {left_at:?}, \
                         while {holder:?} maintains it under epoch {epoch:?}, last renewed at \
                         {renewed:?}"
                    );
                }
            }
            prop_assert!(
                owners.len() <= 1,
                "I1: {owners:?} maintain {repository:?} at once"
            );
        }
        Ok(())
    }
}

proptest! {
    #![proptest_config(crate::properties::config())]

    #[test]
    fn i1_at_most_one_owner_maintains_each_repository_over_random_lease_histories(
        // More machines, half of them just arrived, and histories of at
        // least 10 steps, so one machine's hold often meets another's lease.
        machines in prop_oneof![1 => Just(1), 2 => Just(2), 3 => Just(MOST_MACHINES)],
        repositories in 1..=MOST_REPOSITORIES,
        arrived in proptest::collection::vec(proptest::bool::weighted(0.5), MOST_MACHINES),
        steps in proptest::collection::vec(step(), 10..=MOST_STEPS),
    ) {
        let mut world = World::new(machines, repositories, &arrived);
        world.run(steps)?;
    }
}

impl World {
    /// Takes each of `steps` in turn, checking every invariant before the
    /// first and after each.
    fn run(&mut self, steps: Vec<Step>) -> Result<(), TestCaseError> {
        self.check()?;
        for (index, step) in steps.into_iter().enumerate() {
            self.step = index + 1;
            self.apply(step)?;
            self.check()?;
        }
        Ok(())
    }
}

/// Two machines, one repository, none arrived; machine 0 is L, machine 1 N.
fn two_machines() -> World {
    World::new(2, 1, &[false; MOST_MACHINES])
}

const L: usize = 0;
const N: usize = 1;

/// Decision 194's restore after a release: L releases and stops using the
/// repository, N is granted a new epoch, and the hub restores a copy that
/// binds L's released lease. L, asking again with its unheld floor, is
/// refused as unproven while N holds the repository (I1).
#[test]
fn i1_a_restore_after_a_release_gives_the_released_lease_back_to_nobody()
-> Result<(), TestCaseError> {
    let ask = |machine, request| Step::Ask {
        machine,
        repository: 0,
        request,
    };
    let steps = vec![
        Step::Sync(L),
        Step::Sync(N),
        Step::Backup,
        Step::Release {
            machine: L,
            repository: 0,
            stale: false,
        },
        ask(L, None),
        Step::Sync(L),
        Step::Sync(N),
        Step::Restore(0),
        ask(L, Some(Maintenance::Local)),
        Step::Sync(L),
    ];
    two_machines().run(steps)
}

/// A machine whose answer is lost keeps the lease it held, so the hub keeps
/// that lease binding while the machine asks the hub to maintain instead:
/// the hub's own claim waits for it (I1, decision 194).
#[test]
fn i1_a_lease_whose_withdrawal_is_lost_binds_until_it_runs_out() -> Result<(), TestCaseError> {
    let steps = vec![
        Step::Sync(L),
        Step::Ask {
            machine: L,
            repository: 0,
            request: Some(Maintenance::Hub),
        },
        Step::Lost(L),
        Step::HubClaims(0),
    ];
    two_machines().run(steps)
}

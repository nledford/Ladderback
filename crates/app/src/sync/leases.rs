//! The maintenance leases a sync session asks its hub for (technical design
//! §7.2, §4.2): what the configuration no longer asks to maintain here is
//! released, every repository the machine uses is reported, and the hub's
//! grants and refusals are taken.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use domain::fleet::Shape;
use domain::planning::{AgentConfig, Maintenance};

use super::{SyncFailure, SyncWithHub};
use crate::leases::MaintenanceLeases;
use crate::others_snapshots::OthersSnapshots;
use crate::pairing::{AgentChannel, ChannelError, Connected, HubGrants};
use crate::ports::{ConfigStore, DriveFlush, OperationStore};

/// What a session needs to ask for the machine's leases: the repositories
/// it uses, from its configuration, where it keeps what it is granted, the
/// maintenance running here, which keeps its lease from a release as the
/// backups leaning on it do (decision 257), what
/// its listings showed of other agents' snapshots in each repository, and
/// the drive its leases are kept on.
pub(super) struct Leasing {
    pub(super) config: Arc<dyn ConfigStore>,
    pub(super) leases: Arc<MaintenanceLeases>,
    pub(super) operations: Arc<dyn OperationStore>,
    pub(super) others: Arc<OthersSnapshots>,
    pub(super) drive: Arc<dyn DriveFlush>,
}

impl SyncWithHub {
    /// Releases what the configuration no longer asks to maintain here,
    /// reports every repository it uses, and takes the hub's grants; the
    /// configuration it read, when it took them, so the refusals they
    /// carry are told. An answer from a hub older than decision 210 is
    /// refused and warned of, once a streak, and the connection goes on
    /// with nothing taken: the machine keeps the leases it holds, which run
    /// out on their own, and its reports, plans and progress still go to
    /// the hub.
    pub(super) async fn exchange_leases(
        &self,
        leasing: &Leasing,
        connected: &Connected,
        channel: &mut AgentChannel,
    ) -> Result<Option<AgentConfig>, SyncFailure> {
        let config = leasing
            .config
            .load()
            .await
            .map_err(|error| SyncFailure::Config(Box::new(error)))?;
        let local: Vec<_> = config
            .repositories()
            .values()
            .filter(|repository| repository.maintenance == Maintenance::Local)
            .filter_map(|repository| repository.id.clone())
            .collect();
        // The report names what the plan names, the repositories this
        // machine maintains itself first, as each one's standing says
        // (#2046), in pages to a hub that reads them (#2213). Each one's
        // recent snapshots of other agents are judged on the machine's
        // clock now, from its last listing (decision 62).
        let now = self.clock.now();
        let paged = channel.hub_shapes().reads(Shape::PagedReports);
        leasing.leases.heard_hub_reads_pages(paged);
        let plan = leasing
            .leases
            .report_plan(&config, paged)
            .await
            .map_err(SyncFailure::Store)?;
        self.warn_of_left_out_uses(&config, &plan);
        let pages: Vec<Vec<_>> = plan
            .pages()
            .iter()
            .map(|page| {
                page.iter()
                    .map(|(id, request)| {
                        leasing
                            .others
                            .report(id.clone(), *request, &self.agent_id, now)
                    })
                    .collect()
            })
            .collect();
        let held = leasing
            .leases
            .to_release()
            .await
            .map_err(SyncFailure::Store)?;
        for (repository, epoch) in held {
            if local.contains(&repository) {
                continue;
            }
            // A release lets the hub grant the repository to another
            // machine, so none goes out while a maintenance of it runs
            // here: it is held back to the first sync after the run ends.
            // The hub's grants below leave the lease out, so nothing more
            // runs under it meanwhile (#2561); a hub that withholds them, or
            // an older hub, leaves it held here, as before.
            let running = leasing
                .operations
                .running_maintenance(Some(&repository))
                .await
                .map_err(SyncFailure::Store)?;
            if running.is_some() {
                leasing.leases.hold_back(&repository, epoch);
                continue;
            }
            // Nor while a backup that took its deadline from the lease runs
            // here: the hub could grant the repository to a machine that
            // prunes it sooner (I3, decision 257). Held back alike; should
            // the daemon stop first, the lease runs out at the hub, and that
            // backup's deadline comes no later than rustic's budget after
            // it. Held until the hub has the release.
            let Some(_releasing) = leasing.leases.begin_release(&repository) else {
                leasing.leases.hold_back(&repository, epoch);
                continue;
            };
            // Let go first: a release the hub takes but whose answer is
            // lost must leave nothing here to maintain under. The letting
            // go is on the drive's permanent storage before the release
            // leaves, so a power cut can't bring back a lease the hub may
            // have granted elsewhere (decision 178).
            leasing
                .leases
                .released(&repository, epoch)
                .await
                .map_err(SyncFailure::Store)?;
            leasing.drive.flush().await.map_err(SyncFailure::Store)?;
            channel
                .send_release(&repository, epoch)
                .await
                .map_err(SyncFailure::Channel)?;
            let released = channel
                .receive_released()
                .await
                .map_err(SyncFailure::Channel)?;
            if released != (repository.clone(), epoch) {
                return Err(SyncFailure::Channel(ChannelError::OutOfTurn));
            }
            // Only once the hub answered: a release that failed on the way
            // stays held back for the next sync.
            leasing.leases.forget_held_back(&repository);
        }
        // Each report carries the proof of its floor, so a hub restored from
        // an older copy learns of the epochs it gave since (decision 137).
        let mut floored = Vec::with_capacity(pages.len());
        for page in pages {
            floored.push(
                leasing
                    .leases
                    .with_floors(page)
                    .await
                    .map_err(SyncFailure::Store)?,
            );
        }
        // The machine's clock before the request leaves: the hub signs
        // after, so the lease the machine counts never outlasts the hub's.
        let asked_at = self.clock.now();
        channel
            .send_repos(&floored)
            .await
            .map_err(SyncFailure::Channel)?;
        // A hub in recovery mode withholds its grants: the machine keeps
        // the leases it holds, which run out on their own.
        let grants = match channel
            .receive_grants()
            .await
            .map_err(SyncFailure::Channel)?
        {
            HubGrants::Granted(grants) => grants,
            HubGrants::Withheld => return Ok(None),
            HubGrants::FromAnOlderHub => {
                if !self.older_hub.swap(true, Ordering::Relaxed) {
                    log::warn!(
                        "the hub runs an older Ladderback than this machine: its answer to this \
                         machine's claims names no refused or deferred claims, so it is refused \
                         and no lease is taken from it; maintenance from this machine stays \
                         paused until the hub is upgraded, while its reports still reach the hub"
                    );
                }
                return Ok(None);
            }
        };
        self.older_hub.store(false, Ordering::Relaxed);
        let refused = leasing
            .leases
            .take(&grants, connected.pin.recovery_number, asked_at)
            .await
            .map_err(SyncFailure::Store)?;
        for lower in refused {
            log::warn!(
                "the hub's grant of repository {} was refused (epoch-lower): recovery {}, \
                 generation {}, epoch {} lies below the highest this machine has seen, \
                 recovery {}, generation {}, epoch {}; the hub may have been rewound or \
                 restored from an older copy, and this machine maintains the repository no \
                 more until a grant at or above it",
                lower.repository.as_str(),
                lower.granted.recovery_number,
                lower.granted.generation,
                lower.granted.epoch.get(),
                lower.floor.recovery_number,
                lower.floor.generation,
                lower.floor.epoch.get(),
            );
        }
        Ok(Some(config))
    }

    /// Tells the machine's own rules, when the sync is given them, of each
    /// claim the hub refused that they weren't told of, by its alias in
    /// `config`, and says what telling them left to report (decision 210).
    pub(super) async fn tell_refusals(&self, leasing: &Leasing, config: &AgentConfig) {
        let Some(alerts) = &self.hub_alerts else {
            return;
        };
        for report in leasing.leases.tell_refusals(config, &alerts.notify).await {
            (alerts.report)(report);
        }
    }
}

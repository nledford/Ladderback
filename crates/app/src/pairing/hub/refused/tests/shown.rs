//! The claims the hub refused, as its dashboard shows them (decision 210).

use std::sync::atomic::AtomicUsize;

use domain::SignedDuration;
use domain::fleet::Leaving;
use domain::maintenance::LEASE_GRACE;

use super::*;
use crate::pairing::{RefusedBecause, RefusedClaim};
use crate::ports::AgentRegistry as _;

/// The hub's own machine ID.
fn the_hub() -> AgentId {
    agent_id(9)
}

/// The hub on `clock`, over `machines` and `registry`, running as the
/// machine "hub", naming repositories by `config` when it is given.
fn dashboard(
    machines: Arc<InMemoryAgentRegistry>,
    registry: Arc<dyn OwnershipRegistry>,
    clock: Arc<FakeClock>,
    config: Option<Arc<dyn ConfigStore>>,
) -> HubPairing {
    let owners = RepositoryOwners::new(
        machines.clone(),
        registry,
        clock.clone(),
        Arc::new(InMemoryDriveFlush::default()),
    )
    .named(the_hub(), hostname("hub"));
    let pairing = HubPairing::new(
        machines,
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(1)),
        clock,
        "0.5.0-hub".to_owned(),
    )
    .with_owners(Arc::new(owners));
    match config {
        Some(config) => pairing.with_config(config),
        None => pairing,
    }
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(now()))
}

/// Only "laptop" (1), approved: "nas" was removed.
fn laptop_alone() -> Arc<InMemoryAgentRegistry> {
    let machines = Arc::new(InMemoryAgentRegistry::new());
    machines.hold(AgentRecord {
        agent_id: agent_id(1),
        key: PublicKey::from_bytes([1; 32]).unwrap(),
        hostname: hostname("laptop"),
        status: AgentStatus::Approved { at: now() },
        counter: 1,
        last_seen: now(),
        zone: None,
        version: None,
    });
    machines
}

/// The refused claims the dashboard shows of each machine, by hostname.
async fn shown(pairing: &HubPairing) -> Vec<(String, Vec<RefusedClaim>)> {
    pairing
        .machines_read()
        .await
        .unwrap()
        .machines
        .into_iter()
        .map(|machine| (machine.record.hostname.as_str().to_owned(), machine.refused))
        .collect()
}

fn refused(name: &str, why: RefusedBecause) -> RefusedClaim {
    RefusedClaim {
        repository: alias(name),
        why,
    }
}

/// The lease the hub keeps on repository `digit`.
async fn lease_on(registry: &InMemoryOwnershipRegistry, digit: char) -> Lease {
    registry
        .ownership(&repository(digit))
        .await
        .unwrap()
        .lease
        .expect("a lease")
}

/// A configuration that counts its readings.
struct Counted {
    config: Arc<InMemoryConfigStore>,
    loads: AtomicUsize,
}

#[async_trait::async_trait]
impl ConfigStore for Counted {
    async fn load(&self) -> Result<AgentConfig, crate::ports::ConfigError> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.config.load().await
    }

    async fn save(&self, config: &AgentConfig) -> Result<(), crate::ports::ConfigError> {
        self.config.save(config).await
    }

    async fn record_id(
        &self,
        alias: &RepositoryAlias,
        read: &RepositoryConfig,
        id: &RepositoryId,
    ) -> Result<(), crate::ports::RecordError> {
        self.config.record_id(alias, read, id).await
    }
}

/// Each machine's refused claims, in order of their repository's name,
/// each by the hub's alias for it, else its short ID, naming the machine
/// that holds the lease; a machine refused nothing shows none. The
/// configuration is read once for the read.
#[tokio::test]
async fn the_dashboard_lists_each_machines_refused_claims_by_the_hubs_names() {
    let secrets = FakeSecrets::default();
    let config = Arc::new(Counted {
        config: hub_config(&secrets).await,
        loads: AtomicUsize::new(0),
    });
    let pairing = dashboard(machines(), refusals().await, clock(), Some(config.clone()));
    assert_eq!(
        shown(&pairing).await,
        [
            (
                "laptop".to_owned(),
                vec![
                    refused("bbbbbbbb", RefusedBecause::Shared),
                    refused("photos", RefusedBecause::HeldBy(hostname("nas"))),
                ]
            ),
            ("nas".to_owned(), Vec::new()),
        ]
    );
    assert_eq!(config.loads.load(Ordering::SeqCst), 1);
}

/// A hub with no configuration, or one that can't be read, names every
/// repository by its short ID rather than hide the machines.
#[tokio::test]
async fn without_a_configuration_it_reads_the_dashboard_names_each_repository_by_its_short_id() {
    let unreadable: Arc<dyn ConfigStore> = Arc::new(ConfigUnreadable);
    for config in [None, Some(unreadable)] {
        let pairing = dashboard(machines(), refusals().await, clock(), config);
        let shown = shown(&pairing).await;
        assert_eq!(
            shown.first(),
            Some(&(
                "laptop".to_owned(),
                vec![
                    refused("aaaaaaaa", RefusedBecause::HeldBy(hostname("nas"))),
                    refused("bbbbbbbb", RefusedBecause::Shared),
                ]
            ))
        );
    }
}

/// The dashboard reads the configuration once a read, and not at all
/// while no claim is refused.
#[tokio::test]
async fn the_dashboard_reads_the_configuration_only_for_a_refused_claim() {
    let secrets = FakeSecrets::default();
    let config = Arc::new(Counted {
        config: hub_config(&secrets).await,
        loads: AtomicUsize::new(0),
    });
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    let pairing = dashboard(machines(), registry.clone(), clock(), Some(config.clone()));
    assert_eq!(
        shown(&pairing).await,
        [
            ("laptop".to_owned(), Vec::new()),
            ("nas".to_owned(), Vec::new())
        ]
    );
    assert_eq!(config.loads.load(Ordering::SeqCst), 0);
    registry
        .report(
            agent_id(1),
            &RepositoryReports::new(vec![claim('a', true), claim('b', true)]),
            &[],
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    assert_eq!(
        shown(&pairing).await.first(),
        Some(&(
            "laptop".to_owned(),
            vec![
                refused("bbbbbbbb", RefusedBecause::Shared),
                refused("photos", RefusedBecause::Shared),
            ]
        ))
    );
    assert_eq!(config.loads.load(Ordering::SeqCst), 1);
}

/// A claim the hub's own lease holds names the hub by its hostname.
#[tokio::test]
async fn a_claim_the_hubs_own_lease_holds_names_the_hub() {
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    registry
        .claim_own(
            the_hub(),
            &repository('a'),
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap()
        .unwrap();
    registry
        .report(
            agent_id(1),
            &RepositoryReports::new(vec![claim('a', false)]),
            &[],
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    let pairing = dashboard(laptop_alone(), registry, clock(), None);
    assert_eq!(
        shown(&pairing).await,
        [(
            "laptop".to_owned(),
            vec![refused("aaaaaaaa", RefusedBecause::HeldBy(hostname("hub")))]
        )]
    );
}

/// A claim held by a machine the hub removed since says until when that
/// machine's lease binds, as the hub keeps it until it runs out (I1).
#[tokio::test]
async fn a_claim_held_by_a_removed_machine_says_until_when_its_lease_binds() {
    let registry = refusals().await;
    registry.forget(agent_id(2));
    let lease = lease_on(&registry, 'a').await;
    assert_eq!(lease.holder, agent_id(2));
    let pairing = dashboard(laptop_alone(), registry, clock(), None);
    assert_eq!(
        shown(&pairing).await,
        [(
            "laptop".to_owned(),
            vec![
                refused(
                    "aaaaaaaa",
                    RefusedBecause::HeldByRemoved {
                        until: Some(lease.binds_until())
                    }
                ),
                refused("bbbbbbbb", RefusedBecause::Shared),
            ]
        )]
    );
}

/// Once the removed machine's lease stops binding, the claim, until the
/// machine's next report, says no date.
#[tokio::test]
async fn a_claim_held_by_a_removed_machine_whose_lease_ended_says_no_date() {
    let registry = refusals().await;
    registry.forget(agent_id(2));
    let lease = lease_on(&registry, 'a').await;
    let clock = clock();
    clock.advance(
        SignedDuration::from_hours(7 * 24)
            .checked_add(LEASE_GRACE)
            .unwrap(),
    );
    assert!(!lease.binds(clock.now()));
    let pairing = dashboard(laptop_alone(), registry, clock, None);
    assert_eq!(
        shown(&pairing)
            .await
            .first()
            .and_then(|(_, refused)| refused.first().cloned()),
        Some(refused(
            "aaaaaaaa",
            RefusedBecause::HeldByRemoved { until: None }
        ))
    );
}

/// A lease the removed machine no longer holds, as another took it since,
/// gives no date: it is another machine's.
#[tokio::test]
async fn a_claim_held_by_a_removed_machine_whose_lease_changed_hands_says_no_date() {
    let registry = refusals().await;
    registry.forget(agent_id(2));
    let lease = lease_on(&registry, 'a').await;
    registry
        .release(agent_id(2), &repository('a'), lease.epoch)
        .await
        .unwrap()
        .unwrap();
    registry
        .claim_own(
            the_hub(),
            &repository('a'),
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease_on(&registry, 'a').await.holder, the_hub());
    let pairing = dashboard(laptop_alone(), registry, clock(), None);
    assert_eq!(
        shown(&pairing)
            .await
            .first()
            .and_then(|(_, refused)| refused.first().cloned()),
        Some(refused(
            "aaaaaaaa",
            RefusedBecause::HeldByRemoved { until: None }
        ))
    );
}

/// A registry whose second reading of the refusals first removes "laptop",
/// as a person's removal that commits between the dashboard's two reads.
struct RemovedBetweenReads {
    registry: Arc<InMemoryOwnershipRegistry>,
    machines: Arc<InMemoryAgentRegistry>,
    reads: AtomicUsize,
}

#[async_trait::async_trait]
impl OwnershipRegistry for RemovedBetweenReads {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<crate::ports::ReportKept, StoreError> {
        self.registry
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        self.registry
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<domain::maintenance::Heard, StoreError> {
        self.registry
            .hear_hold_after_leaving(agent, until, now)
            .await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        self.registry.end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry.holds_after_leaving(now).await
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry
            .hold_after_leaving_over(hub, repository, now)
            .await
    }

    async fn recovery(&self) -> Result<HubRecovery, StoreError> {
        self.registry.recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        self.registry.end_recovery().await
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        self.registry.reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.registry.release(agent, repository, epoch).await
    }

    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        if self.reads.fetch_add(1, Ordering::SeqCst) == 0 {
            return self.registry.refusals().await;
        }
        let removed = self
            .machines
            .remove(
                agent_id(1),
                PublicKey::from_bytes([1; 32]).unwrap(),
                Leaving::Removed,
                now(),
            )
            .await?;
        assert!(removed.is_ok(), "{removed:?}");
        self.registry.forget(agent_id(1));
        self.registry.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.registry.refusals_told(told).await
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        self.registry.ownership(repository).await
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        self.registry.reporters(repository).await
    }
}

/// The dashboard reads the machines before their refusals, the reverse of
/// a removal's order: a machine removed between the two reads shows as it
/// was, with none of the refusals its removal took, until the next read.
#[tokio::test]
async fn a_machine_removed_between_the_dashboards_reads_shows_no_refused_claim() {
    let machines = machines();
    let registry = Arc::new(RemovedBetweenReads {
        registry: refusals().await,
        machines: machines.clone(),
        reads: AtomicUsize::new(0),
    });
    let pairing = dashboard(machines, registry, clock(), None);
    assert_eq!(
        shown(&pairing).await.first(),
        Some(&(
            "laptop".to_owned(),
            vec![
                refused("aaaaaaaa", RefusedBecause::HeldBy(hostname("nas"))),
                refused("bbbbbbbb", RefusedBecause::Shared),
            ]
        ))
    );
    assert_eq!(
        shown(&pairing).await,
        [
            ("laptop".to_owned(), Vec::new()),
            ("nas".to_owned(), Vec::new())
        ]
    );
}

/// `machines` with "desktop" (3) approved too.
fn with_desktop(machines: Arc<InMemoryAgentRegistry>) -> Arc<InMemoryAgentRegistry> {
    machines.hold(AgentRecord {
        agent_id: agent_id(3),
        key: PublicKey::from_bytes([3; 32]).unwrap(),
        hostname: hostname("desktop"),
        status: AgentStatus::Approved { at: now() },
        counter: 1,
        last_seen: now(),
        zone: None,
        version: None,
    });
    machines
}

/// [`refusals`], with "desktop"'s claim of "a" refused too, as "nas" holds
/// it.
async fn refusals_of_two() -> Arc<InMemoryOwnershipRegistry> {
    let registry = refusals().await;
    registry
        .report(
            agent_id(3),
            &RepositoryReports::new(vec![claim('a', false)]),
            &[],
            now(),
            &StartWindow::default(),
            false,
        )
        .await
        .unwrap();
    registry
}

/// The first refused claim the dashboard shows of the machine `name`.
fn first_of(shown: &[(String, Vec<RefusedClaim>)], name: &str) -> Option<RefusedClaim> {
    shown
        .iter()
        .find(|(hostname, _)| hostname == name)
        .and_then(|(_, refused)| refused.first().cloned())
}

/// The dashboard reads the hostname of a machine two refused claims name
/// as their holder once, however many claims name it.
#[tokio::test]
async fn the_dashboard_reads_each_holders_name_once() {
    let machines = with_desktop(machines());
    let pairing = dashboard(machines.clone(), refusals_of_two().await, clock(), None);
    // Each reading of a machine moves this clock on by a second.
    let reads = Arc::new(FakeClock::auto_advancing(now()));
    machines.takes_to_read(reads.clone(), SignedDuration::from_secs(1));
    let shown = shown(&pairing).await;
    for name in ["laptop", "desktop"] {
        assert_eq!(
            first_of(&shown, name),
            Some(refused("aaaaaaaa", RefusedBecause::HeldBy(hostname("nas")))),
            "{name}"
        );
    }
    assert_eq!(
        reads.now(),
        now().checked_add(SignedDuration::from_secs(1)).unwrap()
    );
}

/// A registry that counts its readings of a repository's ownership.
struct CountedOwnership {
    registry: Arc<InMemoryOwnershipRegistry>,
    reads: AtomicUsize,
}

#[async_trait::async_trait]
impl OwnershipRegistry for CountedOwnership {
    async fn report(
        &self,
        agent: AgentId,
        reports: &RepositoryReports,
        proven: &[ProvenFloor],
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<crate::ports::ReportKept, StoreError> {
        self.registry
            .report(agent, reports, proven, now, window, elsewhere)
            .await
    }

    async fn claim_own(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
        window: &StartWindow,
        elsewhere: bool,
    ) -> Result<Result<Lease, ClaimRefused>, StoreError> {
        self.registry
            .claim_own(hub, repository, now, window, elsewhere)
            .await
    }

    async fn hear_hold_after_leaving(
        &self,
        agent: AgentId,
        until: Timestamp,
        now: Timestamp,
    ) -> Result<domain::maintenance::Heard, StoreError> {
        self.registry
            .hear_hold_after_leaving(agent, until, now)
            .await
    }

    async fn end_hold_after_leaving(&self, agent: AgentId) -> Result<bool, StoreError> {
        self.registry.end_hold_after_leaving(agent).await
    }

    async fn holds_after_leaving(
        &self,
        now: Timestamp,
    ) -> Result<Vec<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry.holds_after_leaving(now).await
    }

    async fn hold_after_leaving_over(
        &self,
        hub: AgentId,
        repository: &RepositoryId,
        now: Timestamp,
    ) -> Result<Option<domain::maintenance::HeardHoldAfterLeaving>, StoreError> {
        self.registry
            .hold_after_leaving_over(hub, repository, now)
            .await
    }

    async fn recovery(&self) -> Result<HubRecovery, StoreError> {
        self.registry.recovery().await
    }

    async fn end_recovery(&self) -> Result<bool, StoreError> {
        self.registry.end_recovery().await
    }

    async fn reported_uses(&self) -> Result<Vec<(AgentId, RepositoryId)>, StoreError> {
        self.registry.reported_uses().await
    }

    async fn release(
        &self,
        agent: AgentId,
        repository: &RepositoryId,
        epoch: LeaseEpoch,
    ) -> Result<Result<(), ReleaseRefused>, StoreError> {
        self.registry.release(agent, repository, epoch).await
    }

    async fn refusals(&self) -> Result<Vec<KeptRefusal>, StoreError> {
        self.registry.refusals().await
    }

    async fn refusals_told(&self, told: &[u64]) -> Result<(), StoreError> {
        self.registry.refusals_told(told).await
    }

    async fn ownership(
        &self,
        repository: &RepositoryId,
    ) -> Result<RepositoryOwnership, StoreError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.registry.ownership(repository).await
    }

    async fn reporters(&self, repository: &RepositoryId) -> Result<BTreeSet<AgentId>, StoreError> {
        self.registry.reporters(repository).await
    }
}

/// The dashboard reads a repository's lease only for a claim a removed
/// machine holds, and once a repository, however many claims it refused.
#[tokio::test]
async fn the_dashboard_reads_a_lease_only_of_a_removed_holder_once_a_repository() {
    let present = Arc::new(CountedOwnership {
        registry: refusals_of_two().await,
        reads: AtomicUsize::new(0),
    });
    let pairing = dashboard(with_desktop(machines()), present.clone(), clock(), None);
    assert_eq!(
        first_of(&shown(&pairing).await, "desktop"),
        Some(refused("aaaaaaaa", RefusedBecause::HeldBy(hostname("nas"))))
    );
    assert_eq!(present.reads.load(Ordering::SeqCst), 0);

    let registry = refusals_of_two().await;
    registry.forget(agent_id(2));
    let lease = lease_on(&registry, 'a').await;
    let removed = Arc::new(CountedOwnership {
        registry,
        reads: AtomicUsize::new(0),
    });
    let pairing = dashboard(with_desktop(laptop_alone()), removed.clone(), clock(), None);
    let shown = shown(&pairing).await;
    for name in ["laptop", "desktop"] {
        assert_eq!(
            first_of(&shown, name),
            Some(refused(
                "aaaaaaaa",
                RefusedBecause::HeldByRemoved {
                    until: Some(lease.binds_until())
                }
            )),
            "{name}"
        );
    }
    assert_eq!(removed.reads.load(Ordering::SeqCst), 1);
}

/// A refusal of a machine the dashboard doesn't list, as one approved
/// after its machines were read, is dropped before anything is read for
/// it: "nas", not listed, was refused "c", held by a machine the hub
/// doesn't know, whose name is never read, while "laptop"'s own refusal
/// shows.
#[tokio::test]
async fn a_refusal_of_a_machine_not_listed_reads_nothing_for_it() {
    let registry = Arc::new(InMemoryOwnershipRegistry::new());
    for (agent, claims) in [
        (agent_id(3), vec![claim('c', false)]),
        (agent_id(2), vec![claim('c', false)]),
        (agent_id(1), vec![claim('b', true)]),
    ] {
        registry
            .report(
                agent,
                &RepositoryReports::new(claims),
                &[],
                now(),
                &StartWindow::default(),
                false,
            )
            .await
            .unwrap();
    }
    assert_eq!(registry.refusals().await.unwrap().len(), 2);
    let machines = laptop_alone();
    let pairing = dashboard(machines.clone(), registry, clock(), None);
    // Each reading of a machine moves this clock on by a second.
    let reads = Arc::new(FakeClock::auto_advancing(now()));
    machines.takes_to_read(reads.clone(), SignedDuration::from_secs(1));
    assert_eq!(
        shown(&pairing).await,
        [(
            "laptop".to_owned(),
            vec![refused("bbbbbbbb", RefusedBecause::Shared)]
        )]
    );
    assert_eq!(reads.now(), now());
}

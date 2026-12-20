//! Hub registry and lease steps for `maintenance/ownership.feature` and `maintenance/standing.feature`.

use super::*;

#[given(expr = "a hub that approved the machines {string} and {string}")]
fn a_hub_that_approved(world: &mut Agent, first: String, second: String) {
    world.ownership.register(&first, true);
    world.ownership.register(&second, true);
}

#[given(expr = "the machine {string} is waiting for the hub's approval")]
fn waiting_for_approval(world: &mut Agent, name: String) {
    world.ownership.register(&name, false);
}

#[given(expr = "the hub approved the machine {string}")]
fn approved(world: &mut Agent, name: String) {
    world.ownership.register(&name, true);
}

#[given(expr = "the machine {string} isn't known to the hub")]
fn unknown_to_the_hub(world: &mut Agent, name: String) {
    world.ownership.unknown(&name);
}

#[given(expr = "{string} holds the lease on {string}")]
async fn holds_the_lease(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, false).await;
    assert!(
        matches!(world.ownership.outcome(&machine), ClaimOutcome::Granted(_)),
        "{machine} was granted {repository}"
    );
}

#[given(expr = "{string} can't reach the hub any more")]
fn cant_reach_the_hub(_world: &mut Agent, _machine: String) {
    // A machine that can't reach its hub reports nothing: no step of the
    // scenario has it report again.
}

#[when(expr = "{string} claims the repository {string}")]
async fn claims(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, false).await;
}

#[when(expr = "{string} claims the repository {string}, which holds another machine's snapshots")]
async fn claims_with_others_snapshots(world: &mut Agent, machine: String, repository: String) {
    world.ownership.claim(&machine, &repository, true).await;
}

#[when(expr = "{string} and {string} claim the repository {string} at the same moment")]
async fn claim_at_once(world: &mut Agent, first: String, second: String, repository: String) {
    let id = world.ownership.repository(&repository);
    let entry = |id: RepositoryId| {
        RepositoryReports::new([RepositoryReport {
            repository: id,
            request: Maintenance::Local,
            holds_other_agents_snapshots: false,
            floor: None,
        }])
    };
    let use_case = world.ownership.use_case();
    let (a, b) = (
        world.ownership.machine(&first),
        world.ownership.machine(&second),
    );
    let (first_report, second_report) = (entry(id.clone()), entry(id));
    let (one, other) = futures::join!(
        use_case.report(a, &first_report, &[]),
        use_case.report(b, &second_report, &[])
    );
    world
        .ownership
        .last
        .insert(first.clone(), one.expect("the registry answers"));
    world
        .ownership
        .last
        .insert(second.clone(), other.expect("the registry answers"));
    world.ownership.racers = Some((first, second));
}

#[when(expr = "{string} stops using {string}")]
async fn stops_using(world: &mut Agent, machine: String, _repository: String) {
    world.ownership.report(&machine, Vec::new()).await;
}

#[when(expr = "{string} releases its lease on {string} at epoch {int}")]
async fn releases(world: &mut Agent, machine: String, repository: String, number: u64) {
    let agent = world.ownership.machine(&machine);
    let repository = world.ownership.repository(&repository);
    let released = world
        .ownership
        .use_case()
        .release(agent, &repository, epoch(number))
        .await
        .expect("the registry answers");
    if released.is_ok() {
        world.ownership.told.remove(&(machine, repository));
    }
    world.ownership.released = Some(released);
}

#[given(expr = "{int} days passed on the hub")]
#[when(expr = "{int} days pass on the hub")]
fn days_pass(world: &mut Agent, days: i64) {
    world.ownership.pass(SignedDuration::from_hours(24 * days));
}

#[when("1 hour passes on the hub")]
fn an_hour_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(1));
}

#[when(expr = "the hub's clock is set back {int} days")]
fn clock_set_back(world: &mut Agent, days: i64) {
    world
        .ownership
        .clock
        .set_back(SignedDuration::from_hours(24 * days));
}

#[when(expr = "the hub's clock is set forward {int} days")]
fn clock_set_forward(world: &mut Agent, days: i64) {
    // Only the wall clock steps: the hub's monotonic time doesn't move.
    world
        .ownership
        .clock
        .suspend(SignedDuration::from_hours(24 * days));
}

#[given(expr = "{string} reported the repository {string} without claiming it")]
async fn reported_without_claim(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .report_without_claim(&machine, &repository)
        .await;
}

#[when(expr = "7 days and 1 hour pass while {string} and {string} keep claiming {string}")]
async fn time_passes_while_claiming(
    world: &mut Agent,
    first: String,
    second: String,
    repository: String,
) {
    for _ in 0..7 {
        world.ownership.pass(SignedDuration::from_hours(24));
        world.ownership.claim(&first, &repository, false).await;
        world.ownership.claim(&second, &repository, false).await;
    }
    world.ownership.pass(SignedDuration::from_hours(1));
    world.ownership.claim(&first, &repository, false).await;
    world.ownership.claim(&second, &repository, false).await;
}

#[then(expr = "{string} holds the lease on {string} at epoch {int}, for 7 days from now")]
async fn holds_for_7_days(world: &mut Agent, machine: String, repository: String, number: u64) {
    let expected = Lease {
        holder: world.ownership.machine(&machine),
        epoch: epoch(number),
        expires_at: world
            .ownership
            .clock
            .now()
            .checked_add(SignedDuration::from_hours(7 * 24))
            .unwrap(),
    };
    assert_eq!(world.ownership.binding(&repository).await, Some(expected));
    assert!(
        matches!(
            world.ownership.outcome(&machine),
            ClaimOutcome::Granted(lease) | ClaimOutcome::Renewed(lease) if lease == expected
        ),
        "{machine} was told of its lease: {:?}",
        world.ownership.last.get(&machine)
    );
}

#[then(expr = "{string} holds the lease on {string} at epoch {int}")]
pub(super) async fn holds_at_epoch(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    let holder = world.ownership.machine(&machine);
    let lease = world.ownership.binding(&repository).await;
    assert_eq!(
        lease.map(|lease| (lease.holder, lease.epoch)),
        Some((holder, epoch(number)))
    );
}

#[then(expr = "exactly one of them holds the lease on {string}")]
async fn one_of_them_holds(world: &mut Agent, repository: String) {
    let (first, second) = world
        .ownership
        .racers
        .clone()
        .expect("two machines claimed");
    let holders = [&first, &second]
        .into_iter()
        .filter(|machine| matches!(world.ownership.outcome(machine), ClaimOutcome::Granted(_)))
        .count();
    assert_eq!(holders, 1, "{:?}", world.ownership.last);
    let lease = world.ownership.binding(&repository).await.expect("a lease");
    assert!(
        [first, second]
            .iter()
            .any(|machine| world.ownership.machine(machine) == lease.holder)
    );
}

#[then("the other's claim was refused because that one holds the lease")]
fn the_other_refused(world: &mut Agent) {
    let (first, second) = world
        .ownership
        .racers
        .clone()
        .expect("two machines claimed");
    let (winner, loser) = if matches!(world.ownership.outcome(&first), ClaimOutcome::Granted(_)) {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(
        world.ownership.outcome(&loser),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(
            world.ownership.machine(&winner)
        ))
    );
}

#[then(expr = "the claim of {string} was refused because {string} holds the lease")]
fn refused_held(world: &mut Agent, machine: String, holder: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(
            world.ownership.machine(&holder)
        ))
    );
}

#[then(expr = "the claim of {string} was refused because another machine uses the repository")]
fn refused_shared(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Shared)
    );
}

#[then(expr = "the claim of {string} was refused because the hub is in recovery mode")]
fn refused_recovering(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Recovering)
    );
}

#[then("the hub is in recovery mode")]
async fn in_recovery(world: &mut Agent) {
    assert!(world.ownership.use_case().recovering().await.unwrap());
}

#[then("the hub isn't in recovery mode")]
async fn not_in_recovery(world: &mut Agent) {
    assert!(!world.ownership.use_case().recovering().await.unwrap());
}

#[when("a person confirms on the hub that the old hub is stopped or gone")]
async fn confirms_old_hub_gone(world: &mut Agent) {
    assert_eq!(
        world.ownership.use_case().end_recovery().await.unwrap(),
        RecoveryEnd::Ended
    );
}

/// On another computer than its data folder records, the confirmation is
/// refused and changes nothing: only the recovery handover ends recovery
/// mode there (decision 137).
#[then("a person's confirmation on the hub that the old hub is stopped or gone doesn't end it")]
async fn confirmation_refused(world: &mut Agent) {
    assert_eq!(
        world.ownership.use_case().end_recovery().await.unwrap(),
        RecoveryEnd::NeedsHandover
    );
    assert!(world.ownership.use_case().recovering().await.unwrap());
    assert!(
        world.ownership.use_case().needs_handover(),
        "the page is told only the recovery handover ends it"
    );
}

#[given(
    "the hub's data folder is copied with its key files to a computer with another machine identifier"
)]
fn copied_to_another_computer(world: &mut Agent) {
    // The in-memory key files go with it; the data folder still records
    // the computer it was copied from.
    world.ownership.computer =
        Arc::new(FakeThisMachine::new(Some("new-computer")).with_recorded("hub"));
}

#[given("the hub's computer gives no machine identifier, as a container without its own does")]
fn computer_gives_none(world: &mut Agent) {
    world.ownership.computer = Arc::new(FakeThisMachine::new(None).with_recorded("hub"));
}

#[given("the hub's data folder records a machine identifier that can't be read")]
fn record_unreadable(world: &mut Agent) {
    let computer = FakeThisMachine::new(Some("hub")).with_recorded("hub");
    computer.refuse_recorded(Some(MachineError {
        detail: "machine-identifier holds no machine identifier".to_owned(),
    }));
    world.ownership.computer = Arc::new(computer);
}

#[then("the hub doesn't start, as its machine identifier can't be read")]
fn start_refused_unread(world: &mut Agent) {
    assert!(
        world.ownership.start_refused.is_some(),
        "the hub started, unable to tell a copy of itself"
    );
}

#[when("the hub starts")]
fn hub_starts(world: &mut Agent) {
    let owners = world.ownership.owners.clone();
    world.ownership.start_hub(owners);
}

#[then("the hub's data folder records this computer's machine identifier")]
fn records_this_computer(world: &mut Agent) {
    let recorded = app::ports::ThisMachine::recorded(world.ownership.computer.as_ref()).unwrap();
    assert_eq!(
        recorded.as_ref().map(MachineIdentifier::as_str),
        Some("new-computer")
    );
}

#[then(expr = "the claim of {string} was refused because the hub has just started")]
fn refused_starting(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Starting)
    );
}

#[then(expr = "the claim of {string} was refused because it didn't prove it holds the lease")]
fn refused_unproven(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::Unproven)
    );
}

#[given(expr = "{string} sends no floor with its reports")]
fn sends_no_floor(world: &mut Agent, machine: String) {
    world.ownership.floorless.insert(machine);
}

#[then(
    expr = "the lease of {string} on {string} wasn't renewed, because another machine uses the repository"
)]
async fn not_renewed(world: &mut Agent, machine: String, repository: String) {
    let granted = *world
        .ownership
        .granted
        .get(&machine)
        .expect("a granted lease");
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Unrenewed(granted)
    );
    assert_eq!(world.ownership.binding(&repository).await, Some(granted));
}

#[then(expr = "the lease of {string} on {string} still runs out 7 days after it was granted")]
async fn still_runs_out(world: &mut Agent, machine: String, repository: String) {
    let granted = *world
        .ownership
        .granted
        .get(&machine)
        .expect("a granted lease");
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Renewed(granted)
    );
    assert_eq!(world.ownership.binding(&repository).await, Some(granted));
}

#[then(expr = "nobody holds the lease on {string}")]
async fn nobody_holds(world: &mut Agent, repository: String) {
    assert_eq!(world.ownership.binding(&repository).await, None);
}

#[then("the release was refused")]
fn release_refused(world: &mut Agent) {
    assert_eq!(world.ownership.released, Some(Err(ReleaseRefused)));
}

#[then(expr = "the hub decided nothing of the report of {string}")]
fn decided_nothing(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.last.get(&machine),
        Some(&Reported::NotApproved)
    );
}

/// The hub's own machine ID, which no machine paired with it has.
fn the_hub() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(0x40b))
}

/// The hub's configuration: `repository`, at `/srv/<repository>`, which it
/// asks to maintain itself (`local`).
fn hub_config(repository: &str, id: RepositoryId) -> AgentConfig {
    let entry = RepositoryConfig {
        locations: Default::default(),
        id: Some(id),
        settings: RepositorySettings {
            repository: format!("/srv/{repository}"),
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
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(RepositoryAlias::parse(repository).unwrap(), entry)]),
        vec![],
    )
    .unwrap()
}

/// An engine that opens each repository of the scenario at
/// `/srv/<name>`, and lists no snapshots in it.
struct OpensByPath(BTreeMap<String, RepositoryId>);

struct NothingToStop;

#[async_trait::async_trait]
impl app::ports::JobControl for NothingToStop {
    async fn stop(&mut self) {}
}

#[async_trait::async_trait]
impl Engine for OpensByPath {
    async fn run(
        &self,
        _op: OperationId,
        job: Job,
    ) -> Result<app::ports::RunningJob, app::ports::EngineError> {
        let result = match job {
            Job::Identify(access) => app::ports::EngineResult::Repository {
                id: self.0.get(&access.repository).cloned().ok_or_else(|| {
                    app::ports::EngineError::Unavailable {
                        detail: format!("no repository at {}", access.repository),
                    }
                })?,
            },
            Job::Ls(_) => app::ports::EngineResult::Snapshots(Vec::new()),
            other => {
                return Err(app::ports::EngineError::Unavailable {
                    detail: format!("the hub's assessment runs no {other:?}"),
                });
            }
        };
        Ok(app::ports::RunningJob {
            events: futures::stream::iter([EngineEvent::Succeeded(result)]).boxed(),
            control: Box::new(NothingToStop),
        })
    }
}

impl OwnershipWorld {
    /// The hub's own maintenance as the daemon serving as the hub makes
    /// it: its configuration, its machine's leases with no hub pinned, and
    /// the hub's registry since its last start, which its own maintenance
    /// claims through (#2027).
    fn hub_maintenance(&mut self) -> app::maintenance::RunMaintenance {
        let config = self
            .hub_config
            .clone()
            .expect("the hub asks to maintain a repository");
        let leases = Arc::new(MaintenanceLeases::new(
            Arc::new(InMemoryIdentity::default()),
            Arc::new(InMemoryLeaseCache::default()),
            self.clock.clone(),
        ));
        let paths = self
            .repositories
            .iter()
            .map(|(name, id)| (format!("/srv/{name}"), id.clone()))
            .collect();
        app::maintenance::RunMaintenance::new(
            Arc::new(OpensByPath(paths)),
            self.clock.clone(),
            Arc::new(InMemoryOperationStore::new()),
            ResolveRepository::new(Arc::new(FakeSecrets::default())),
            Arc::new(app::fakes::FakeRetention),
            config,
            Arc::default(),
            the_hub(),
            "hub".to_owned(),
            Arc::new(app::fakes::FakeSources),
        )
        .with_leases(leases)
        .with_owners(self.hub.clone())
    }
}

#[given(expr = "the hub asks to maintain {string} itself")]
async fn hub_asks_to_maintain(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    let config = Arc::new(InMemoryConfigStore::new());
    config
        .save(&hub_config(&repository, id))
        .await
        .expect("the configuration saves");
    world.ownership.hub_config = Some(config);
}

#[given(expr = "the hub starts a {word} of {string}")]
#[when(expr = "the hub starts a {word} of {string}")]
async fn hub_starts_maintenance(world: &mut Agent, kind: String, repository: String) {
    let kind = match kind.as_str() {
        "check" => app::maintenance::MaintenanceKind::Check,
        "prune" => app::maintenance::MaintenanceKind::Prune,
        other => panic!("the hub starts no {other}"),
    };
    let use_case = world.ownership.hub_maintenance();
    let alias = RepositoryAlias::parse(&repository).unwrap();
    let started = match use_case
        .assess(OperationId::from_uuid(Uuid::from_u128(0xcc)), &alias, kind)
        .await
    {
        Ok(assessment) => use_case.start(assessment).await.map(|_| ()),
        Err(refused) => Err(refused),
    };
    world.ownership.hub_started = Some(started);
}

#[then(expr = "the hub's {word} of {string} was refused because {string} holds the lease")]
fn hub_refused_held(world: &mut Agent, _kind: String, _repository: String, holder: String) {
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HeldBy { machine: holder }
        )))
    );
}

#[then(expr = "the hub's {word} of {string} started")]
fn hub_started(world: &mut Agent, _kind: String, _repository: String) {
    assert_eq!(world.ownership.hub_started, Some(Ok(())));
}

/// The hub's own lease is in the registry the hub decides machines'
/// claims in, so a machine's claim sees it.
#[then(expr = "the claim of {string} was refused because the hub holds the lease")]
fn refused_held_by_hub(world: &mut Agent, machine: String) {
    assert_eq!(
        world.ownership.outcome(&machine),
        ClaimOutcome::Refused(ClaimRefused::HeldByAnother(the_hub()))
    );
}

/// The hub's own maintenance waits, after its start, for the machines
/// whose reports named the repository to report again (decision 207).
#[then(
    expr = "the hub's {word} of {string} was refused because the hub waits for {string} to connect"
)]
fn hub_refused_starting(world: &mut Agent, _kind: String, _repository: String, machine: String) {
    assert_eq!(
        world.ownership.hub_started,
        Some(Err(app::maintenance::MaintenanceError::NoLease(
            NoLease::HubStarting {
                machines: vec![machine]
            }
        )))
    );
}

/// A person removes `machine` on the hub's Machines tab: its record goes,
/// and with it its last report, as the store's cascade takes it, while the
/// hub keeps it as a reporter of every repository it named.
#[when(expr = "{string} is removed from the hub")]
async fn removed_from_the_hub(world: &mut Agent, machine: String) {
    let agent_id = world.ownership.machine(&machine);
    let n = u8::try_from(agent_id.as_uuid().as_u128()).unwrap();
    let removed = app::ports::AgentRegistry::remove(
        world.ownership.agents.as_ref(),
        agent_id,
        PublicKey::from_bytes([n; 32]).unwrap(),
        domain::fleet::Leaving::Removed,
        world.ownership.clock.now(),
    )
    .await
    .expect("the registry answers");
    assert!(removed.is_ok(), "{removed:?}");
    world.ownership.owners.forget(agent_id);
}

/// A person removes `machine` on the hub's Machines tab after the hub read
/// it as approved and before its claim's step in the registry (#1710).
#[when(expr = "{string} is removed from the hub while the hub decides its claim of {string}")]
async fn removed_during_its_claim(world: &mut Agent, machine: String, repository: String) {
    world.ownership.owners.removes_at_next_report();
    world.ownership.claim(&machine, &repository, false).await;
}

/// The hub, as its daemon builds it at a start, over the world's registries.
fn hub_pairing(world: &Agent) -> HubPairing {
    let ownership = &world.ownership;
    HubPairing::new(
        ownership.agents.clone(),
        Arc::new(InMemoryIdentity::default()),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(7)),
        ownership.clock.clone(),
        "0.0.0-hub".to_owned(),
    )
    .with_owners(ownership.hub.clone())
}

#[given(
    expr = "the hub keeps {string} and has a rule that sends \"repo.claim_rejected\" to the webhook channel {string}"
)]
async fn hub_rule(world: &mut Agent, repository: String, name: String) {
    let id = world.ownership.repository(&repository);
    let secrets = Arc::new(FakeSecrets::new());
    secrets.set_env("DEMO_DESK_URL", "https://desk.example/hook");
    let channel = ChannelName::parse(&name).unwrap();
    let notifications = Notifications::new(
        BTreeMap::from([(
            channel.clone(),
            Channel::new(
                ChannelKind::Webhook,
                SecretRef::Env("DEMO_DESK_URL".to_owned()),
                None,
            )
            .unwrap(),
        )]),
        BTreeMap::from([(
            RuleName::parse(&name).unwrap(),
            Rule::new(
                BTreeSet::from([EventKind::RepoClaimRejected]),
                channel,
                BTreeSet::new(),
                None,
            )
            .unwrap(),
        )]),
    )
    .unwrap();
    let config = hub_config(&repository, id)
        .with_notifications(notifications)
        .unwrap();
    let store = InMemoryConfigStore::new();
    store.save(&config).await.unwrap();
    world.ownership.hub_rules = Some(HubRules {
        config: Arc::new(store),
        secrets,
        notifier: Arc::new(RecordingNotifier::new()),
    });
}

/// The hub's watch of its machines runs once, as every 30 seconds in its
/// daemon.
#[given("the hub watches its machines for refused claims")]
#[when("the hub watches its machines for refused claims")]
#[when("the hub starts again and watches its machines for refused claims")]
async fn hub_watches(world: &mut Agent) {
    let rules = world
        .ownership
        .hub_rules
        .as_ref()
        .expect("the hub has rules");
    let notify = Arc::new(Notify::new(
        rules.config.clone(),
        Arc::new(InMemoryOperationStore::new()),
        rules.secrets.clone(),
        rules.notifier.clone(),
    ));
    let watch = app::pairing::WatchMachines::new(Arc::new(hub_pairing(world)), notify);
    watch.watch().await;
}

/// What the hub's own rules sent of `event`.
fn hub_sent(world: &Agent, event: &str) -> Vec<domain::notifications::Event> {
    world
        .ownership
        .hub_rules
        .as_ref()
        .expect("the hub has rules")
        .notifier
        .delivered()
        .into_iter()
        .map(|sent| sent.event)
        .filter(|sent| sent.kind.name() == event)
        .collect()
}

#[then(
    expr = "the hub's channel {string} was sent {string} once, for {string} on {string}, held by {string}"
)]
fn hub_sent_once(
    world: &mut Agent,
    channel: String,
    event: String,
    machine: String,
    repository: String,
    holder: String,
) {
    let sent = hub_sent(world, &event);
    let [told] = sent.as_slice() else {
        panic!("one {event} to {channel}: {sent:?}");
    };
    assert_eq!(told.machine, Some(Hostname::parse(&machine).unwrap()));
    assert_eq!(
        told.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(told.holder, Some(Hostname::parse(&holder).unwrap()));
}

#[then(expr = "the hub's channel {string} was sent {string} {int} times")]
fn hub_sent_times(world: &mut Agent, channel: String, event: String, times: usize) {
    let sent = hub_sent(world, &event);
    assert_eq!(sent.len(), times, "{event} to {channel}: {sent:?}");
}

#[then(expr = "the hub's channel {string} was sent {string} once")]
fn hub_sent_one(world: &mut Agent, channel: String, event: String) {
    hub_sent_times(world, channel, event, 1);
}

/// The hub's configuration keeps an entry for `repository`, which names it
/// on the hub's dashboard (decision 210).
#[given(expr = "the hub keeps {string}")]
async fn hub_keeps(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    let config = Arc::new(InMemoryConfigStore::new());
    config
        .save(&hub_config(&repository, id))
        .await
        .expect("the configuration saves");
    world.ownership.hub_config = Some(config);
}

/// The claims the hub's dashboard lists refused to `machine`, read as the
/// daemon serving as the hub reads them, with its configuration when it
/// keeps one.
async fn dashboard_refused(world: &Agent, machine: &str) -> Vec<RefusedClaim> {
    let pairing = hub_pairing(world);
    let pairing = match &world.ownership.hub_config {
        Some(config) => pairing.with_config(config.clone()),
        None => pairing,
    };
    let agent = world.ownership.machine(machine);
    pairing
        .machines_read()
        .await
        .expect("the hub reads its machines")
        .machines
        .into_iter()
        .find(|shown| shown.record.agent_id == agent)
        .expect("the dashboard lists the machine")
        .refused
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on {string} refused, held by {string}"
)]
async fn dashboard_held_by(world: &mut Agent, machine: String, repository: String, holder: String) {
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::parse(&repository).unwrap(),
            why: RefusedBecause::HeldBy(Hostname::parse(&holder).unwrap()),
        }]
    );
}

#[then(expr = "the hub's dashboard lists no refused claim of {string}")]
async fn dashboard_none(world: &mut Agent, machine: String) {
    assert_eq!(dashboard_refused(world, &machine).await, []);
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on the short ID of {string} refused, as another machine uses it"
)]
async fn dashboard_shared(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::of_short_id(&id),
            why: RefusedBecause::Shared,
        }]
    );
}

/// The lease `holder` holds on `repository`, as the hub keeps it.
async fn lease_of(world: &mut Agent, holder: &str, repository: &str) -> Lease {
    let id = world.ownership.repository(repository);
    let lease = world
        .ownership
        .owners
        .ownership(&id)
        .await
        .expect("the registry answers")
        .lease
        .expect("a lease on the repository");
    assert_eq!(lease.holder, world.ownership.machine(holder));
    lease
}

#[then(
    expr = "the hub's dashboard lists the claim of {string} on the short ID of {string} refused, held by a removed machine until the end of the lease of {string}"
)]
async fn dashboard_held_by_removed(
    world: &mut Agent,
    machine: String,
    repository: String,
    holder: String,
) {
    let until = lease_of(world, &holder, &repository).await.binds_until();
    let id = world.ownership.repository(&repository);
    assert_eq!(
        dashboard_refused(world, &machine).await,
        [RefusedClaim {
            repository: RepositoryAlias::of_short_id(&id),
            why: RefusedBecause::HeldByRemoved { until: Some(until) },
        }]
    );
}

/// The hub's clock, and every machine's, reaches the instant the lease
/// `holder` held on `repository` stops binding.
#[when(expr = "the lease {string} held on {string} runs out")]
async fn lease_runs_out(world: &mut Agent, holder: String, repository: String) {
    let until = lease_of(world, &holder, &repository).await.binds_until();
    let left = until.duration_since(world.ownership.clock.now());
    world.ownership.pass(left);
}

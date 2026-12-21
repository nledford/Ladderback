//! Machine lease, listing and standing steps for `maintenance/ownership.feature`, `maintenance/paused.feature` and `maintenance/standing.feature`.

use super::*;

#[given(expr = "{string} is paired with the hub and has heard no grant from it")]
async fn paired_no_grant(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::ZERO)
        .await;
}

#[given(expr = "{string} isn't paired with a hub")]
async fn not_paired(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, false, SignedDuration::ZERO)
        .await;
}

#[given(expr = "the clock of {string} runs {int} days behind the hub's")]
async fn clock_behind(world: &mut Agent, machine: String, days: i64) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::from_hours(-24 * days))
        .await;
}

#[given(expr = "the clock of {string} runs {int} days ahead of the hub's")]
async fn clock_ahead(world: &mut Agent, machine: String, days: i64) {
    world
        .ownership
        .start_machine(&machine, true, SignedDuration::from_hours(24 * days))
        .await;
}

#[given(expr = "{string} claims the repository {string} and hears the hub's grants")]
#[when(expr = "{string} claims the repository {string} and hears the hub's grants")]
async fn claims_and_hears(world: &mut Agent, machine: String, repository: String) {
    world.ownership.hear(&machine, &repository).await;
}

#[when(
    expr = "{string} claims the repository {string} and hears the hub's grants every hour for {int} days"
)]
async fn hears_every_hour(world: &mut Agent, machine: String, repository: String, days: u32) {
    for _ in 0..days * 24 {
        world.ownership.hear(&machine, &repository).await;
        world.ownership.watch_both(&repository).await;
        world.ownership.pass(SignedDuration::from_hours(1));
        world.ownership.watch_both(&repository).await;
    }
    world.ownership.hear(&machine, &repository).await;
    world.ownership.watch_both(&repository).await;
}

#[given(expr = "{string} heard a grant of {string} at epoch {int}")]
async fn heard_a_grant(world: &mut Agent, machine: String, repository: String, number: u64) {
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::TheHub)
        .await;
    world.ownership.take(&machine, &grants).await;
    assert_eq!(world.ownership.holder(&machine).await.refused, vec![]);
}

#[given(expr = "{string} heard a grant of {string} at epoch {int} signed by another hub's key")]
async fn heard_another_hubs_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    // The hub has keys of its own, which signed none of it.
    world.ownership.keys().await;
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::AnotherHub)
        .await;
    world.ownership.take(&machine, &grants).await;
    assert_eq!(world.ownership.holder(&machine).await.refused, vec![]);
}

#[when("the person recovers the hub with its recovery seed")]
async fn recovers_the_hub(world: &mut Agent) {
    world.ownership.recover_hub(false).await;
}

#[when("the person recovers the hub with its recovery seed, its hub key lost")]
async fn recovers_the_hub_key_lost(world: &mut Agent) {
    world.ownership.recover_hub(true).await;
}

/// `machine` takes a grant of `repository` at `number` signed `by`, and
/// refuses none of it.
async fn hears_a_grant(
    world: &mut Agent,
    machine: &str,
    repository: &str,
    number: u64,
    by: SignedBy,
) {
    let grants = world
        .ownership
        .grant_at(machine, repository, number, by)
        .await;
    world.ownership.take(machine, &grants).await;
    assert_eq!(world.ownership.holder(machine).await.refused, vec![]);
}

#[when(
    expr = "{string} hears a grant of {string} at epoch {int} signed by the key the recovery replaced"
)]
async fn hears_the_replaced_keys_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    hears_a_grant(
        world,
        &machine,
        &repository,
        number,
        SignedBy::TheReplacedKey,
    )
    .await;
}

#[when(expr = "{string} hears a grant of {string} at epoch {int} signed by another hub's key")]
async fn hears_another_hubs_grant(
    world: &mut Agent,
    machine: String,
    repository: String,
    number: u64,
) {
    hears_a_grant(world, &machine, &repository, number, SignedBy::AnotherHub).await;
}

#[when(expr = "the hub grants {string} the repository {string} at epoch {int}")]
async fn hub_grants_at(world: &mut Agent, machine: String, repository: String, number: u64) {
    let grants = world
        .ownership
        .grant_at(&machine, &repository, number, SignedBy::TheHub)
        .await;
    world.ownership.take(&machine, &grants).await;
}

#[given(expr = "{string} lost its hub and holds no pin")]
async fn lost_its_hub(world: &mut Agent, machine: String) {
    let holder = world.ownership.holder(&machine).await;
    let fresh = Arc::new(InMemoryIdentity::default());
    // The machine keeps its own key: only the hub's pin is gone.
    if let Some(seed) = holder.identity.seed(SeedFile::AgentKey).await.unwrap() {
        fresh.keep_seed(SeedFile::AgentKey, seed).await.unwrap();
    }
    holder.identity = fresh.clone();
    holder.leases = Arc::new(MaintenanceLeases::new(
        fresh,
        holder.cache.clone(),
        holder.clock.clone(),
    ));
}

#[given(expr = "{string} paired with a hub from its token")]
async fn paired_from_a_token(world: &mut Agent, machine: String) {
    world
        .ownership
        .start_machine(&machine, false, SignedDuration::ZERO)
        .await;
    let hub = world.ownership.make_hub().await;
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "{string} pairs with a new hub")]
async fn pairs_with_a_new_hub(world: &mut Agent, machine: String) {
    let hub = world.ownership.make_hub().await;
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "{string} pairs again with that hub from a new token")]
async fn pairs_again(world: &mut Agent, machine: String) {
    let hub = world
        .ownership
        .paired_with
        .take()
        .expect("a hub the machine paired with");
    world.ownership.pair(&machine, hub).await;
}

#[when(expr = "the new hub grants {string} the repository {string} at epoch {int}")]
async fn new_hub_grants_at(world: &mut Agent, machine: String, repository: String, number: u64) {
    hub_grants_at(world, machine, repository, number).await;
}

#[when(expr = "{string} stops using {string} and the hub acknowledges its release")]
async fn stops_and_released(world: &mut Agent, machine: String, repository: String) {
    let agent = world.ownership.machine(&machine);
    let id = world.ownership.repository(&repository);
    let leases = world.ownership.holder(&machine).await.leases.clone();
    for (held, at) in leases.held().await.expect("the cache answers") {
        if held != id {
            continue;
        }
        world
            .ownership
            .use_case()
            .release(agent, &held, at)
            .await
            .expect("the registry answers")
            .expect("the hub takes the holder's release");
        leases.released(&held, at).await.expect("the cache answers");
    }
    world.ownership.report(&machine, Vec::new()).await;
}

#[then(expr = "{string} may maintain {string}")]
async fn may_maintain(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(world.ownership.permits(&machine, &repository).await, Ok(()));
}

#[then(expr = "{string} may not maintain {string}, because it holds no lease on it")]
async fn may_not_none_held(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(
        world.ownership.permits(&machine, &repository).await,
        Err(NoLease::NoneHeld)
    );
}

#[then(expr = "{string} may not maintain {string}, because its lease ran out")]
async fn may_not_ran_out(world: &mut Agent, machine: String, repository: String) {
    assert_eq!(
        world.ownership.permits(&machine, &repository).await,
        Err(NoLease::RanOut)
    );
}

#[then(expr = "{string} and {string} never both may maintain {string}")]
async fn never_both(world: &mut Agent, first: String, second: String, repository: String) {
    let both = world.ownership.permits(&first, &repository).await.is_ok()
        && world.ownership.permits(&second, &repository).await.is_ok();
    assert!(
        !world.ownership.both_maintained && !both,
        "{first} and {second} both maintained {repository} at once"
    );
}

#[then(expr = "{string} refused the grant of {string} as below the highest it has seen")]
async fn refused_lower(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    let refused = &world.ownership.holder(&machine).await.refused;
    assert!(
        matches!(refused.as_slice(), [EpochLower { repository, .. }] if *repository == id),
        "{refused:?}"
    );
}

/// `machine`'s configuration: `repository`, of its ID on the hub, asking
/// `maintenance` of it, and, when `rule` names a channel, a rule that sends
/// `repo.maintenance_paused` to that webhook channel.
async fn asks_to_maintain_with(
    world: &mut Agent,
    machine: &str,
    repository: &str,
    maintenance: Maintenance,
    rule: Option<(&str, EventKind)>,
) {
    let entry = repository_entry(world, repository, maintenance);
    let mut config = AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        BTreeMap::from([(RepositoryAlias::parse(repository).unwrap(), entry)]),
        vec![],
    )
    .unwrap();
    let secrets = Arc::new(FakeSecrets::new());
    if let Some((name, event)) = rule {
        secrets.set_env("DEMO_OPS_URL", "https://ops.example/hook");
        let channel = ChannelName::parse(name).unwrap();
        let notifications = Notifications::new(
            BTreeMap::from([(
                channel.clone(),
                Channel::new(
                    ChannelKind::Webhook,
                    SecretRef::Env("DEMO_OPS_URL".to_owned()),
                    None,
                )
                .unwrap(),
            )]),
            BTreeMap::from([(
                RuleName::parse(name).unwrap(),
                Rule::new(BTreeSet::from([event]), channel, BTreeSet::new(), None).unwrap(),
            )]),
        )
        .unwrap();
        config = config.with_notifications(notifications).unwrap();
    }
    keeps_config(world, machine, &config, secrets).await;
}

/// The entry of `repository`, of its ID on the hub, asking `maintenance`
/// of it.
fn repository_entry(
    world: &mut Agent,
    repository: &str,
    maintenance: Maintenance,
) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id: Some(world.ownership.repository(repository)),
        settings: RepositorySettings {
            repository: format!("/srv/{repository}"),
            repo_hot: None,
            password: SecretRef::Env("DEMO_PASSWORD".to_owned()),
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        },
        maintenance,
        group_by: GroupBy::default(),
        hooks: Hooks::default(),
        schedules: Default::default(),
    }
}

/// `machine` keeps `config`, its secrets from `secrets`, and tells its
/// notification rules through it.
async fn keeps_config(
    world: &mut Agent,
    machine: &str,
    config: &AgentConfig,
    secrets: Arc<FakeSecrets>,
) {
    let store = InMemoryConfigStore::new();
    store.save(config).await.unwrap();
    let config: Arc<dyn ConfigStore> = Arc::new(store);
    let notifier = Arc::new(RecordingNotifier::new());
    let notify = Arc::new(Notify::new(
        config.clone(),
        Arc::new(InMemoryOperationStore::new()),
        secrets,
        notifier.clone(),
    ));
    world.ownership.watchers.insert(
        machine.to_owned(),
        Watcher {
            config,
            notify,
            notifier,
        },
    );
}

#[given(expr = "{string} asks to maintain {string}")]
async fn asks_to_maintain(world: &mut Agent, machine: String, repository: String) {
    asks_to_maintain_with(world, &machine, &repository, Maintenance::Local, None).await;
}

#[given(expr = "{string} keeps {string} without maintaining it")]
async fn keeps_without_maintaining(world: &mut Agent, machine: String, repository: String) {
    asks_to_maintain_with(world, &machine, &repository, Maintenance::None, None).await;
}

/// `machine` turns maintenance of `repository` on, as the Snapshots page's
/// toggle does, which notes a pause at once when it holds no lease (#1671).
#[when(expr = "{string} turns on maintenance of {string}")]
async fn turns_on_maintenance(world: &mut Agent, machine: String, repository: String) {
    let leases = world.ownership.holder(&machine).await.leases.clone();
    let config = watcher(world, &machine).config.clone();
    let changed = app::repositories::ChangeMaintainer::new(
        config,
        Arc::new(InMemoryOperationStore::new()),
        Arc::default(),
    )
    .with_leases(leases)
    .change(&RepositoryAlias::parse(&repository).unwrap(), true)
    .await;
    assert_eq!(changed, Ok(Maintenance::Local));
}

#[given(
    expr = "{string} asks to maintain {string}, with a rule that sends \"repo.maintenance_paused\" to the webhook channel {string}"
)]
async fn asks_to_maintain_with_a_rule(
    world: &mut Agent,
    machine: String,
    repository: String,
    channel: String,
) {
    asks_to_maintain_with(
        world,
        &machine,
        &repository,
        Maintenance::Local,
        Some((&channel, EventKind::RepoMaintenancePaused)),
    )
    .await;
}

#[when("a day passes on the hub")]
fn a_day_passes(world: &mut Agent) {
    world.ownership.pass(SignedDuration::from_hours(24));
}

#[when(expr = "{string} watches its maintenance")]
async fn watches(world: &mut Agent, machine: String) {
    let leases = world.ownership.holder(&machine).await.leases.clone();
    let watcher = watcher(world, &machine);
    let watch = WatchPauses::new(watcher.config.clone(), leases, watcher.notify.clone());
    assert_eq!(watch.watch().await, vec![]);
}

/// Since when `machine` says its maintenance of `repository` is paused.
async fn paused(world: &mut Agent, machine: &str, repository: &str) -> Option<Timestamp> {
    let id = world.ownership.repository(repository);
    world
        .ownership
        .holder(machine)
        .await
        .leases
        .paused(Some(&id))
        .await
}

/// `days` days before now on `machine`'s clock.
async fn days_ago(world: &mut Agent, machine: &str, days: i64) -> Timestamp {
    let now = world.ownership.holder(machine).await.clock.now();
    now.checked_sub(SignedDuration::from_hours(24 * days))
        .unwrap()
}

#[then(
    expr = "maintenance of {string} on {string} is paused since its lease ran out {int} days ago"
)]
#[then(expr = "maintenance of {string} on {string} is paused since {int} days ago")]
async fn paused_since(world: &mut Agent, repository: String, machine: String, days: i64) {
    let since = days_ago(world, &machine, days).await;
    assert_eq!(paused(world, &machine, &repository).await, Some(since));
}

/// Paused since `machine`'s clock reads now: turning maintenance on noted
/// the pause the moment it saw no lease, with no watch since (#1671).
#[then(expr = "maintenance of {string} on {string} is paused since now")]
async fn paused_since_now(world: &mut Agent, repository: String, machine: String) {
    let now = world.ownership.holder(&machine).await.clock.now();
    assert_eq!(paused(world, &machine, &repository).await, Some(now));
}

#[then(expr = "maintenance of {string} on {string} isn't paused")]
async fn not_paused(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(paused(world, &machine, &repository).await, None);
}

/// The watcher of the machine the scenario named.
fn watcher<'a>(world: &'a Agent, machine: &str) -> &'a Watcher {
    world
        .ownership
        .watchers
        .get(machine)
        .expect("a machine the scenario named")
}

#[then(expr = "{string} sent no notification")]
fn sent_nothing(world: &mut Agent, machine: String) {
    let sent = watcher(world, &machine).notifier.delivered();
    assert!(sent.is_empty(), "{sent:?}");
}

#[then(
    expr = "{string} was sent {string} for the repository {string}, paused since {int} days ago"
)]
async fn was_sent(
    world: &mut Agent,
    channel: String,
    event: String,
    repository: String,
    days: i64,
) {
    let machine = world.ownership.watchers.keys().next().cloned().unwrap();
    let since = days_ago(world, &machine, days).await;
    let sent = watcher(world, &machine).notifier.delivered();
    let [notification] = sent.as_slice() else {
        panic!("one notification to {channel}: {sent:?}");
    };
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification.event.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(notification.event.at, since);
    assert_eq!(notification.event.operation, None);
}

#[then(expr = "{string} was sent {string} only once")]
fn sent_once(world: &mut Agent, channel: String, event: String) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .filter(|notification| notification.event.kind.name() == event)
        .collect();
    assert_eq!(sent.len(), 1, "{event} to {channel}: {sent:?}");
}

#[given(expr = "{string} asks to maintain the repository {string}")]
async fn asks_to_maintain_the_repository(world: &mut Agent, machine: String, repository: String) {
    let id = world.ownership.repository(&repository);
    world.ownership.holder(&machine).await.maintains.push(id);
}

#[given(
    expr = "{string} listed {string}, which holds a snapshot another machine made {int} days ago"
)]
async fn listed_another_machines(
    world: &mut Agent,
    machine: String,
    repository: String,
    days: i64,
) {
    world
        .ownership
        .list(&machine, &repository, another_machine(), days)
        .await;
}

#[given(expr = "{string} listed {string}, which holds only its own snapshots")]
async fn listed_its_own(world: &mut Agent, machine: String, repository: String) {
    let me = world.ownership.machine(&machine);
    world.ownership.list(&machine, &repository, me, 1).await;
}

#[given(
    expr = "{string} listed {string}, which holds the history its earlier installation made {int} days ago"
)]
async fn listed_earlier_history(world: &mut Agent, machine: String, repository: String, days: i64) {
    world
        .ownership
        .list(&machine, &repository, earlier_installation(), days)
        .await;
}

/// An adoption rewrites the history under this machine's agent tag (§16,
/// decision 62), so the listing after it shows this machine's tag.
#[given(
    expr = "{string} listed {string}, which holds the history its earlier installation made {int} days ago, adopted since"
)]
async fn listed_adopted_history(world: &mut Agent, machine: String, repository: String, days: i64) {
    let me = world.ownership.machine(&machine);
    world.ownership.list(&machine, &repository, me, days).await;
}

#[when(expr = "{string} reports the repositories it uses")]
async fn reports_its_repositories(world: &mut Agent, machine: String) {
    world.ownership.report_uses(&machine).await;
}

#[then(expr = "{string} told the hub that {string} holds another machine's snapshots")]
async fn told_others(world: &mut Agent, machine: String, repository: String) {
    let told = world.ownership.told(&machine, &repository).await;
    assert!(told.holds_other_agents_snapshots, "{told:?}");
}

#[then(expr = "{string} told the hub that {string} holds no other machine's snapshots")]
async fn told_no_others(world: &mut Agent, machine: String, repository: String) {
    let told = world.ownership.told(&machine, &repository).await;
    assert!(!told.holds_other_agents_snapshots, "{told:?}");
}

#[given(expr = "{string} holds only snapshots {string} made")]
async fn holds_only_own(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    let me = world.ownership.machine(&machine);
    let holder = world.ownership.holder(&machine).await;
    let made = holder.clock.now() - SignedDuration::from_hours(24);
    holder.engine.holds(id, vec![snapshot_of(me, made)]);
}

#[given(expr = "{string} synced with the hub")]
#[when(expr = "{string} syncs with the hub")]
async fn syncs(world: &mut Agent, machine: String) {
    world.ownership.sync(&machine).await;
}

#[when(expr = "another machine backs up to {string}")]
async fn another_backs_up(world: &mut Agent, repository: String) {
    let id = world.ownership.repository(&repository);
    for holder in world.ownership.holders.values() {
        let made = holder.clock.now();
        holder
            .engine
            .holds(id.clone(), vec![snapshot_of(another_machine(), made)]);
    }
}

#[then(expr = "{string} listed {string} {int} time(s)")]
async fn listed_times(world: &mut Agent, machine: String, repository: String, times: usize) {
    let id = world.ownership.repository(&repository);
    let holder = world.ownership.holder(&machine).await;
    assert_eq!(holder.engine.listings(&id), times);
}

#[given(
    expr = "{string} asks to maintain {string}, with a rule that sends \"repo.claim_rejected\" to the webhook channel {string}"
)]
async fn asks_to_maintain_with_a_refusal_rule(
    world: &mut Agent,
    machine: String,
    repository: String,
    channel: String,
) {
    asks_to_maintain_with(
        world,
        &machine,
        &repository,
        Maintenance::Local,
        Some((&channel, EventKind::RepoClaimRejected)),
    )
    .await;
}

#[when(
    expr = "{string} claims the repository {string}, which holds another machine's snapshots, and hears the hub's answer"
)]
async fn claims_shared_and_hears(world: &mut Agent, machine: String, repository: String) {
    world
        .ownership
        .hear_shared(&machine, &repository, true)
        .await;
}

#[given(expr = "{string} heard that the hub holds it pending")]
async fn heard_pending(world: &mut Agent, machine: String) {
    world.ownership.holder(&machine).await.approved = Some(false);
}

#[given(expr = "listing {string} on {string} has failed since now")]
async fn listing_failing(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    let holder = world.ownership.holder(&machine).await;
    let now = holder.clock.now();
    holder.listing_failing.insert(id, now);
}

#[given(expr = "listing {string} on {string} fails")]
async fn listing_fails(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    world
        .ownership
        .holder(&machine)
        .await
        .engine
        .fails(id, true);
}

/// The person edits the configuration, writing another password for
/// `repository`, as when the one it held was wrong.
#[when(expr = "the person writes another password for {string} into the configuration of {string}")]
async fn writes_another_password(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    world.ownership.holder(&machine).await.passwords.insert(
        id,
        SecretRef::Inline(SecretValue::new("corrected-password")),
    );
}

#[when(expr = "listing {string} on {string} succeeds again")]
async fn listing_succeeds(world: &mut Agent, repository: String, machine: String) {
    let id = world.ownership.repository(&repository);
    world
        .ownership
        .holder(&machine)
        .await
        .engine
        .fails(id, false);
}

#[given(expr = "{string} synced with the hub every {int} minutes for {int} day(s)")]
#[when(expr = "{string} syncs with the hub every {int} minutes for {int} day(s)")]
async fn syncs_every(world: &mut Agent, machine: String, minutes: i64, days: i64) {
    let every = SignedDuration::from_mins(minutes);
    for _ in 0..(days * 24 * 60 / minutes) {
        world.ownership.sync(&machine).await;
        world.ownership.pass(every);
    }
    world.ownership.sync(&machine).await;
}

/// `machine` starts again over the cache and key files it kept.
#[when(expr = "{string} restarts")]
async fn machine_restarts(world: &mut Agent, machine: String) {
    let holder = world.ownership.holder(&machine).await;
    holder.leases = Arc::new(MaintenanceLeases::new(
        holder.identity.clone(),
        holder.cache.clone(),
        holder.clock.clone(),
    ));
}

/// `machine`'s maintenance standing on `repository` now.
async fn standing(world: &mut Agent, machine: &str, repository: &str) -> MaintenanceStanding {
    let config = watcher(world, machine).config.load().await.unwrap();
    let holder = world.ownership.holder(machine).await;
    let mut standings = holder
        .leases
        .standings(&config, holder.approved, &holder.listing_failing)
        .await;
    standings
        .remove(&RepositoryAlias::parse(repository).unwrap())
        .expect("a standing for each repository the machine keeps")
}

/// The reason `machine`'s maintenance of `repository` is paused.
async fn pause_reason(world: &mut Agent, machine: &str, repository: &str) -> PauseReason {
    match standing(world, machine, repository).await {
        MaintenanceStanding::Paused { reason, .. } => reason,
        other => panic!("paused: {other:?}"),
    }
}

#[then(expr = "the maintenance standing of {string} on {string} is maintaining")]
async fn standing_maintaining(world: &mut Agent, repository: String, machine: String) {
    let standing = standing(world, &machine, &repository).await;
    assert!(
        matches!(standing, MaintenanceStanding::Maintaining { .. }),
        "{standing:?}"
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is not its own")]
async fn standing_not_ours(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        standing(world, &machine, &repository).await,
        MaintenanceStanding::NotOurs { left_out: false }
    );
}

#[then(
    expr = "the maintenance standing of {string} on {string} is refused because {string} maintains it"
)]
async fn standing_refused_by(
    world: &mut Agent,
    repository: String,
    machine: String,
    holder: String,
) {
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(&reason, PauseReason::Refused { held_by: Some(held_by), .. }
            if *held_by == Hostname::parse(&holder).unwrap()),
        "{reason:?}"
    );
}

#[then(
    expr = "the maintenance standing of {string} on {string} is refused because another machine uses it"
)]
async fn standing_refused_shared(world: &mut Agent, repository: String, machine: String) {
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(reason, PauseReason::Refused { held_by: None, .. }),
        "{reason:?}"
    );
}

/// The hub refused `machine`'s claim on `repository` first `days` days ago
/// on `machine`'s clock, whatever refusals it repeated since.
#[then(expr = "the claim of {string} on {string} was first refused {int} days ago")]
async fn refused_days_ago(world: &mut Agent, repository: String, machine: String, days: i64) {
    let first = days_ago(world, &machine, days).await;
    let reason = pause_reason(world, &machine, &repository).await;
    assert!(
        matches!(reason, PauseReason::Refused { at: Some(at), .. } if at == first),
        "{reason:?}"
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is awaiting a grant")]
async fn standing_awaiting_grant(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::AwaitingGrant
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is awaiting approval")]
async fn standing_awaiting_approval(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::AwaitingApproval
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is a lease that ran out")]
async fn standing_lease_expired(world: &mut Agent, repository: String, machine: String) {
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::LeaseExpired
    );
}

#[then(expr = "the maintenance standing of {string} on {string} is a listing failing since now")]
async fn standing_listing_failing(world: &mut Agent, repository: String, machine: String) {
    let now = world.ownership.holder(&machine).await.clock.now();
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::ListingFailing { since: now }
    );
}

#[then(expr = "{string} was sent {string} for the repository {string}, held by {string}")]
fn sent_refusal(
    world: &mut Agent,
    channel: String,
    event: String,
    repository: String,
    holder: String,
) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .collect();
    let [notification] = sent.as_slice() else {
        panic!("one notification to {channel}: {sent:?}");
    };
    assert_eq!(notification.event.kind.name(), event);
    assert_eq!(
        notification.event.repository,
        Some(RepositoryAlias::parse(&repository).unwrap())
    );
    assert_eq!(
        notification.event.holder,
        Some(Hostname::parse(&holder).unwrap())
    );
}

#[then(expr = "{string} was sent {string} {int} times")]
fn sent_times(world: &mut Agent, channel: String, event: String, times: usize) {
    let sent: Vec<_> = world
        .ownership
        .watchers
        .values()
        .flat_map(|watcher| watcher.notifier.delivered())
        .filter(|notification| notification.event.kind.name() == event)
        .collect();
    assert_eq!(sent.len(), times, "{event} to {channel}: {sent:?}");
}

/// `machine` asks to maintain `local` repositories itself and gives
/// `hub` others to the hub, whose IDs are lower than its own (#2046).
#[given(
    expr = "{string} asks to maintain {int} repositories and gives {int} others, of lower IDs, to the hub"
)]
async fn asks_to_maintain_many(world: &mut Agent, machine: String, local: usize, hub: usize) {
    let entries: BTreeMap<RepositoryAlias, RepositoryConfig> = (0..hub)
        .map(|n| (format!("hub-{n}"), Maintenance::Hub))
        .chain((0..local).map(|n| (format!("own-{n}"), Maintenance::Local)))
        .map(|(name, maintenance)| {
            let entry = repository_entry(world, &name, maintenance);
            (RepositoryAlias::parse(&name).unwrap(), entry)
        })
        .collect();
    let config =
        AgentConfig::new(AgentSettings::default(), Hooks::default(), entries, vec![]).unwrap();
    keeps_config(world, &machine, &config, Arc::new(FakeSecrets::new())).await;
}

#[when(expr = "{string} reports its repositories to a hub before pages and hears its grants")]
async fn reports_and_hears(world: &mut Agent, machine: String) {
    world.ownership.hear_planned(&machine).await;
}

#[then(expr = "{string} maintains the first {int} repositories it asks to maintain, by ID")]
async fn maintains_the_first(world: &mut Agent, machine: String, count: usize) {
    for n in 0..count {
        let repository = format!("own-{n}");
        let standing = standing(world, &machine, &repository).await;
        assert!(
            matches!(standing, MaintenanceStanding::Maintaining { .. }),
            "{repository}: {standing:?}"
        );
    }
}

#[then(
    expr = "the maintenance standing of the repository {string} asks to maintain {int}th by ID is left out of its report"
)]
async fn left_out_of_report(world: &mut Agent, machine: String, nth: usize) {
    let repository = format!("own-{}", nth - 1);
    assert_eq!(
        pause_reason(world, &machine, &repository).await,
        PauseReason::LeftOutOfReport
    );
}

/// The first repository, by ID, that `machine` gives to the hub is past
/// what its report names: the standing says so though it isn't a claim
/// (#2211).
#[then(
    expr = "the maintenance standing of the first repository by ID that {string} gives the hub is not its own, and left out of its report"
)]
async fn hubs_left_out_of_report(world: &mut Agent, machine: String) {
    assert_eq!(
        standing(world, &machine, "hub-0").await,
        MaintenanceStanding::NotOurs { left_out: true }
    );
}

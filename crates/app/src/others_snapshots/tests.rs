use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use domain::execution::FailureReason;
use domain::execution::plan_tags::{MACHINE_TAG_PREFIX, PLAN_TAG_PREFIX};
use domain::maintenance::RepositoryReport;
use domain::planning::{
    AgentConfig, AgentSettings, GroupBy, Hooks, Maintenance, RepositoryConfig, RepositorySettings,
};
use domain::secrets::{SecretRef, SecretValue};
use domain::{
    AgentId, OperationId, RepositoryAlias, RepositoryId, SignedDuration, SnapshotId, Timestamp,
    Uuid,
};
use futures::StreamExt;

use super::{ListingsDue, NoteListings, OthersSnapshots};
use crate::fakes::{
    FakeClock, FakeSecrets, InMemoryConfigStore, InMemoryOperationStore, ListingEngine,
    SeededRandom,
};
use crate::ports::{
    Clock as _, ConfigStore as _, Engine, EngineError, EngineEvent, EngineResult, Job, JobControl,
    OperationStore as _, RepositoryAccess, RunningJob, SnapshotSummary, Start,
};
use crate::secrets::ResolveRepository;
use crate::snapshots::ListSnapshots;

fn machine() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(1))
}

fn another_machine() -> AgentId {
    AgentId::from_uuid(Uuid::from_u128(2))
}

fn photos() -> RepositoryId {
    RepositoryId::parse(&"a".repeat(64)).unwrap()
}

fn music() -> RepositoryId {
    RepositoryId::parse(&"b".repeat(64)).unwrap()
}

fn videos() -> RepositoryId {
    RepositoryId::parse(&"c".repeat(64)).unwrap()
}

fn letters() -> RepositoryId {
    RepositoryId::parse(&"d".repeat(64)).unwrap()
}

fn now() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn days(count: i64) -> SignedDuration {
    SignedDuration::from_hours(count * 24)
}

const NANOSECOND: SignedDuration = SignedDuration::from_nanos(1);

/// A snapshot `agent`'s plan `home` made at `time`.
fn made_by(agent: &AgentId, time: Timestamp) -> SnapshotSummary {
    SnapshotSummary {
        id: SnapshotId::parse(&format!("{:064x}", time.as_second())).unwrap(),
        time,
        offset: domain::Offset::UTC,
        hostname: "demo-host".to_owned(),
        label: String::new(),
        program_version: String::new(),
        tags: vec![
            format!("{PLAN_TAG_PREFIX}home"),
            format!("{MACHINE_TAG_PREFIX}{}", agent.as_uuid().hyphenated()),
        ],
        paths: vec!["/home/demo".to_owned()],
        paths_truncated: false,
        tags_truncated: false,
    }
}

/// Whether [`machine`] reports `repository` as holding another agent's
/// snapshots at `at`.
fn holds(seen: &OthersSnapshots, repository: RepositoryId, at: Timestamp) -> bool {
    seen.report(repository, Maintenance::Local, &machine(), at)
        .holds_other_agents_snapshots
}

#[test]
fn i1_a_repository_never_listed_is_reported_as_holding_another_agents_snapshots() {
    let seen = OthersSnapshots::default();
    assert_eq!(
        seen.report(photos(), Maintenance::Local, &machine(), now()),
        RepositoryReport {
            repository: photos(),
            request: Maintenance::Local,
            holds_other_agents_snapshots: true,
            floor: None,
        }
    );
    assert!(seen.due(&photos(), &machine(), now()));
}

#[test]
fn a_listed_repository_is_reported_with_its_request_and_what_its_listing_showed() {
    let seen = OthersSnapshots::default();
    seen.listed(photos(), machine(), now(), &[made_by(&machine(), now())]);
    for request in [Maintenance::Local, Maintenance::Hub, Maintenance::None] {
        assert_eq!(
            seen.report(photos(), request, &machine(), now()),
            RepositoryReport {
                repository: photos(),
                request,
                holds_other_agents_snapshots: false,
                floor: None,
            }
        );
    }
    assert!(!seen.due(&photos(), &machine(), now()));
}

#[test]
fn i1_another_agents_snapshot_counts_until_it_is_30_days_old_without_a_new_listing() {
    let seen = OthersSnapshots::default();
    let half_a_day = SignedDuration::from_hours(12);
    seen.listed(
        photos(),
        machine(),
        now(),
        &[
            made_by(&machine(), now()),
            made_by(&another_machine(), now() - days(30) + half_a_day),
        ],
    );
    assert!(holds(&seen, photos(), now()));
    assert!(holds(&seen, photos(), now() + half_a_day));
    assert!(!holds(&seen, photos(), now() + half_a_day + NANOSECOND));
}

#[test]
fn i1_a_listing_stands_for_a_day_and_is_then_reported_as_holding_another_agents_snapshots() {
    let seen = OthersSnapshots::default();
    seen.listed(photos(), machine(), now(), &[made_by(&machine(), now())]);
    let day = days(1);
    for (at, stands) in [
        (now() + day, true),
        (now() + day + NANOSECOND, false),
        (now() - day, true),
        (now() - day - NANOSECOND, false),
    ] {
        assert_eq!(holds(&seen, photos(), at), !stands, "{at}");
        assert_eq!(seen.due(&photos(), &machine(), at), !stands, "{at}");
    }
}

#[test]
fn i1_a_listing_judged_for_another_machine_id_counts_as_none() {
    let seen = OthersSnapshots::default();
    seen.listed(
        photos(),
        another_machine(),
        now(),
        &[made_by(&machine(), now())],
    );
    assert!(holds(&seen, photos(), now()));
    assert!(seen.due(&photos(), &machine(), now()));
}

#[test]
fn a_later_listing_replaces_an_earlier_one_as_after_an_adoption() {
    let seen = OthersSnapshots::default();
    seen.listed(
        photos(),
        machine(),
        now(),
        &[made_by(&another_machine(), now())],
    );
    assert!(holds(&seen, photos(), now()));
    // The adoption rewrote the earlier installation's history under this
    // machine's tags (decision 62).
    seen.listed(photos(), machine(), now(), &[made_by(&machine(), now())]);
    assert!(!holds(&seen, photos(), now()));
}

#[test]
fn each_repository_keeps_its_own_listing() {
    let seen = OthersSnapshots::default();
    seen.listed(photos(), machine(), now(), &[]);
    assert!(!holds(&seen, photos(), now()));
    assert!(holds(&seen, music(), now()));
}

/// An engine that answers every job with `events`.
struct Answers(Vec<EngineEvent>);

struct Stop;

#[async_trait]
impl JobControl for Stop {
    async fn stop(&mut self) {}
}

#[async_trait]
impl Engine for Answers {
    async fn run(&self, _op: OperationId, _job: Job) -> Result<RunningJob, EngineError> {
        Ok(RunningJob {
            events: futures::stream::iter(self.0.clone()).boxed(),
            control: Box::new(Stop),
        })
    }
}

fn access() -> RepositoryAccess {
    RepositoryAccess {
        repository: "/srv/photos".to_owned(),
        repo_hot: None,
        password: SecretValue::new("demo-password"),
        options: BTreeMap::new(),
        options_hot: BTreeMap::new(),
        options_cold: BTreeMap::new(),
        secrets: Vec::new(),
        id: None,
        entry: None,
    }
}

fn started(repository: Option<RepositoryId>) -> EngineEvent {
    EngineEvent::Started {
        index_read_at: now(),
        repository,
    }
}

/// Runs `job` on an engine answering `events` through [`NoteListings`]
/// into `seen`, on a clock at [`now`], and returns the events that passed.
async fn run_noted(
    seen: &Arc<OthersSnapshots>,
    job: Job,
    events: Vec<EngineEvent>,
) -> Vec<EngineEvent> {
    let noting = NoteListings::new(
        Arc::new(Answers(events)),
        Arc::clone(seen),
        machine(),
        Arc::new(FakeClock::new(now())),
    );
    let running = noting
        .run(OperationId::from_uuid(Uuid::from_u128(7)), job)
        .await
        .unwrap();
    running.events.collect().await
}

#[tokio::test]
async fn a_listing_is_noted_for_the_repository_it_opened_as_of_its_start() {
    let seen = Arc::new(OthersSnapshots::default());
    let events = vec![
        started(Some(photos())),
        EngineEvent::Succeeded(EngineResult::Snapshots(vec![made_by(&machine(), now())])),
    ];
    let passed = run_noted(&seen, Job::Ls(access()), events.clone()).await;
    assert_eq!(passed, events);
    assert!(!holds(&seen, photos(), now()));
    assert!(holds(&seen, music(), now()));
    // Noted at the clock's now when it started: it stands a day from then.
    assert!(!holds(&seen, photos(), now() + days(1)));
    assert!(holds(&seen, photos(), now() + days(1) + NANOSECOND));
}

#[tokio::test]
async fn i1_a_listing_that_finds_another_agents_recent_snapshot_is_noted() {
    let seen = Arc::new(OthersSnapshots::default());
    seen.listed(photos(), machine(), now(), &[]);
    run_noted(
        &seen,
        Job::Ls(access()),
        vec![
            started(Some(photos())),
            EngineEvent::Succeeded(EngineResult::Snapshots(vec![made_by(
                &another_machine(),
                now() - days(3),
            )])),
        ],
    )
    .await;
    assert!(holds(&seen, photos(), now()));
}

#[tokio::test]
async fn a_failed_listing_one_that_opened_no_repository_and_any_other_job_note_nothing() {
    let others = || {
        EngineEvent::Succeeded(EngineResult::Snapshots(vec![made_by(
            &another_machine(),
            now(),
        )]))
    };
    for (job, events) in [
        (
            Job::Ls(access()),
            vec![
                started(Some(photos())),
                EngineEvent::Failed(FailureReason::EngineFailed {
                    detail: "the listing failed".to_owned(),
                }),
            ],
        ),
        (Job::Ls(access()), vec![started(None), others()]),
        (
            Job::Identify(access()),
            vec![started(Some(photos())), others()],
        ),
    ] {
        let seen = Arc::new(OthersSnapshots::default());
        seen.listed(photos(), machine(), now(), &[]);
        run_noted(&seen, job, events).await;
        assert!(!holds(&seen, photos(), now()));
    }
}

/// An entry of the repository `id`, under the alias `alias`, asking for
/// `maintenance`.
fn entry(alias: &str, id: Option<RepositoryId>, maintenance: Maintenance) -> RepositoryConfig {
    RepositoryConfig {
        locations: Default::default(),
        id,
        settings: RepositorySettings {
            repository: format!("/srv/{alias}"),
            repo_hot: None,
            password: SecretRef::Inline(SecretValue::new("demo-password")),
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

/// A machine's listings before its syncs, of a configuration that asks to
/// maintain `photos` and `music` here, `videos` by the hub, and `letters`
/// nowhere, and holds an entry asking to maintain here whose repository ID
/// isn't known yet.
struct Due {
    listings: ListingsDue,
    engine: Arc<ListingEngine>,
    seen: Arc<OthersSnapshots>,
    clock: Arc<FakeClock>,
    operations: Arc<InMemoryOperationStore>,
    config: Arc<InMemoryConfigStore>,
}

/// The configuration [`due`] describes, with `photos` as `edited` makes
/// its entry.
fn due_config(edited: impl FnOnce(&mut RepositoryConfig)) -> AgentConfig {
    let mut photos_entry = entry("photos", Some(photos()), Maintenance::Local);
    edited(&mut photos_entry);
    let repositories = [
        ("music", Some(music()), Maintenance::Local),
        ("videos", Some(videos()), Maintenance::Hub),
        ("letters", Some(letters()), Maintenance::None),
        ("unopened", None, Maintenance::Local),
    ]
    .into_iter()
    .map(|(alias, id, maintenance)| {
        (
            RepositoryAlias::parse(alias).unwrap(),
            entry(alias, id, maintenance),
        )
    })
    .chain([(RepositoryAlias::parse("photos").unwrap(), photos_entry)])
    .collect();
    AgentConfig::new(
        AgentSettings::default(),
        Hooks::default(),
        repositories,
        Vec::new(),
    )
    .unwrap()
}

async fn due() -> Due {
    let config = Arc::new(InMemoryConfigStore::new());
    config.save(&due_config(|_| {})).await.unwrap();
    let engine = Arc::new(ListingEngine::default());
    let seen = Arc::new(OthersSnapshots::default());
    let clock = Arc::new(FakeClock::new(now()));
    let operations = Arc::new(InMemoryOperationStore::new());
    // The other places a person may keep a repository's password, each
    // holding one.
    let secrets = Arc::new(FakeSecrets::default());
    secrets.set_env("PHOTOS_PASSWORD", "demo-password");
    secrets.write_file("/etc/ladderback/photos-password", b"demo-password\n", 0o600);
    secrets.set_keyring_entry(
        &domain::secrets::KeyringEntry::parse("ladderback/photos-new").unwrap(),
        "demo-password",
    );
    let listing = ListSnapshots::new(
        Arc::new(NoteListings::new(
            engine.clone(),
            Arc::clone(&seen),
            machine(),
            clock.clone(),
        )),
        clock.clone(),
        ResolveRepository::new(secrets),
        Arc::default(),
    );
    let listings = ListingsDue::new(
        config.clone(),
        operations.clone(),
        Arc::clone(&seen),
        listing,
        Arc::new(SeededRandom::new(1)),
        machine(),
        clock.clone(),
    );
    Due {
        listings,
        engine,
        seen,
        clock,
        operations,
        config,
    }
}

impl Due {
    fn listed(&self) -> [usize; 4] {
        [photos(), music(), videos(), letters()].map(|id| self.engine.listings(&id))
    }

    fn holds(&self, repository: RepositoryId) -> bool {
        holds(&self.seen, repository, self.clock.now())
    }
}

/// Before a sync, each repository the machine asks to maintain here is
/// listed once, and only once while its listing stands, so the report says
/// what it holds (§7.3, decision 156, I1).
#[tokio::test]
async fn i1_each_local_repository_is_listed_once_before_a_sync_and_reported_as_it_holds() {
    let due = due().await;
    due.engine.holds(photos(), vec![made_by(&machine(), now())]);
    due.engine
        .holds(music(), vec![made_by(&another_machine(), now() - days(3))]);
    assert!(due.holds(photos()));
    due.listings.list().await;
    assert_eq!(due.listed(), [1, 1, 0, 0]);
    assert!(!due.holds(photos()));
    assert!(due.holds(music()));
    due.listings.list().await;
    assert_eq!(due.listed(), [1, 1, 0, 0]);
}

/// A listing older than a day is run again at the next sync, which then
/// sees what was backed up to the repository since (decision 156, I1).
#[tokio::test]
async fn i1_a_listing_older_than_a_day_is_run_again_at_the_next_sync() {
    let due = due().await;
    due.listings.list().await;
    assert!(!due.holds(photos()));
    due.engine
        .holds(photos(), vec![made_by(&another_machine(), now())]);
    due.clock.advance(days(1));
    due.listings.list().await;
    assert_eq!(due.listed(), [1, 1, 0, 0]);
    assert!(!due.holds(photos()));
    due.clock.advance(NANOSECOND);
    assert!(due.holds(photos()));
    due.listings.list().await;
    assert_eq!(due.listed(), [2, 2, 0, 0]);
    assert!(due.holds(photos()));
}

/// A listing that fails leaves the repository reported as holding another
/// agent's snapshots, while the machine waits to list it again too, is
/// warned of once, and is tried again once 5 minutes have passed, until
/// one succeeds (decision 156, #2217, I1).
#[tokio::test]
async fn i1_a_failed_listing_is_tried_again_after_5_minutes_and_warned_of_once() {
    crate::test_log::capture_the_log();
    let due = due().await;
    due.engine.fails(photos(), true);
    due.listings.list().await;
    due.clock
        .advance(domain::maintenance::LISTING_RETRY_FIRST - NANOSECOND);
    due.listings.list().await;
    assert_eq!(due.listed(), [1, 1, 0, 0]);
    assert!(due.holds(photos()));
    due.clock.advance(NANOSECOND);
    due.listings.list().await;
    assert_eq!(due.listed(), [2, 1, 0, 0]);
    assert!(due.holds(photos()));
    let warned = |module| {
        crate::test_log::logged_by(module)
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .count()
    };
    assert_eq!(warned("app::others_snapshots"), 1);
    due.engine.fails(photos(), false);
    due.clock.advance(SignedDuration::from_mins(10));
    due.listings.list().await;
    assert_eq!(due.listed(), [3, 1, 0, 0]);
    assert!(!due.holds(photos()));
    // A later failure is a new streak, warned of again.
    due.engine.fails(photos(), true);
    due.clock.advance(days(2));
    due.listings.list().await;
    assert_eq!(warned("app::others_snapshots"), 1);
}

/// A repository whose listings keep failing is listed again 5 minutes after
/// the first failure, then after twice the wait before each time, and at
/// least every 6 hours; one that never fails isn't listed again while its
/// listing stands (#2217).
#[tokio::test]
async fn a_failing_listing_waits_5_minutes_then_twice_as_long_each_time_up_to_6_hours() {
    let due = due().await;
    due.engine.fails(photos(), true);
    let start = due.clock.now();
    let mut listed_at = Vec::new();
    for _ in 0..(24 * 60) {
        let before = due.engine.listings(&photos());
        due.listings.list().await;
        if due.engine.listings(&photos()) > before {
            listed_at.push(due.clock.now().duration_since(start).as_mins());
        }
        due.clock.advance(SignedDuration::from_mins(1));
    }
    assert_eq!(
        listed_at,
        [0, 5, 15, 35, 75, 155, 315, 635, 995, 1355],
        "minutes after the first failure"
    );
    assert_eq!(due.engine.listings(&music()), 1);
}

/// A listing that succeeds ends the streak, so the next failure waits 5
/// minutes again, not the long wait the streak had reached (#2217).
#[tokio::test]
async fn a_listing_that_succeeds_resets_the_wait_after_a_failure() {
    let due = due().await;
    due.engine.fails(photos(), true);
    for _ in 0..6 {
        due.listings.list().await;
        due.clock.advance(domain::maintenance::LISTING_RETRY_MOST);
    }
    assert_eq!(due.engine.listings(&photos()), 6);
    // The Snapshots page's listing succeeds; it was made long ago on its
    // own clock, so it no longer stands.
    run_noted(
        &due.seen,
        Job::Ls(access()),
        vec![
            started(Some(photos())),
            EngineEvent::Succeeded(EngineResult::Snapshots(vec![])),
        ],
    )
    .await;
    due.listings.list().await;
    assert_eq!(due.engine.listings(&photos()), 7);
    due.clock
        .advance(domain::maintenance::LISTING_RETRY_FIRST - NANOSECOND);
    due.listings.list().await;
    assert_eq!(due.engine.listings(&photos()), 7);
    due.clock.advance(NANOSECOND);
    due.listings.list().await;
    assert_eq!(due.engine.listings(&photos()), 8);
}

/// A clock set back counts as time passed: a repository whose listing
/// failed is listed again once the clock has moved the wait either way,
/// never held back for good (#2217).
#[tokio::test]
async fn a_clock_set_back_counts_as_time_passed_for_a_failed_listing() {
    let due = due().await;
    due.engine.fails(photos(), true);
    due.listings.list().await;
    due.clock.set_back(SignedDuration::from_mins(4));
    due.listings.list().await;
    assert_eq!(due.listed(), [1, 1, 0, 0]);
    due.clock.set_back(SignedDuration::from_mins(1));
    due.listings.list().await;
    assert_eq!(due.listed(), [2, 1, 0, 0]);
}

/// A repository whose listing failed is listed again at the next call,
/// whatever its wait, once the person changes its entry in the
/// configuration: where its password is (another keyring entry, file or
/// variable), the password written there, or where the repository is. An
/// entry saved again unchanged changes nothing, and the machine waits on.
/// Until a listing succeeds, it is reported as holding another agent's
/// snapshots (#2217, I1).
#[tokio::test]
async fn i1_a_failed_listing_is_tried_again_at_once_once_its_entry_changes() {
    use domain::secrets::{FileRead, KeyringEntry};

    let edits: [fn(&mut RepositoryConfig); 5] = [
        |entry| {
            entry.settings.password =
                SecretRef::Keyring(KeyringEntry::parse("ladderback/photos-new").unwrap());
        },
        |entry| {
            entry.settings.password = SecretRef::File {
                path: "/etc/ladderback/photos-password".to_owned(),
                read: FileRead::FirstLine,
            };
        },
        |entry| entry.settings.password = SecretRef::Env("PHOTOS_PASSWORD".to_owned()),
        |entry| {
            entry.settings.password = SecretRef::Inline(SecretValue::new("corrected-password"));
        },
        |entry| entry.settings.repository = "/mnt/photos".to_owned(),
    ];
    for (index, edit) in edits.into_iter().enumerate() {
        let due = due().await;
        due.engine.fails(photos(), true);
        for _ in 0..8 {
            due.listings.list().await;
            due.clock.advance(domain::maintenance::LISTING_RETRY_MOST);
        }
        due.listings.list().await;
        assert_eq!(due.engine.listings(&photos()), 9, "edit {index}");
        // Saved again unchanged, the entry waits on.
        due.config.save(&due_config(|_| {})).await.unwrap();
        due.listings.list().await;
        assert_eq!(due.engine.listings(&photos()), 9, "edit {index}");
        due.config.save(&due_config(edit)).await.unwrap();
        due.listings.list().await;
        assert_eq!(due.engine.listings(&photos()), 10, "edit {index}");
        assert!(due.holds(photos()), "edit {index}");
        // The edited entry, saved again unchanged, waits on too.
        due.config.save(&due_config(edit)).await.unwrap();
        due.listings.list().await;
        assert_eq!(due.engine.listings(&photos()), 10, "edit {index}");
        assert!(due.holds(photos()), "edit {index}");
    }
}

/// Since when each repository's listing has failed is kept from its first
/// failure through the ones after it, and dropped once a listing succeeds;
/// a later failure starts a new streak (decision 210).
#[tokio::test]
async fn a_failing_listing_is_dated_from_the_first_failure_of_its_streak() {
    use std::collections::BTreeMap;

    let due = due().await;
    assert_eq!(due.listings.failing_since(), BTreeMap::new());
    due.engine.fails(photos(), true);
    due.listings.list().await;
    let first = due.clock.now();
    due.clock.advance(days(1));
    due.listings.list().await;
    assert_eq!(
        due.listings.failing_since(),
        BTreeMap::from([(photos(), first)])
    );
    due.engine.fails(photos(), false);
    due.clock.advance(days(1));
    due.listings.list().await;
    assert_eq!(due.listings.failing_since(), BTreeMap::new());
    due.engine.fails(photos(), true);
    due.clock.advance(days(2));
    due.listings.list().await;
    assert_eq!(
        due.listings.failing_since(),
        BTreeMap::from([(photos(), due.clock.now())])
    );
}

/// A listing that succeeds anywhere the daemon lists, as the Snapshots
/// page's does, ends the streak a failed listing before a sync started:
/// the standing no longer says listing fails (decision 210).
#[tokio::test]
async fn a_listing_that_succeeds_on_the_snapshots_page_ends_a_failing_streak() {
    use std::collections::BTreeMap;

    let due = due().await;
    due.engine.fails(photos(), true);
    due.listings.list().await;
    assert_eq!(
        due.listings.failing_since(),
        BTreeMap::from([(photos(), due.clock.now())])
    );
    run_noted(
        &due.seen,
        Job::Ls(access()),
        vec![
            started(Some(photos())),
            EngineEvent::Succeeded(EngineResult::Snapshots(vec![])),
        ],
    )
    .await;
    assert_eq!(due.listings.failing_since(), BTreeMap::new());
}

/// No repository is listed while a maintenance of it runs here; the others
/// are (decision 156).
#[tokio::test]
async fn no_repository_is_listed_while_a_maintenance_of_it_runs_here() {
    use domain::execution::{Operation, OperationKind, Target, Trigger};

    let due = due().await;
    let target = Target {
        plan: None,
        repository: Some(photos()),
    };
    let id = OperationId::from_uuid(Uuid::from_u128(0x0619));
    let mut prune = Operation::queue(id, OperationKind::Prune, Trigger::Manual, target, now());
    prune.start(now()).unwrap();
    assert_eq!(due.operations.try_start(&prune).await, Ok(Start::Started));
    due.listings.list().await;
    assert_eq!(due.listed(), [0, 1, 0, 0]);
    assert!(due.holds(photos()));
}

/// A backup takes a long budget only where no listing showed another
/// agent's recent snapshots, a stale listing included: a second owner may
/// prune with a `keep-delete` this machine doesn't know (I3, #2185).
#[test]
fn i3_a_listing_of_another_agents_recent_snapshots_shows_a_second_owner_however_old() {
    let seen = OthersSnapshots::default();
    assert!(
        !seen.shows_others(&photos(), &machine(), now()),
        "never listed"
    );
    seen.listed(
        photos(),
        machine(),
        now(),
        &[made_by(&another_machine(), now() - days(29))],
    );
    seen.listed(music(), machine(), now(), &[made_by(&machine(), now())]);
    seen.listed(
        videos(),
        another_machine(),
        now(),
        &[made_by(&machine(), now())],
    );
    assert!(seen.shows_others(&photos(), &machine(), now()));
    assert!(seen.shows_others(&photos(), &machine(), now() + days(1)));
    assert!(!seen.shows_others(&photos(), &machine(), now() + days(1) + NANOSECOND));
    assert!(!seen.shows_others(&music(), &machine(), now()));
    assert!(
        !seen.shows_others(&videos(), &machine(), now()),
        "judged for another machine ID"
    );
}

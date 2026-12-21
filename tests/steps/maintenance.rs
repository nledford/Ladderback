//! Steps for `features/maintenance/api.feature`: the real `ladderback serve`
//! process, asked what the Snapshots page asks it: a repository's history
//! grouped by owner, and a preview of each maintenance run before it starts.
//! The repositories are made and inspected with `rustic_core` itself, never
//! through Ladderback, so the checks don't trust the code under test. Its
//! status summary steps serve `features/automation/plan_state_on_the_wire.feature`
//! too: a plan's state as the daemon says it, its repository moved aside to
//! fail a backup.
//!
//! The daemon owns the plan the serving step names; history the test makes
//! in process (`the plan has been backed up`) carries the test's own agent
//! tag, which the daemon doesn't own, so it is orphaned from the daemon's
//! view. The daemon reads its configuration on every request, so a step may
//! rewrite it between requests.

use std::assert_matches;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use api::{
    MaintenancePreviewDto, OperationDetailDto, OperationResultDto, SnapshotDto, SnapshotGroupsDto,
    WarningCode,
};
use cucumber::{given, then, when};

use super::events_steps::{Events, save_daemon_config};
use super::forget_steps::{snapshots_of, with_repository};
use super::operations_steps::{exchange_at, finished_backups, wait_ended};
use super::repositories_steps::api_post;
use super::{Agent, blocking};

/// The alias the serving step gives the scenario's repository.
const ALIAS: &str = "demo";

/// What the maintenance scenarios keep between steps.
#[derive(Default)]
pub struct MaintenanceE2e {
    /// How many times the plan's folder has been changed: each change is
    /// unique, so each backup is a snapshot of its own contents.
    changes: usize,
    /// The preview a start named the selection of.
    previewed: Option<MaintenancePreviewDto>,
    /// Every snapshot ID the repository held when the start was sent.
    before: Vec<String>,
    /// The operation a start was accepted as.
    started: Option<String>,
    /// The names of the files under the repository's `index` and `data`
    /// folders, as noted.
    noted: Option<BTreeSet<String>>,
    /// The pack a step lost from storage or resized: its path and its
    /// contents as they were.
    pack_aside: Option<(PathBuf, Vec<u8>)>,
}

/// Asks the daemon, remembering the answer as the last one. The wait is on a
/// blocking thread: see [`blocking`].
async fn api_get(agent: &mut Agent, path: &str) {
    let addr = agent.events.addr();
    let path = path.to_owned();
    let answer = blocking(move || exchange_at(addr, "GET", &path, "")).await;
    agent.repositories.api_last = Some(answer);
}

/// The body of the last answer, which must be a 200.
fn ok_body(agent: &Agent, what: &str) -> String {
    let (status, body) = agent
        .repositories
        .api_last
        .clone()
        .expect("the owner has asked for something");
    assert_eq!(status, 200, "{what} was not answered: {body}");
    body
}

fn groups_answer(agent: &Agent) -> SnapshotGroupsDto {
    let body = ok_body(agent, "the groups");
    serde_json::from_str(&body)
        .unwrap_or_else(|error| panic!("the groups are the documented JSON: {error}: {body}"))
}

fn preview_answer(agent: &Agent) -> MaintenancePreviewDto {
    let body = ok_body(agent, "the preview");
    serde_json::from_str(&body)
        .unwrap_or_else(|error| panic!("the preview is the documented JSON: {error}: {body}"))
}

fn ids(list: &[SnapshotDto]) -> Vec<String> {
    list.iter().map(|snapshot| snapshot.id.clone()).collect()
}

/// The tag text a snapshot of the test's own agent carries after
/// `ladderback-machine:`.
fn test_agent_text(agent: &Agent) -> String {
    agent.agent_id.as_uuid().hyphenated().to_string()
}

/// Every snapshot ID the repository holds, newest first, read with rustic
/// itself.
async fn repository_ids_newest_first(agent: &Agent) -> Vec<String> {
    snapshots_of(agent)
        .await
        .into_iter()
        .rev()
        .map(|(id, _, _)| id.as_str().to_owned())
        .collect()
}

/// Is `selection` what a preview names: 16 lower-case hex digits.
fn is_selection_token(selection: &str) -> bool {
    selection.len() == 16
        && selection
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// The selection a forget or an adoption preview named.
fn selection_of(preview: &MaintenancePreviewDto) -> String {
    match preview {
        MaintenancePreviewDto::Forget { selection, .. }
        | MaintenancePreviewDto::Adopt { selection, .. } => selection.clone(),
        other => panic!("only a forget or an adoption preview names a selection: {other:?}"),
    }
}

/// Changes every file of the plan's folder to contents it never had.
fn change_source(agent: &mut Agent) {
    agent.maintenance.changes += 1;
    let n = agent.maintenance.changes;
    let source = agent.backup.source.clone().expect("a plan source");
    for entry in std::fs::read_dir(&source).expect("the source folder") {
        let path = entry.expect("a file").path();
        std::fs::write(&path, format!("changed {n} of {}\n", path.display()))
            .expect("the file changes");
    }
}

/// The names of the files under `folder`, below `prefix`.
fn walk(folder: &Path, prefix: &str, names: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("a repository entry").path();
        let name = format!(
            "{prefix}/{}",
            path.file_name().expect("a name").to_string_lossy()
        );
        if path.is_dir() {
            walk(&path, &name, names);
        } else {
            names.insert(name);
        }
    }
}

/// The names of the files under the repository's `index` and `data` folders.
fn repository_files(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for folder in ["index", "data"] {
        walk(&root.join(folder), folder, &mut names);
    }
    names
}

/// Posts a run to the daemon's start route, remembering the operation when it
/// was accepted.
async fn start_run(agent: &mut Agent, body: &str) {
    api_post(
        agent,
        &format!("/api/v1/repositories/{ALIAS}/maintenance"),
        body,
    )
    .await;
    let (status, answer) = agent
        .repositories
        .api_last
        .clone()
        .expect("the start was answered");
    agent.maintenance.started = (status == 202)
        .then(|| serde_json::from_str::<serde_json::Value>(&answer).ok())
        .flatten()
        .and_then(|json| {
            json.get("operation")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
}

/// The status of the daemon's operation `id`.
async fn operation_status(agent: &Agent, id: &str) -> String {
    let addr = agent.events.addr();
    let path = format!("/api/v1/operations/{id}");
    let (status, body) = blocking(move || exchange_at(addr, "GET", &path, "")).await;
    assert_eq!(status, 200, "the operation is known: {body}");
    serde_json::from_str::<serde_json::Value>(&body)
        .unwrap_or_else(|error| panic!("the operation is JSON: {error}: {body}"))["operation"]
        ["status"]
        .as_str()
        .expect("the operation has a status")
        .to_owned()
}

/// The daemon's operation `id`, as its detail route answers.
async fn operation_detail(agent: &Agent, id: &str) -> OperationDetailDto {
    let addr = agent.events.addr();
    let path = format!("/api/v1/operations/{id}");
    let (status, body) = blocking(move || exchange_at(addr, "GET", &path, "")).await;
    assert_eq!(status, 200, "the operation is known: {body}");
    serde_json::from_str(&body)
        .unwrap_or_else(|error| panic!("the operation is the documented JSON: {error}: {body}"))
}

/// The operation the last start was accepted as.
pub(crate) fn started(agent: &Agent) -> String {
    agent
        .maintenance
        .started
        .clone()
        .expect("the start named its operation")
}

#[given(expr = "the daemon holds {int} snapshot(s) of the plan {string}")]
async fn daemon_holds(agent: &mut Agent, count: usize, plan: String) {
    // The folder changes before each backup, so no two snapshots share
    // contents.
    for _ in 0..count {
        change_source(agent);
        finished_backups(agent, 1, plan.clone()).await;
    }
}

/// The repository gets the history a checked-in declaration states
/// (`tests/fixtures/history/<name>.toml`), built by the history fixture
/// builder as the running daemon's own backups, with no daemon run in
/// between; the scenario names what it holds, and the step checks that the
/// declaration says so. The daemon's agent ID is the one in its own data
/// folder, which differs from the scenario's: a snapshot tagged with any
/// other is another owner's, and no plan of the daemon's holds it.
#[given(
    expr = "the repository holds the declared history {string}: {int} snapshot(s) of the plan {string}"
)]
async fn repository_holds_declared(agent: &mut Agent, name: String, count: usize, plan: String) {
    let daemons = platform::agent_id::load(&Events::data_dir(agent))
        .expect("the daemon's agent ID reads")
        .expect("the daemon has started and chosen its agent ID");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/history")
        .join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let history: engine::history_fixture::History =
        toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let target = engine::history_fixture::Target {
        repository: agent.backup.repository.clone().expect("a repository"),
        start: engine::history_fixture::Start::Existing,
        password: super::backup_steps::PASSWORD.to_owned(),
        sources: agent.scratch().join("history"),
        agent: daemons,
    };
    let built = blocking(move || engine::history_fixture::build(&history, &target))
        .await
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let saved: Vec<&str> = built
        .iter()
        .filter(|snapshot| snapshot.id.is_some())
        .map(|snapshot| snapshot.plan.as_str())
        .collect();
    assert_eq!(
        saved,
        vec![plan.as_str(); count],
        "the plans of the snapshots {name} declares"
    );
}

#[given(expr = "the daemon's plan keeps the last {int} snapshot(s)")]
async fn plan_keeps_last(agent: &mut Agent, keep: i64) {
    save_daemon_config(agent, Some(keep)).await;
}

#[given("the daemon's plan keeps nothing")]
async fn plan_keeps_nothing(agent: &mut Agent) {
    save_daemon_config(agent, Some(0)).await;
}

#[given(expr = "the daemon has forgotten all but the last {int} snapshot(s)")]
async fn daemon_forgot(agent: &mut Agent, keep: i64) {
    save_daemon_config(agent, Some(keep)).await;
    start_run(agent, r#"{"kind":"forget"}"#).await;
    let id = agent
        .maintenance
        .started
        .clone()
        .expect("the daemon accepted the forget");
    wait_ended(agent, &id).await;
    assert_eq!(operation_status(agent, &id).await, "succeeded");
}

/// The repository's data was written longer ago than any backup can run, so
/// a prune may mark it (#2186). rustic stamps a pack with the clock as it
/// writes it and offers no way to write another time, so the index files go
/// and `repair index` lists every pack again with no time, which a prune
/// takes as old enough.
#[given("the repository's data was written longer ago than any backup can run")]
async fn data_older_than_any_backup(agent: &mut Agent) {
    let root = agent.backup.repository.clone().expect("a repository");
    blocking(move || {
        for file in std::fs::read_dir(root.join("index")).expect("the index folder") {
            std::fs::remove_file(file.expect("an index file").path()).expect("the index file goes");
        }
    })
    .await;
    with_repository(agent, |repository| {
        repository
            .repair_index(&rustic_core::RepairIndexOptions::default(), false)
            .expect("rustic lists every pack again");
    })
    .await;
}

/// A backup killed before it saved its index has written packs that no index
/// lists. A copy of a pack of the repository, under an ID of its own, is one;
/// the `n`th is named by the hex digit `n` repeated.
#[given(
    expr = "a backup killed before it saved its index left {int} packs in the repository that no index lists"
)]
async fn killed_backup_left_packs(agent: &mut Agent, count: u8) {
    let root = agent.backup.repository.clone().expect("a repository");
    blocking(move || {
        let mut names = BTreeSet::new();
        walk(&root.join("data"), "data", &mut names);
        let pack = names.first().expect("the repository holds a pack to copy");
        for n in 1..=count {
            let id = format!("{n:x}").repeat(64);
            let folder = root.join("data").join(id.get(..2).expect("a pack name"));
            std::fs::create_dir_all(&folder).expect("the pack's folder");
            std::fs::copy(root.join(pack), folder.join(&id)).expect("the pack is copied");
        }
    })
    .await;
}

/// A worker killed between writing an index file and renaming it leaves a
/// temporary file named after it; this one was written two days ago, past
/// the day after which an opened repository's leftovers are removed (#2345).
#[given("the repository's index folder holds a temporary file written two days ago")]
async fn stale_temporary_index(agent: &mut Agent) {
    let root = agent.backup.repository.clone().expect("a repository");
    blocking(move || {
        let path = root.join("index").join(format!("{}-tmp-", "cd".repeat(32)));
        std::fs::write(&path, "x").expect("the temporary file");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| {
                file.set_modified(
                    std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 60 * 60),
                )
            })
            .expect("the file's time is set");
    })
    .await;
}

#[given("the names of the files in the repository's index and data folders are noted")]
async fn notes_files(agent: &mut Agent) {
    let root = agent.backup.repository.clone().expect("a repository");
    agent.maintenance.noted = Some(blocking(move || repository_files(&root)).await);
}

#[when("the owner asks for the repository's groups")]
async fn asks_for_groups(agent: &mut Agent) {
    api_get(agent, &format!("/api/v1/repositories/{ALIAS}/groups")).await;
}

#[then(expr = "the answer warns of snapshots from the other host {string}")]
fn answer_warns_of_other_host(agent: &mut Agent, host: String) {
    let (status, json) = super::repositories_steps::api_answer(agent);
    assert_eq!(status, 200, "the answer: {json}");
    assert_eq!(
        json["warnings"],
        serde_json::json!([{
            "code": "maintenance-other-hosts",
            "args": {
                "count": {"type": "count", "value": 1},
                "hosts": {"type": "text", "value": host},
            },
        }]),
        "the answer: {json}"
    );
}

#[when(expr = "the owner asks for the groups of the repository {string}")]
async fn asks_for_groups_of(agent: &mut Agent, alias: String) {
    api_get(agent, &format!("/api/v1/repositories/{alias}/groups")).await;
}

async fn preview(agent: &mut Agent, alias: &str, body: &str) {
    api_post(
        agent,
        &format!("/api/v1/repositories/{alias}/maintenance/preview"),
        body,
    )
    .await;
}

#[when("the owner previews forgetting")]
async fn previews_forgetting(agent: &mut Agent) {
    preview(agent, ALIAS, r#"{"kind":"forget"}"#).await;
}

#[when("the owner previews pruning")]
async fn previews_pruning(agent: &mut Agent) {
    preview(agent, ALIAS, r#"{"kind":"prune"}"#).await;
}

#[when("the owner previews a check")]
async fn previews_a_check(agent: &mut Agent) {
    preview(agent, ALIAS, r#"{"kind":"check"}"#).await;
}

#[when(expr = "the owner previews adopting orphaned history into the plan {string}")]
async fn previews_adopting_orphaned(agent: &mut Agent, into: String) {
    let from_plan = agent.backup.plan.clone().expect("a plan");
    let body = serde_json::json!({
        "kind": "adopt",
        "into": into,
        "from": {
            "from": "orphaned",
            "machine": test_agent_text(agent),
            "plan": from_plan.as_str(),
        },
    })
    .to_string();
    preview(agent, ALIAS, &body).await;
}

#[when(expr = "the owner previews adopting unmanaged history into the plan {string}")]
async fn previews_adopting_unmanaged(agent: &mut Agent, into: String) {
    let body = serde_json::json!({
        "kind": "adopt",
        "into": into,
        "from": {"from": "unmanaged"},
    })
    .to_string();
    preview(agent, ALIAS, &body).await;
}

#[when(
    regex = r#"^the owner previews maintenance of the repository "([^"]+)" with the request (.+)$"#
)]
async fn previews_raw(agent: &mut Agent, alias: String, body: String) {
    preview(agent, &alias, &body).await;
}

#[when(
    regex = r#"^the owner starts maintenance of the repository "([^"]+)" with the request (.+)$"#
)]
async fn starts_raw(agent: &mut Agent, alias: String, body: String) {
    api_post(
        agent,
        &format!("/api/v1/repositories/{alias}/maintenance"),
        &body,
    )
    .await;
}

#[when("the owner checks the repository and the check ends")]
async fn checks_until_the_end(agent: &mut Agent) {
    start_run(agent, r#"{"kind":"check"}"#).await;
    wait_ended(agent, &started(agent)).await;
}

#[when(expr = "the daemon makes another snapshot of the plan {string}")]
async fn daemon_makes_another(agent: &mut Agent, plan: String) {
    change_source(agent);
    finished_backups(agent, 1, plan).await;
}

#[when("the owner confirms the forget with the preview's selection")]
async fn confirms_the_forget(agent: &mut Agent) {
    let preview = preview_answer(agent);
    let selection = selection_of(&preview);
    agent.maintenance.previewed = Some(preview);
    agent.maintenance.before = repository_ids_newest_first(agent).await;
    let body = serde_json::json!({"kind": "forget", "selection": selection}).to_string();
    start_run(agent, &body).await;
}

#[then(expr = "the groups list the plan {string} with {int} snapshot(s) newest first")]
async fn groups_list_plan(agent: &mut Agent, plan: String, count: u64) {
    let groups = groups_answer(agent);
    let group = groups
        .plans
        .iter()
        .find(|group| group.plan == plan)
        .unwrap_or_else(|| panic!("the plan {plan} is listed: {groups:?}"));
    assert_eq!(group.count, count, "how many snapshots the plan owns");
    assert_eq!(
        ids(&group.snapshots),
        repository_ids_newest_first(agent).await,
        "the plan's snapshots, newest first"
    );
}

#[then(expr = "the groups list the plan {string} with no snapshots")]
fn groups_list_plan_empty(agent: &mut Agent, plan: String) {
    let groups = groups_answer(agent);
    let group = groups
        .plans
        .iter()
        .find(|group| group.plan == plan)
        .unwrap_or_else(|| panic!("the plan {plan} is listed: {groups:?}"));
    assert_eq!(group.count, 0);
    assert!(group.snapshots.is_empty(), "{group:?}");
}

#[then("the groups name no orphaned and no unmanaged history")]
fn groups_name_no_other_history(agent: &mut Agent) {
    let groups = groups_answer(agent);
    assert!(groups.orphaned.is_empty(), "{:?}", groups.orphaned);
    assert!(groups.unmanaged.is_empty(), "{:?}", groups.unmanaged);
}

#[then(
    expr = "the groups name one orphaned group of {int} snapshot(s), from the agent that made them and the plan {string}, adoptable into the plan {string}"
)]
fn groups_name_orphaned(agent: &mut Agent, count: u64, plan: String, into: String) {
    let groups = groups_answer(agent);
    let [group] = groups.orphaned.as_slice() else {
        panic!("one orphaned group: {:?}", groups.orphaned);
    };
    assert_eq!(
        group.machine.as_deref(),
        Some(test_agent_text(agent).as_str())
    );
    assert_eq!(group.plan.as_deref(), Some(plan.as_str()));
    assert_eq!(group.count, count);
    assert_eq!(group.snapshots.len() as u64, count);
    assert_eq!(group.adopt_into, vec![into]);
}

#[then(
    expr = "the groups name one unmanaged group of {int} snapshot(s), adoptable into the plan {string}"
)]
fn groups_name_unmanaged(agent: &mut Agent, count: u64, into: String) {
    let groups = groups_answer(agent);
    let [group] = groups.unmanaged.as_slice() else {
        panic!("one unmanaged group: {:?}", groups.unmanaged);
    };
    assert_eq!(group.count, count);
    assert_eq!(group.snapshots.len() as u64, count);
    assert_eq!(group.adopt_into, vec![into]);
}

#[then(
    expr = "the forget preview names {int} of the {int} snapshots of the plan {string} for removal, the oldest ones"
)]
async fn forget_preview_names(agent: &mut Agent, remove: u64, total: u64, plan: String) {
    let MaintenancePreviewDto::Forget { plans, .. } = preview_answer(agent) else {
        panic!("the preview is a forget preview");
    };
    let group = plans
        .iter()
        .find(|group| group.plan == plan)
        .unwrap_or_else(|| panic!("the plan {plan} is previewed: {plans:?}"));
    assert_eq!(group.total, total, "how many snapshots the plan owns");
    assert_eq!(group.remove, remove, "how many its policy lets go");
    let keeps = usize::try_from(total - remove).expect("a small count");
    let oldest: Vec<String> = repository_ids_newest_first(agent)
        .await
        .into_iter()
        .skip(keeps)
        .collect();
    assert_eq!(
        ids(&group.listed),
        oldest,
        "the snapshots going, newest first"
    );
}

#[then("the preview names a selection of 16 lower-case hex digits")]
fn preview_names_a_selection(agent: &mut Agent) {
    let selection = selection_of(&preview_answer(agent));
    assert!(is_selection_token(&selection), "the selection: {selection}");
}

#[then(
    expr = "the forget preview leaves alone {int} orphaned group(s) of {int} snapshot(s) and {int} unmanaged group(s) of {int} snapshot(s)"
)]
fn forget_preview_leaves_alone(
    agent: &mut Agent,
    orphaned_groups: u64,
    orphaned_snapshots: u64,
    unmanaged_groups: u64,
    unmanaged_snapshots: u64,
) {
    let MaintenancePreviewDto::Forget { left_alone, .. } = preview_answer(agent) else {
        panic!("the preview is a forget preview");
    };
    assert_eq!(left_alone.orphaned.groups, orphaned_groups);
    assert_eq!(left_alone.orphaned.snapshots, orphaned_snapshots);
    assert_eq!(left_alone.unmanaged.groups, unmanaged_groups);
    assert_eq!(left_alone.unmanaged.snapshots, unmanaged_snapshots);
}

#[then(expr = "the adoption preview names {int} snapshot(s) to rewrite into the plan {string}")]
async fn adoption_preview_names(agent: &mut Agent, count: u64, into: String) {
    let MaintenancePreviewDto::Adopt {
        into: named,
        count: rewritten,
        listed,
        ..
    } = preview_answer(agent)
    else {
        panic!("the preview is an adoption preview");
    };
    assert_eq!(named, into);
    assert_eq!(rewritten, count);
    assert_eq!(
        ids(&listed),
        repository_ids_newest_first(agent).await,
        "the snapshots it would rewrite, newest first"
    );
}

#[then("every snapshot in the repository still carries the tag of the agent that made it")]
async fn snapshots_keep_their_agent_tag(agent: &mut Agent) {
    let tag = format!("ladderback-machine:{}", test_agent_text(agent));
    let snapshots = snapshots_of(agent).await;
    assert!(!snapshots.is_empty(), "the repository holds history");
    for (id, _, tags) in snapshots {
        assert!(
            tags.contains(&tag),
            "{} lost its agent tag: {tags:?}",
            id.as_str()
        );
    }
}

#[then(expr = "the prune preview marks at least {int} pack(s)")]
fn prune_preview_marks(agent: &mut Agent, least: u64) {
    let MaintenancePreviewDto::Prune { packs_marked, .. } = preview_answer(agent) else {
        panic!("the preview is a prune preview");
    };
    assert!(
        packs_marked >= least,
        "the prune would mark {packs_marked} packs"
    );
}

#[then(expr = "the prune preview waits {int} hours before anything marked is deleted")]
fn prune_preview_waits(agent: &mut Agent, hours: u64) {
    let MaintenancePreviewDto::Prune {
        keep_delete_hours, ..
    } = preview_answer(agent)
    else {
        panic!("the preview is a prune preview");
    };
    assert_eq!(keep_delete_hours, hours);
}

#[then("the repository's index and data files are as they were noted")]
async fn files_are_as_noted(agent: &mut Agent) {
    let noted = agent
        .maintenance
        .noted
        .clone()
        .expect("the files were noted");
    let root = agent.backup.repository.clone().expect("a repository");
    let now = blocking(move || repository_files(&root)).await;
    assert_eq!(now, noted, "the repository's files changed");
}

#[then("the check preview reads the repository's structure only")]
fn check_preview_reads_structure_only(agent: &mut Agent) {
    let MaintenancePreviewDto::Check { read_data } = preview_answer(agent) else {
        panic!("the preview is a check preview");
    };
    assert!(!read_data, "a check preview reads no pack data");
}

#[then(
    expr = "the check ended as succeeded with warnings, counting {int} warning(s) and no errors"
)]
async fn check_ended_with_warnings(agent: &mut Agent, warnings: u64) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert_eq!(detail.operation.status, "succeeded-with-warnings");
    assert_matches!(
        detail.operation.result,
        Some(OperationResultDto::Check { errors: 0, warnings: counted, .. }) if counted == warnings,
        "the check's result: {:?}",
        detail.operation.result
    );
}

#[then("the check succeeded, finding nothing")]
async fn check_found_nothing(agent: &mut Agent) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert_eq!(
        detail.operation.status, "succeeded",
        "{:?}",
        detail.warnings
    );
    assert_matches!(
        detail.operation.result,
        Some(OperationResultDto::Check {
            errors: 0,
            warnings: 0,
            ..
        }),
        "the check's result: {:?}",
        detail.operation.result
    );
}

/// The worker folds the packs no index lists into one note, counting them
/// (#2180).
#[then(expr = "the check's one warning counts {int} packs no index lists")]
async fn check_counts_unindexed_packs(agent: &mut Agent, count: u64) {
    let detail = operation_detail(agent, &started(agent)).await;
    let [warning] = detail.warnings.as_slice() else {
        panic!("the check's warnings: {:?}", detail.warnings);
    };
    assert_eq!(warning.code, WarningCode::CheckPacksUnindexed);
    assert_eq!(warning.during, "check");
    assert_eq!(
        api::PackFinding::parse(warning.code, &warning.detail),
        Some(api::PackFinding::Unindexed { count })
    );
}

/// No finding sends the person to another program, or to a command that
/// repairs or prunes the repository from outside Ladderback (I5).
#[then("no warning of the check names another program or a repair command")]
async fn check_names_no_command(agent: &mut Agent) {
    let detail = operation_detail(agent, &started(agent)).await;
    for warning in &detail.warnings {
        let words = warning.detail.to_lowercase();
        for named in ["rustic", "restic", "repair index", "run prune", "to repair"] {
            assert!(!words.contains(named), "{named} named: {warning:?}");
        }
    }
}

#[then("the operation log holds no maintenance operation")]
async fn log_holds_no_maintenance(agent: &mut Agent) {
    api_get(agent, "/api/v1/operations?limit=50").await;
    let body = ok_body(agent, "the operation log");
    let page: api::OperationsPageDto = serde_json::from_str(&body)
        .unwrap_or_else(|error| panic!("the log is the documented JSON: {error}: {body}"));
    let kinds: Vec<String> = page
        .operations
        .iter()
        .map(|operation| operation.kind.clone())
        .filter(|kind| kind != "backup")
        .collect();
    assert!(kinds.is_empty(), "the log holds {kinds:?}");
}

#[then("the confirmed forget runs to a success")]
async fn confirmed_forget_succeeds(agent: &mut Agent) {
    let (status, body) = agent
        .repositories
        .api_last
        .clone()
        .expect("the start was answered");
    assert_eq!(status, 202, "the start was accepted: {body}");
    let id = agent
        .maintenance
        .started
        .clone()
        .expect("the start named its operation");
    wait_ended(agent, &id).await;
    assert_eq!(operation_status(agent, &id).await, "succeeded");
}

#[then("the forget removed exactly the snapshots the preview listed and kept the newest")]
async fn forget_removed_what_was_listed(agent: &mut Agent) {
    let Some(MaintenancePreviewDto::Forget { plans, .. }) = agent.maintenance.previewed.clone()
    else {
        panic!("a forget preview was confirmed");
    };
    let listed: BTreeSet<String> = plans.iter().flat_map(|plan| ids(&plan.listed)).collect();
    let before = agent.maintenance.before.clone();
    let after: BTreeSet<String> = repository_ids_newest_first(agent)
        .await
        .into_iter()
        .collect();
    let removed: BTreeSet<String> = before
        .iter()
        .filter(|id| !after.contains(*id))
        .cloned()
        .collect();
    assert_eq!(removed, listed, "the removed snapshots are the listed ones");
    let newest = before.first().expect("the repository held snapshots");
    assert!(after.contains(newest), "the newest snapshot remains");
}

/// The names of the files directly in the repository's folder `folder`.
fn files_in(root: &Path, folder: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    walk(&root.join(folder), folder, &mut names);
    names
}

/// Removes the repository's files `names`, as [`walk`] names them.
fn remove_files(root: &Path, names: &BTreeSet<String>) {
    for name in names {
        std::fs::remove_file(root.join(name)).expect("the file is removed");
    }
}

/// The plan's folder holds a folder `x` with a file, and a file `c.bin`, and
/// nothing else, each of its own contents.
fn source_with_a_folder(agent: &mut Agent) {
    let source = agent.backup.source.clone().expect("a plan source");
    for entry in std::fs::read_dir(&source).expect("the source folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            std::fs::remove_dir_all(&path).expect("the folder is removed");
        } else {
            std::fs::remove_file(&path).expect("the file is removed");
        }
    }
    std::fs::create_dir(source.join("x")).expect("the folder x");
    std::fs::write(source.join("x").join("a.bin"), "the data of x/a.bin\n").expect("x/a.bin");
    std::fs::write(source.join("c.bin"), "the data of c.bin\n").expect("c.bin");
}

/// The newest snapshot uses the folder `x`'s tree and `c.bin`'s data, both
/// saved by the first backup; the first backup's index file and its
/// snapshot are gone, so no index file lists either (#2165).
#[given(
    "a repository whose index lost a folder's tree and a file's data that its newest snapshot uses"
)]
async fn index_lost_a_tree_and_data(agent: &mut Agent) {
    source_with_a_folder(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let first = blocking({
        let root = root.clone();
        move || (files_in(&root, "index"), files_in(&root, "snapshots"))
    })
    .await;
    let source = agent.backup.source.clone().expect("a plan source");
    std::fs::write(source.join("b.bin"), "the data of b.bin\n").expect("b.bin");
    finished_backups(agent, 1, "home".to_owned()).await;
    blocking(move || {
        remove_files(&root, &first.0);
        remove_files(&root, &first.1);
    })
    .await;
}

/// The oldest snapshot's root tree is listed only in the index file its
/// backup wrote, which is gone; the newest snapshot shares none of its data.
#[given("a repository whose index lost the root tree of its oldest snapshot")]
async fn index_lost_a_root_tree(agent: &mut Agent) {
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let first = blocking({
        let root = root.clone();
        move || files_in(&root, "index")
    })
    .await;
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    blocking(move || remove_files(&root, &first)).await;
}

/// The I3 race (background.md): a prune marks the packs only the newest
/// snapshot uses, as it does when that snapshot was saved after the prune
/// read the repository's snapshots. The snapshot's file is put back after
/// the prune, so it uses data that only marked packs hold. The prune is
/// rustic's, without `keep-pack`, standing for one that ran once those packs
/// were older than any backup's budget: the daemon's leaves packs that young
/// alone (#2186).
#[given("a backup that read the index before a prune marked a pack, and saved its snapshot after")]
async fn snapshot_saved_after_a_prune_marked_its_packs(agent: &mut Agent) {
    let path_and_file = snapshot_set_aside(agent).await;
    with_repository(agent, |repository| {
        let options = rustic_core::PruneOptions::default()
            .instant_delete(false)
            .early_delete_index(false);
        let plan = repository.prune_plan(&options).expect("the prune plans");
        repository
            .prune(&options, plan)
            .expect("the prune marks the packs");
    })
    .await;
    snapshot_put_back(path_and_file).await;
}

/// A backup still writing: its packs are written and indexed, its snapshot
/// not yet, while the owner's prune runs to its end; then the snapshot is
/// saved (#2186).
#[given("a backup still writing when a prune ran, which saved its snapshot after")]
async fn snapshot_saved_after_a_prune_ran(agent: &mut Agent) {
    let path_and_file = snapshot_set_aside(agent).await;
    start_run(agent, r#"{"kind":"prune"}"#).await;
    let id = started(agent);
    wait_ended(agent, &id).await;
    assert_eq!(operation_status(agent, &id).await, "succeeded");
    snapshot_put_back(path_and_file).await;
}

/// Two backups, the newest snapshot's file set aside: its path and contents.
async fn snapshot_set_aside(agent: &mut Agent) -> (std::path::PathBuf, Vec<u8>) {
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let before = blocking({
        let root = root.clone();
        move || files_in(&root, "snapshots")
    })
    .await;
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    blocking(move || {
        let newest: Vec<String> = files_in(&root, "snapshots")
            .difference(&before)
            .cloned()
            .collect();
        let [newest] = newest.as_slice() else {
            panic!("one snapshot was added: {newest:?}");
        };
        let path = root.join(newest);
        let saved = std::fs::read(&path).expect("the snapshot's file");
        std::fs::remove_file(&path).expect("the snapshot's file is set aside");
        (path, saved)
    })
    .await
}

async fn snapshot_put_back((path, saved): (std::path::PathBuf, Vec<u8>)) {
    blocking(move || std::fs::write(&path, saved).expect("the snapshot's file is put back")).await;
}

#[then(expr = "the check's first warning is {string}, counting {int}")]
async fn check_first_warning_counts(agent: &mut Agent, code: String, count: u64) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert_eq!(detail.operation.status, "succeeded-with-warnings");
    let first = detail.warnings.first().expect("the check found something");
    assert_eq!(
        serde_json::to_value(first.code).expect("a code"),
        code.as_str(),
        "{:?}",
        detail.warnings
    );
    assert_eq!(first.during, "check");
    assert_eq!(
        api::IndexFinding::parse(first.code, &first.detail).map(|found| found.count),
        Some(count),
        "{first:?}"
    );
}

#[then(expr = "the check names no {string}")]
async fn check_names_no(agent: &mut Agent, code: String) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert!(
        detail
            .warnings
            .iter()
            .all(|warning| serde_json::to_value(warning.code).expect("a code") != code.as_str()),
        "{:?}",
        detail.warnings
    );
}

/// rustic stops its walk through the snapshots' trees at a tree it can't
/// read, and its error says so; the check keeps it among its errors.
#[then("an error of the check says it stopped walking the snapshots' trees")]
async fn check_says_the_walk_stopped(agent: &mut Agent) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert!(
        detail
            .warnings
            .iter()
            .any(|warning| warning.code == WarningCode::CheckError
                && warning.detail.starts_with("error checking trees")),
        "{:?}",
        detail.warnings
    );
}

#[when("the owner prunes the repository and the prune ends")]
async fn prunes_until_the_end(agent: &mut Agent) {
    start_run(agent, r#"{"kind":"prune"}"#).await;
    wait_ended(agent, &started(agent)).await;
}

#[then(expr = "the prune fails with the code {string}")]
async fn prune_fails_with(agent: &mut Agent, code: String) {
    let detail = operation_detail(agent, &started(agent)).await;
    assert_eq!(detail.operation.status, "failed", "{:?}", detail.operation);
    assert_eq!(
        detail
            .operation
            .failure_code
            .map(|failed| serde_json::to_value(failed).expect("a code")),
        Some(serde_json::Value::String(code)),
        "{:?}",
        detail.operation
    );
}

#[then(expr = "the preview is refused with status {int} and the code {string}")]
fn preview_refused_with(agent: &mut Agent, status: u16, code: String) {
    let (answered, json) = super::repositories_steps::api_answer(agent);
    assert_eq!(
        (answered, &json["code"]),
        (status, &serde_json::Value::String(code)),
        "the answer: {json}"
    );
}

/// The status summary the daemon answers, as an AI agent reads it.
async fn status_summary(agent: &mut Agent) -> api::StatusDto {
    api_get(agent, "/api/v1/status").await;
    let body = ok_body(agent, "the status summary");
    serde_json::from_str(&body).unwrap_or_else(|error| {
        panic!("the status summary is the documented JSON: {error}: {body}")
    })
}

#[then("the status summary says the repository needs attention because its index is incomplete")]
async fn status_says_index_incomplete(agent: &mut Agent) {
    let status = status_summary(agent).await;
    assert_eq!(
        status
            .repository_attention
            .iter()
            .map(|attention| (
                attention.repository.as_str(),
                attention.condition,
                attention.clears_here
            ))
            .collect::<Vec<_>>(),
        [(ALIAS, api::RepositoryConditionDto::IndexIncomplete, true)]
    );
}

#[then("the status summary says the repository's index is whole")]
async fn status_says_index_whole(agent: &mut Agent) {
    let status = status_summary(agent).await;
    assert_eq!(status.repository_attention, []);
}

/// rustic's `repair index` lists again every pack the repository holds,
/// which brings back the data the lost index file listed.
#[when("the repository's index is repaired")]
async fn index_repaired(agent: &mut Agent) {
    with_repository(agent, |repository| {
        repository
            .repair_index(&rustic_core::RepairIndexOptions::default(), false)
            .expect("rustic lists every pack again");
    })
    .await;
}

/// A pack of file data the repository's index lists, as [`walk`] names it.
/// Never a tree pack: rustic reads trees before it lists the packs, and the
/// worker's cache holds the tree packs a backup wrote, so a missing tree
/// pack would reach rustic's check of the packs only through that cache.
async fn a_data_pack(agent: &Agent) -> String {
    with_repository(agent, |repository| {
        for file in repository
            .stream_files::<rustic_core::repofile::IndexFile>()
            .expect("the index files")
        {
            let (_, file) = file.expect("an index file");
            let data = file.packs.iter().find(|pack| {
                pack.blobs
                    .iter()
                    .any(|blob| blob.tpe == rustic_core::repofile::BlobType::Data)
            });
            if let Some(pack) = data {
                let id = pack.id.to_hex().to_string();
                return format!("data/{}/{id}", id.get(..2).expect("a hex ID"));
            }
        }
        panic!("the index lists no pack of file data");
    })
    .await
}

/// One backup, then one of the packs of file data it wrote, which its
/// snapshot uses, deleted from the repository's storage (#2231).
#[given("a repository one of whose packs a snapshot uses was deleted from storage")]
async fn a_pack_deleted_from_storage(agent: &mut Agent) {
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let pack = a_data_pack(agent).await;
    agent.maintenance.pack_aside = Some(
        blocking(move || {
            let path = root.join(pack);
            let bytes = std::fs::read(&path).expect("the pack");
            std::fs::remove_file(&path).expect("the pack is removed");
            (path, bytes)
        })
        .await,
    );
}

/// One backup, then one of the packs of file data it wrote, which its
/// snapshot uses, grown by a byte in the repository's storage (#2231).
#[given("a repository one of whose packs a snapshot uses isn't the size its index says")]
async fn a_pack_resized_in_storage(agent: &mut Agent) {
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let pack = a_data_pack(agent).await;
    agent.maintenance.pack_aside = Some(
        blocking(move || {
            let path = root.join(pack);
            let bytes = std::fs::read(&path).expect("the pack");
            let mut grown = bytes.clone();
            grown.push(0);
            std::fs::write(&path, grown).expect("the pack grows by a byte");
            (path, bytes)
        })
        .await,
    );
}

/// The pack a step lost from storage or resized, written back as it
/// was.
#[when("the pack is put back as it was")]
async fn pack_put_back(agent: &mut Agent) {
    let (path, bytes) = agent
        .maintenance
        .pack_aside
        .take()
        .expect("a step set a pack aside");
    blocking(move || std::fs::write(path, bytes).expect("the pack is put back")).await;
}

#[then("the status summary says the repository needs attention because packs are missing")]
async fn status_says_packs_missing(agent: &mut Agent) {
    let status = status_summary(agent).await;
    assert_eq!(
        status
            .repository_attention
            .iter()
            .map(|attention| (
                attention.repository.as_str(),
                attention.condition,
                attention.clears_here
            ))
            .collect::<Vec<_>>(),
        [(ALIAS, api::RepositoryConditionDto::PacksMissing, true)]
    );
}

#[then("the status summary says the repository needs no attention")]
async fn status_says_no_attention(agent: &mut Agent) {
    let status = status_summary(agent).await;
    assert_eq!(status.repository_attention, []);
}

/// Two backups of files changed in between, the older snapshot forgotten
/// and a prune that marked for deletion the packs only it used, then those
/// packs deleted from the repository's storage within the wait before a
/// marked pack is deleted (#2231). The prune is rustic's, without
/// `keep-pack`, standing for one that ran once those packs were older than
/// any backup's budget: the daemon's leaves packs that young alone (#2186).
#[given("a repository whose packs a prune only marked for deletion were deleted from storage")]
async fn marked_packs_deleted_from_storage(agent: &mut Agent) {
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    let root = agent.backup.repository.clone().expect("a repository");
    let first = blocking({
        let root = root.clone();
        move || files_in(&root, "data")
    })
    .await;
    change_source(agent);
    finished_backups(agent, 1, "home".to_owned()).await;
    daemon_forgot(agent, 1).await;
    with_repository(agent, |repository| {
        let options = rustic_core::PruneOptions::default()
            .instant_delete(false)
            .early_delete_index(false);
        let plan = repository.prune_plan(&options).expect("the prune plans");
        repository
            .prune(&options, plan)
            .expect("the prune marks the packs");
    })
    .await;
    blocking(move || remove_files(&root, &first)).await;
}

#[then("the preview answers with the prune's plan")]
fn preview_answers_a_prune(agent: &mut Agent) {
    let MaintenancePreviewDto::Prune { .. } = preview_answer(agent) else {
        panic!("the preview is a prune preview");
    };
}

#[then("the prune succeeds")]
async fn prune_succeeds(agent: &mut Agent) {
    let id = started(agent);
    assert_eq!(operation_status(agent, &id).await, "succeeded");
}

/// The scratch folder the plan's repository is moved to while it is aside.
fn repository_aside(agent: &Agent) -> (PathBuf, PathBuf) {
    let repository = agent.backup.repository.clone().expect("a repository");
    let mut aside = repository.clone().into_os_string();
    aside.push("-aside");
    (repository, PathBuf::from(aside))
}

#[when("the plan's repository folder is moved aside")]
fn repository_moved_aside(agent: &mut Agent) {
    let (repository, aside) = repository_aside(agent);
    std::fs::rename(repository, aside).expect("the repository folder moved aside");
}

#[when("the plan's repository folder is put back")]
fn repository_put_back(agent: &mut Agent) {
    let (repository, aside) = repository_aside(agent);
    std::fs::rename(aside, repository).expect("the repository folder put back");
}

#[then(expr = "the status summary says the plan {string} is {string} and {string}")]
async fn status_says_plan_state(agent: &mut Agent, plan: String, state: String, activity: String) {
    let status = status_summary(agent).await;
    let standing = status
        .plans
        .iter()
        .find(|standing| standing.plan.id == plan)
        .unwrap_or_else(|| panic!("the status summary lists the plan {plan}: {status:?}"));
    assert_eq!(
        (
            serde_json::to_value(standing.state).unwrap(),
            serde_json::to_value(standing.activity).unwrap()
        ),
        (serde_json::json!(state), serde_json::json!(activity)),
        "the plan {plan}'s standing: {standing:?}"
    );
}

#[then("the daemon's data folder holds the folder of the prunes' deletion holds, owner-only")]
fn holds_folder(agent: &mut Agent) {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = Events::data_dir(agent).join(domain::fleet::DELETION_HOLDS);
    let mode = std::fs::metadata(&folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "{}", folder.display());
}

/// A worker takes its hold before it asks to delete, so a mark with no
/// hold, as one a power cut parted from its hold, has no worker deleting.
#[then("a mark of a prune whose hold isn't there keeps no pairing from starting and is dropped")]
async fn unheld_mark_counts_no_more(agent: &mut Agent) {
    use app::ports::DeletionGuard as _;

    let store = store::SqliteStore::open_unmigrated(&Events::data_dir(agent).join("ladderback.db"))
        .await
        .expect("the daemon's database opens");
    store
        .begin_deletion(&domain::fleet::DeletionMarker {
            operation: domain::OperationId::from_uuid(domain::Uuid::from_u128(0xcc)),
            repository: domain::RepositoryAlias::parse("demo").expect("an alias"),
            since: domain::Timestamp::from_second(1_800_000_000).expect("a time"),
        })
        .await
        .expect("the mark is written")
        .expect("no pairing is under way");
    let counted = store.deleting().await.expect("the marks read");
    let dropped = store.drop_markers().await.expect("the marks drop");
    store.close().await;
    assert_eq!(counted, Vec::new(), "a mark with no hold counts");
    assert_eq!(dropped, 1);
}

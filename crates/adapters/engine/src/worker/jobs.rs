//! The real jobs. Each one opens the repository, tells the daemon it has
//! `Started` right before the step the deadline counts from, and returns what
//! `rustic_core` reported, converted by `convert`.

use domain::execution::plan_tags::PlanTags;
use domain::find::{Listed, NamePattern, SEARCH_SECONDS, SearchCaps, choose};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustic_core::repofile::IndexFile;
use rustic_core::repofile::{SnapshotFile, SnapshotId as RusticSnapshotId};
use rustic_core::{
    ConfigOptions, Credentials, Id, KeyOptions, LocalSource, Open, ParentOptions, PathList,
    PruneOptions, PrunePlan, Repository, SnapshotOptions, StringList, TreeId,
};

use super::browse;
use super::cancel::CancellableSource;
use super::convert::{
    JobError, backup_options, backup_result, check_options, check_result, prune_options,
    prune_plan_result, prune_result, snapshot_host, snapshot_id, snapshot_ref, snapshot_tags,
};
use super::find::{self, Child, Root, Trees};
use super::findings::check_report;
use super::index_scan::IndexScan;
use super::listing;
use super::locks;
use super::logging::parent_data_reread;
use super::parent_trees::{ParentIndex as _, index_files, parent_trees_unlisted};
use super::prune_age;
use super::prune_damage;
use super::repository::{
    self as location, new_repository, open, open_to_prune, open_to_write, pack_sizes,
    remove_leftovers_of, repository_id,
};
use super::{Context, Done};
use crate::job::DeleteAnswer;
use crate::job::Level;
use crate::job::{
    BackupJobSpec, BrowseJobSpec, CheckJobSpec, FindJobSpec, FolderResult, ForgetJobSpec,
    ForgetResult, OpResult, ProbeResult, PruneJobSpec, RepositorySpec, StatsResult, WorkerEvent,
};
use crate::job::{RewriteJobSpec, RewriteResult};

pub(crate) fn identify(ctx: &Context, spec: &RepositorySpec) -> Result<Done, JobError> {
    let repository = open(ctx, spec)?;
    let id = repository_id(&repository)?;
    ctx.start(None, Some(&id))?;
    Ok(Done::Result(OpResult::Repository { id }))
}

/// Tries one location of a repository reached at several and says what is
/// there (decision 80). It tells the daemon it has started once it has an
/// answer, with the ID when it found one.
pub(crate) fn probe(ctx: &Context, spec: &RepositorySpec) -> Result<Done, JobError> {
    let found = location::probe(ctx, spec)?;
    let id = match &found {
        ProbeResult::Holds { id } => Some(id),
        ProbeResult::Refused | ProbeResult::NotARepository | ProbeResult::PasswordNotAccepted => {
            None
        }
    };
    ctx.start(None, id)?;
    Ok(Done::Result(OpResult::Probed(found)))
}

/// Lists the repository's snapshots, newest first. A read: it emits `Started`
/// after the open, as `identify` does, then what restic's locks showed, then,
/// once it has read the snapshots, what they show again, then the listing as
/// a series of `snapshots` events, then one final result that counts them
/// (§4.1).
pub(crate) fn ls(ctx: &Context, spec: &RepositorySpec) -> Result<Done, JobError> {
    let repository = open(ctx, spec)?;
    ctx.start(None, Some(&repository_id(&repository)?))?;
    // The locks on both sides of the read of the snapshots (#2173): restic
    // holds a backup's lock from before it writes until after it saved the
    // snapshot, so a backup still writing once the read is done holds its
    // lock at the second look; one that ended during the read no longer
    // writes, and the first look saw it if it had begun. The first look is
    // sent at once, so a read that fails can't lose a lock already seen.
    let look = || {
        let locks = locks::restic_locks(spec, std::time::SystemTime::now());
        ctx.events.emit(&WorkerEvent::Locks { locks })
    };
    look()?;
    let snapshots = repository.get_all_snapshots()?;
    look()?;
    let count = listing::send(&snapshots, |snapshots| {
        ctx.events.emit(&WorkerEvent::Snapshots { snapshots })
    })?;
    Ok(Done::Result(OpResult::Snapshots { count }))
}

/// Reads one page of one folder of a snapshot (§16, decision 102). A read:
/// it emits `Started` before it reads the index, which holds the snapshot's
/// trees, then one final result: the page, or that the snapshot or the
/// folder isn't there. Each name of the folder's path is matched against
/// the names the trees record, so a folder is only ever reached through the
/// trees, one level at a time.
pub(crate) fn browse(ctx: &Context, job: &BrowseJobSpec) -> Result<Done, JobError> {
    let id: RusticSnapshotId =
        job.snapshot.as_str().parse().map_err(|_| {
            JobError::failed(format!("not a snapshot ID: {}", job.snapshot.as_str()))
        })?;
    let repository = open(ctx, &job.repo)?;
    ctx.start(None, Some(&repository_id(&repository)?))?;
    // Listed rather than looked up, so a snapshot that isn't there is an
    // answer, not one of the many errors a lookup gives.
    if !repository
        .list::<RusticSnapshotId>()?
        .any(|listed| listed == id)
    {
        return Ok(Done::Result(OpResult::Folder(
            FolderResult::SnapshotUnknown,
        )));
    }
    let Some(snapshot) = repository
        .get_snapshots(&[job.snapshot.as_str()])?
        .into_iter()
        .next()
    else {
        return Ok(Done::Result(OpResult::Folder(
            FolderResult::SnapshotUnknown,
        )));
    };
    let repository = repository.to_indexed_ids()?;
    let mut tree = repository.get_tree(&snapshot.tree)?;
    for name in &job.folder {
        let Some(subtree) = tree
            .nodes
            .iter()
            .find(|node| node.is_dir() && node.name == *name)
            .and_then(|node| node.subtree)
        else {
            return Ok(Done::Result(OpResult::Folder(FolderResult::FolderUnknown)));
        };
        tree = repository.get_tree(&subtree)?;
    }
    Ok(Done::Result(OpResult::Folder(browse::page(
        &tree.nodes,
        job.from,
        usize::try_from(job.most).unwrap_or(usize::MAX),
    ))))
}

/// Finds entries by name across the repository's snapshots (§16, decision
/// 132). A read: it emits `Started` after the open, as `ls` does, chooses the
/// newest snapshots (of the plan, when the job names one), then walks their
/// trees for at most [`SEARCH_SECONDS`], and sends one final result.
pub(crate) fn find(ctx: &Context, job: &FindJobSpec) -> Result<Done, JobError> {
    let pattern = NamePattern::parse(&job.pattern)
        .map_err(|_| JobError::failed("the search's pattern is no name pattern"))?;
    let caps = SearchCaps::clamped(Some(job.snapshots.into()), Some(job.matches.into()));
    let repository = open(ctx, &job.repo)?;
    ctx.start(None, Some(&repository_id(&repository)?))?;
    let out_of_time = Instant::now() + Duration::from_secs(SEARCH_SECONDS);
    let mut tops = HashMap::new();
    let mut listed = Vec::new();
    for snapshot in repository.get_all_snapshots()? {
        let id = snapshot_id(&snapshot.id)?;
        tops.insert(id.clone(), snapshot.tree);
        listed.push(Listed {
            id,
            time: crate::timestamp_from_rustic(snapshot.time.timestamp()),
            tags: snapshot.tags.iter().cloned().collect(),
        });
    }
    let chosen = choose(listed, job.plan.as_ref(), caps.snapshots());
    let roots = chosen
        .searched
        .into_iter()
        .filter_map(|searched| {
            Some(Root {
                tree: *tops.get(&searched.snapshot)?,
                snapshot: searched.snapshot,
                time: searched.time,
            })
        })
        .collect();
    let repository = repository.to_indexed_ids()?;
    let trees = RusticTrees(|id: &TreeId| Ok(repository.get_tree(id)?.nodes));
    let found = find::search(
        &trees,
        roots,
        chosen.left_out,
        &pattern,
        caps.matches(),
        || Instant::now() >= out_of_time,
    )?;
    Ok(Done::Result(OpResult::Found(found)))
}

/// A repository's trees, read by `0`.
struct RusticTrees<F>(F);

impl<F> Trees for RusticTrees<F>
where
    F: Fn(&TreeId) -> Result<Vec<rustic_core::repofile::Node>, JobError>,
{
    type Id = TreeId;

    fn children(&self, id: &TreeId) -> Result<Vec<Child<TreeId>>, JobError> {
        Ok((self.0)(id)?
            .iter()
            .map(|node| Child {
                entry: browse::entry(node),
                name: node.name().to_string_lossy().into_owned(),
                subtree: node.subtree.filter(|_| node.is_dir()),
            })
            .collect())
    }
}

/// Reads the repository's stats (§16, decision 104). A read: it emits
/// `Started` after the open, as `ls` does, then reads the snapshots and every
/// index file. The total size adds up each snapshot's `total_bytes_processed`
/// (a snapshot with no summary adds nothing); the stored and raw sizes add up
/// every indexed blob's length in its pack and its length before
/// compression, as `rustic repoinfo` does. Packs marked for deletion are left
/// out, as rustic leaves them out of its totals. Sums saturate: the files
/// read are outside input.
pub(crate) fn stats(ctx: &Context, spec: &RepositorySpec) -> Result<Done, JobError> {
    let repository = open(ctx, spec)?;
    ctx.start(None, Some(&repository_id(&repository)?))?;
    let snapshots = repository.get_all_snapshots()?;
    let total_size = snapshots
        .iter()
        .filter_map(|snapshot| snapshot.summary.as_ref())
        .fold(0_u64, |sum, summary| {
            sum.saturating_add(summary.total_bytes_processed)
        });
    let index = repository.infos_index()?;
    let (stored_size, raw_size) = index
        .blobs
        .iter()
        .fold((0_u64, 0_u64), |(stored, raw), blob| {
            (
                stored.saturating_add(blob.size),
                raw.saturating_add(blob.data_size),
            )
        });
    Ok(Done::Result(OpResult::Stats(StatsResult {
        snapshots: u64::try_from(snapshots.len()).unwrap_or(u64::MAX),
        total_size,
        stored_size,
        raw_size,
    })))
}

/// Removes exactly the snapshots the job names. Which snapshots those are
/// was decided before the job ran, by the owner's own selection (I6); the
/// job deletes them and nothing else.
pub(crate) fn forget(ctx: &Context, job: &ForgetJobSpec) -> Result<Done, JobError> {
    // Parsed before the repository is opened, so a malformed ID is refused
    // before anything is touched.
    let ids: Vec<RusticSnapshotId> = job
        .ids
        .iter()
        .map(|id| {
            id.as_str()
                .parse()
                .map_err(|_| JobError::failed(format!("not a snapshot ID: {}", id.as_str())))
        })
        .collect::<Result<_, _>>()?;
    let repository = open_to_write(ctx, &job.repo)?;
    let repository_id = repository_id(&repository)?;
    ctx.start(None, Some(&repository_id))?;
    repository.delete_snapshots(&ids)?;
    let removed = ids.iter().map(snapshot_id).collect::<Result<_, _>>()?;
    Ok(Done::Result(OpResult::Forget(ForgetResult {
        repository: repository_id,
        removed,
    })))
}

/// Rewrites exactly the snapshots the job names with the tags given (§7.3,
/// step 3): each becomes a new snapshot file over the same tree, the
/// originals are removed, and the user's own tags survive. Which snapshots
/// those are was decided before the job ran, by the owner's own selection.
///
/// Saving the copies and removing the originals are two writes, so a worker
/// stopped between them leaves both. A copy is known by the original's tree
/// and time and the job's tags; one already there is kept rather than made
/// again, so the next adoption of that history finishes the first.
pub(crate) fn rewrite(ctx: &Context, job: &RewriteJobSpec) -> Result<Done, JobError> {
    // Parsed before the repository is opened, so a malformed ID is refused
    // before anything is touched.
    let ids: Vec<RusticSnapshotId> = job
        .ids
        .iter()
        .map(|id| {
            id.as_str()
                .parse()
                .map_err(|_| JobError::failed(format!("not a snapshot ID: {id}")))
        })
        .collect::<Result<_, _>>()?;
    let new_tags: StringList = job.tags.join(",").parse().map_err(|_| {
        JobError::failed("the adoption's tags are not a list the repository can store")
    })?;
    let repository = open_to_write(ctx, &job.repo)?;
    let repository_id = repository_id(&repository)?;
    ctx.start(None, Some(&repository_id))?;
    let originals = repository.get_snapshots(&job.ids)?;
    if originals.len() != ids.len() {
        return Err(JobError::failed(
            "a snapshot the selection named is not in the repository",
        ));
    }
    let before = repository.get_all_snapshots()?;
    let mut copies = Vec::new();
    for original in &originals {
        if copy_of(original, &before, &ids, &new_tags, &[]).is_some() {
            continue;
        }
        // The user's own tags survive; every `ladderback-*` tag is replaced
        // by the two the job carries.
        let mut copy = original.clone();
        let mut tags = new_tags.clone();
        for tag in original.tags.iter() {
            if !tag.starts_with("ladderback-") {
                tags.add(tag.clone());
            }
        }
        copy.tags = tags;
        copies.push(copy);
    }
    repository.save_snapshots(copies)?;
    repository.delete_snapshots(&ids)?;
    // What the rewrite leaves for each original, in the order the job named
    // them: never a snapshot that was there for another reason.
    let after = repository.get_all_snapshots()?;
    let mut created: Vec<RusticSnapshotId> = Vec::with_capacity(originals.len());
    for original in &originals {
        let copy = copy_of(original, &after, &ids, &new_tags, &created).ok_or_else(|| {
            JobError::failed("a rewritten snapshot is not in the repository after the save")
        })?;
        created.push(copy);
    }
    let created = created.iter().map(snapshot_id).collect::<Result<_, _>>()?;
    Ok(Done::Result(OpResult::Rewrite(RewriteResult {
        repository: repository_id,
        created,
    })))
}

/// The copy of `original` among `snapshots`: same tree, same time, both of
/// the job's tags, and neither an original nor a copy already counted.
fn copy_of(
    original: &SnapshotFile,
    snapshots: &[SnapshotFile],
    originals: &[RusticSnapshotId],
    tags: &StringList,
    counted: &[RusticSnapshotId],
) -> Option<RusticSnapshotId> {
    snapshots
        .iter()
        .find(|snapshot| {
            snapshot.tree == original.tree
                && snapshot.time == original.time
                && snapshot.tags.contains_all(tags)
                && !originals.contains(&snapshot.id)
                && !counted.contains(&snapshot.id)
        })
        .map(|snapshot| snapshot.id)
}

/// Initializes a repository at the location, with default key options and
/// both halves of a hot/cold repository. It refuses when a repository
/// already exists there (`repository-exists`), and never overwrites one.
pub(crate) fn init(ctx: &Context, spec: &RepositorySpec) -> Result<Done, JobError> {
    let repository = new_repository(ctx, spec)?;
    // The deadline counts from here: the backends are open, so this is the
    // step that can now take its time, as `identify` does. It names no
    // repository opened: its result names the one it makes.
    ctx.start(None, None)?;
    // rustic writes the cold half before the hot one: a refusal of a half's
    // credentials is asked for first, so none is written (#521).
    if let Some(refused) = location::halves_refusal(spec) {
        return Err(refused);
    }
    let repository = repository
        .init(
            &Credentials::password(spec.password.expose()),
            &KeyOptions::default(),
            &ConfigOptions::default(),
        )
        .map_err(|error| init_failure(spec, *error))?;
    // A hot/cold repository keeps its config in both halves: `init` wrote
    // the cold half's, `init_hot` writes the hot half's.
    if spec.repo_hot.is_some() {
        repository.init_hot()?;
    }
    Ok(Done::Result(OpResult::Repository {
        id: repository_id(&repository)?,
    }))
}

/// The refusals `init` gives that the agent reports as codes of their own: a
/// repository already exists at the location (rustic says so when either
/// half holds a config file), and nothing was written; or a REST server
/// refused the credentials, told by the status check opening makes (#484).
/// Every other failure keeps rustic's words, as `operation-failed`.
fn init_failure(spec: &RepositorySpec, error: rustic_core::RusticError) -> JobError {
    let detail = error.display_log();
    if detail.contains("Config file already exists") {
        JobError::Failed {
            code: api::ErrorCode::RepositoryExists,
            detail,
        }
    } else if let Some(refused) = location::credentials_refused(spec, &error) {
        refused
    } else {
        JobError::failed(detail)
    }
}
pub(crate) fn backup(ctx: &Context, job: &BackupJobSpec) -> Result<Done, JobError> {
    // Checked before the repository is opened, so a host the daemon would
    // refuse touches nothing.
    let host = snapshot_host(job.host.as_deref())?;
    let repository = open_to_write(ctx, &job.repo)?;
    let id = repository_id(&repository)?;

    // The parent is chosen from the plan's own snapshots (§7.3), not by
    // rustic's host, label and paths match, so moving a source folder doesn't
    // start a full backup. `None` leaves the choice to rustic.
    let known = repository
        .get_all_snapshots()?
        .iter()
        .map(snapshot_ref)
        .collect::<Result<Vec<_>, _>>()?;
    let plan_tags = PlanTags::new(job.plan.clone(), job.agent);
    let mut parent_options = ParentOptions::default();
    if let Some(parent) = plan_tags.parent(&known) {
        parent_options = parent_options.parents(vec![parent.as_str().to_owned()]);
    }

    let tags = snapshot_tags(&plan_tags, &job.extra_tags)?;
    let mut snapshot_options = SnapshotOptions::default().tags(vec![tags]).host(host);
    if let Some(label) = &job.label {
        snapshot_options = snapshot_options.label(label.clone());
    }
    let mut snapshot = SnapshotFile::from_options(&snapshot_options)?;
    // The snapshot names the program that made it, not rustic's default
    // `rustic <version>` (decision 90).
    ctx.program().clone_into(&mut snapshot.program_version);
    let paths = PathList::from_iter(job.sources.iter().map(PathBuf::from))
        .sanitize()
        .map_err(|error| JobError::failed(error.to_string()))?
        .paths();
    let options = backup_options(&job.filter)?.parent_opts(parent_options);
    // What `Repository::backup` does for folders, with a source a cancel
    // cuts short: the backup then winds down through rustic's own end,
    // which saves the index of the packs written, and the backends refuse
    // its snapshot (§4.1).
    let source = CancellableSource::new(
        LocalSource::new(
            options.ignore_save_opts,
            &options.excludes,
            &options.ignore_filter_opts,
            &paths,
        )?,
        ctx.cancel().clone(),
    );

    // The deadline counts from here: the index read is what comes next.
    ctx.start_until(Some(job.deadline_budget), job.latest_deadline, Some(&id))?;
    // The index files rustic may read, listed before it reads them: the
    // parent trees it can't load are judged against these alone, never the
    // backup's own, and only when one of these is still there (#2165).
    let start = index_files(&repository)?;
    let repository = repository.to_indexed_ids()?;
    let Some(snapshot) = ctx
        .cancel()
        .saving(|| repository.archive(&options, &source, snapshot, &paths))
    else {
        return Ok(Done::Canceled);
    };
    let snapshot = snapshot?;
    // The snapshot is saved: nothing is left that the deadline guards. The
    // result goes out before the repository, and its index, is dropped,
    // which a deadline passing meanwhile must not turn into a failure.
    ctx.disarm();
    // Files read again because the index doesn't list their parent's data
    // as in use mean it lost data older snapshots use, or a prune marked
    // it: never green either way (I11, #2165).
    if let Some(warning) = parent_data_reread(ctx.events.parent_data_rereads()) {
        ctx.events.emit(&warning)?;
    }
    // A parent tree the index doesn't list is damage only where no marked
    // pack the storage holds lists it either (I11, #2165). On a repository
    // that is already damaged this reads the index files after the
    // snapshot is saved, which no deadline or cancel cuts short.
    let mut logs = Vec::new();
    let warning = parent_trees_unlisted(
        &ctx.events.parent_trees(),
        &start,
        &repository,
        &mut |level, message| logs.push((level, message)),
    );
    for (level, message) in logs {
        ctx.log(level, message)?;
    }
    if let Some(warning) = warning {
        ctx.events.emit(&warning)?;
    }
    ctx.report(OpResult::Backup(backup_result(id, &snapshot)?))?;
    Ok(Done::Reported)
}

/// Prunes with the plan it works out. Its repository asks the daemon at its
/// first removal, after rustic's warm-up, repack and new index, whether this
/// machine may still maintain the repository, and removes nothing unless
/// it may: the prune then fails, its new packs and index left as a prune
/// stopped at that point leaves them, which the next prune takes in (§7.3;
/// §16, decision 161). It removes the repository's stale temporary files
/// only once it has pruned, so a prune refused for damage, for its lease or
/// for want of an answer leaves them (#2345).
pub(crate) fn prune(ctx: &Context, job: &PruneJobSpec) -> Result<Done, JobError> {
    prune_options(job.keep_delete, job.keep_pack)?;
    let gate = Arc::new(ctx.delete_gate());
    let repository = open_to_prune(ctx, &job.repo, &gate)?;
    let id = repository_id(&repository)?;
    ctx.start(None, Some(&id))?;
    let start = index_files(&repository)?;
    let (options, plan) = plan_prune(ctx, &repository, job, &start)?;
    let result = prune_result(id, &plan.stats);
    if let Err(error) = repository.prune(&options, plan) {
        return Err(stopped_at_first_delete(ctx, gate.heard()).unwrap_or_else(|| error.into()));
    }
    remove_leftovers_of(ctx, &job.repo)?;
    Ok(Done::Result(OpResult::Prune(result)))
}

/// Why a prune whose `repository.prune` failed stopped at its first
/// delete, from what its gate `heard`: told no, never answered, or unable
/// to take its deletion hold, so it asked nothing (#2214). `None` when it
/// was told yes or never came to a delete: rustic's own error says why.
pub(crate) fn stopped_at_first_delete(
    ctx: &Context,
    heard: Option<Option<DeleteAnswer>>,
) -> Option<JobError> {
    match heard? {
        Some(DeleteAnswer::DeleteNothing) => Some(JobError::Failed {
            code: api::ErrorCode::MaintenanceLeaseLapsed,
            detail: "the daemon answered that this machine may no longer maintain the \
                     repository"
                .to_owned(),
        }),
        None => Some(match ctx.unheld() {
            Some(why) => JobError::Failed {
                code: api::ErrorCode::MaintenanceDeletionUnheld,
                detail: why.to_owned(),
            },
            None => JobError::Failed {
                code: api::ErrorCode::MaintenanceDeletionUnanswered,
                detail: "the daemon didn't answer in time, or its answer wasn't one".to_owned(),
            },
        }),
        Some(DeleteAnswer::Delete) => None,
    }
}

/// What [`prune`] would do, worked out and not done: the plan's figures, and
/// nothing deleted or marked, not even a stale temporary file.
pub(crate) fn prune_plan(ctx: &Context, job: &PruneJobSpec) -> Result<Done, JobError> {
    prune_options(job.keep_delete, job.keep_pack)?;
    let repository = open(ctx, &job.repo)?;
    let id = repository_id(&repository)?;
    ctx.start(None, Some(&id))?;
    let start = index_files(&repository)?;
    let (_, plan) = plan_prune(ctx, &repository, job, &start)?;
    Ok(Done::Result(OpResult::PrunePlan(prune_plan_result(
        id,
        &plan.stats,
    ))))
}

/// The prune's options and plan, each pack's age judged from when planning
/// began ([`prune_age`]). `start` is the index files there were before.
fn plan_prune<S: Open>(
    ctx: &Context,
    repository: &Repository<S>,
    job: &PruneJobSpec,
    start: &BTreeSet<Id>,
) -> Result<(PruneOptions, PrunePlan), JobError> {
    let begun = Instant::now();
    prune_age::planned(
        job.keep_pack,
        || (ctx.process.clock)(),
        || begun.elapsed(),
        |keep_pack| {
            let options = prune_options(job.keep_delete, keep_pack)?;
            let plan = repository.prune_plan(&options).map_err(|error| {
                prune_damage::refused(
                    &error,
                    start,
                    || repository.index_files(),
                    || pack_sizes(&job.repo),
                )
            })?;
            Ok((options, plan))
        },
        |after, until| indexed_between(repository, after, until),
    )
}

/// Whether an index file lists an unmarked pack written after `after` and
/// no later than `until`.
fn indexed_between<S: Open>(
    repository: &Repository<S>,
    after: domain::Timestamp,
    until: domain::Timestamp,
) -> Result<bool, JobError> {
    let (after, until) = (after.as_nanosecond(), until.as_nanosecond());
    for file in repository.stream_files::<IndexFile>()? {
        let (_, file) = file?;
        let written = file.packs.iter().filter_map(|pack| pack.time);
        if written
            .map(|time| time.as_nanosecond())
            .any(|time| after < time && time <= until)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Checks the repository. A check that ran to its end succeeded, whatever it
/// found: its findings go to the daemon as warnings, the errors first, as
/// [`check_report`] sends them (`emit` masks the job's secrets in them and
/// cuts a long one), and the result counts them as it does. When it found
/// data missing from the index, the index files are scanned, to tell data
/// no index file lists from data a prune marked that a later prune brings
/// back (#2165); an index file the scan can't read is logged and left out.
pub(crate) fn check(ctx: &Context, job: &CheckJobSpec) -> Result<Done, JobError> {
    let repository = open(ctx, &job.repo)?;
    let id = repository_id(&repository)?;
    ctx.start(None, Some(&id))?;
    let results = repository.check(check_options(job.read))?;
    let mut unread = None;
    let report = check_report(&results.0, || {
        let scan = IndexScan::read(&repository);
        unread = scan
            .unread()
            .map(|(count, first)| (count, first.to_owned()));
        scan
    });
    if let Some((count, first)) = unread {
        ctx.log(
            Level::Warn,
            format!(
                "the check couldn't read {count} index file(s) again to tell data a prune marked \
                 from data no index file lists, so the data only they list counts as listed \
                 nowhere; the first: {first}"
            ),
        )?;
    }
    for (code, detail) in &report.sent {
        ctx.events.emit(&WorkerEvent::Warning {
            item: None,
            during: "check".to_owned(),
            code: *code,
            detail: detail.clone(),
        })?;
    }
    Ok(Done::Result(OpResult::Check(check_result(
        id, job.read, &report,
    ))))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use domain::Timestamp;
    use rustic_backend::BackendOptions;
    use rustic_core::{BackupOptions, RepositoryOptions};

    use super::*;

    fn at(nanoseconds: i128) -> Timestamp {
        Timestamp::from_nanosecond(nanoseconds).unwrap()
    }

    /// When each pack an index file lists was written, the unmarked ones
    /// or the marked ones.
    fn written<S: Open>(repository: &Repository<S>, marked: bool) -> Vec<i128> {
        repository
            .stream_files::<IndexFile>()
            .unwrap()
            .flat_map(|file| {
                let (_, file) = file.unwrap();
                if marked {
                    file.packs_to_delete
                } else {
                    file.packs
                }
            })
            .map(|pack| pack.time.unwrap().as_nanosecond())
            .collect()
    }

    /// A pack counts when it was written after the window's start and no
    /// later than its end; a pack a prune marked doesn't count at all.
    #[test]
    fn indexed_between_counts_unmarked_packs_written_after_the_start_up_to_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("file"), b"some data").unwrap();
        let backends = BackendOptions::default()
            .repository(dir.path().join("repository").to_string_lossy().into_owned())
            .to_backends()
            .unwrap();
        let repository = Repository::new(&RepositoryOptions::default().no_cache(true), &backends)
            .unwrap()
            .init(
                &Credentials::password("password"),
                &KeyOptions::default(),
                &ConfigOptions::default(),
            )
            .unwrap()
            .to_indexed_ids()
            .unwrap();
        let paths = PathList::from_iter([source]).sanitize().unwrap();
        let snapshot = repository
            .backup(&BackupOptions::default(), &paths, SnapshotFile::default())
            .unwrap();
        let between =
            |after: i128, until: i128| indexed_between(&repository, at(after), at(until)).unwrap();

        let times = written(&repository, false);
        let (first, last) = (*times.iter().min().unwrap(), *times.iter().max().unwrap());
        const SECOND: i128 = 1_000_000_000;
        assert!(between(last - 1, last), "the end is in the window");
        assert!(!between(last, last + SECOND), "the start is not");
        assert!(!between(first - SECOND, first - 1), "nor is what's before");

        repository.delete_snapshots(&[snapshot.id]).unwrap();
        let options = PruneOptions::default();
        let plan = repository.prune_plan(&options).unwrap();
        repository.prune(&options, plan).unwrap();
        let marked = written(&repository, true);
        assert!(!marked.is_empty(), "the prune marked the packs");
        assert!(written(&repository, false).is_empty());
        for time in marked {
            assert!(!between(time - 1, time), "a marked pack doesn't count");
        }
        assert!(!between(first - SECOND, last + 3600 * SECOND));
    }
}

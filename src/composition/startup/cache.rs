use super::*;

/// The folder the workers keep rustic's caches in (§4.1): `dir`, made for
/// the daemon's user alone when it isn't there yet. `None`, said once in the
/// log, when there is no such folder, it can't be made or files can't be
/// made in it: the workers then run without a cache, which costs each job
/// time and nothing else, instead of each job warning about it again.
pub(in crate::composition) fn workers_cache(
    dir: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    let Some(dir) = dir else {
        log::warn!(
            "workers run without a cache: there is no home directory to keep one under; set LADDERBACK_CACHE_DIR to give them one"
        );
        return None;
    };
    if let Err(error) = dirs::create_private_dir(&dir) {
        log::warn!(
            "workers run without a cache: the cache folder {} can't be made: {error}",
            dir.display()
        );
        return None;
    }
    if let Err(error) = dirs::probe_writable(&dir) {
        log::warn!(
            "workers run without a cache: the cache folder {} can't be written to: {error}",
            dir.display()
        );
        return None;
    }
    Some(dir)
}

/// The repositories the entries of `config` record. While an entry records
/// no ID, its repository's cache may be any in the cache folder (§16
/// decision 61).
pub(super) fn recorded_repositories(config: &domain::planning::AgentConfig) -> Recorded {
    let mut entries = config.repositories().values();
    let ids: BTreeSet<RepositoryId> = entries
        .clone()
        .filter_map(|repository| repository.id.clone())
        .collect();
    if entries.all(|repository| repository.id.is_some()) {
        Recorded::Exactly(ids)
    } else {
        Recorded::NotAllKnown(ids)
    }
}

/// Tidies the workers' cache folder `dir` before any worker runs (§4.1,
/// §16 decisions 61 and 250), keeping the caches of the repositories
/// `recorded` names, which `owner`, the daemon's data folder, claims, and
/// those another data folder claims, and says in the log what went and its
/// size. Nothing here stops the daemon from starting.
pub(super) async fn tidy_workers_cache(
    dir: &std::path::Path,
    owner: engine::CacheOwner,
    recorded: Recorded,
) {
    let root = dir.to_owned();
    let mut tidying = tokio::task::spawn_blocking(move || {
        engine::tidy_cache(&root, &owner, &recorded, std::time::SystemTime::now())
    });
    // A claim naming a path that hangs (a dead network mount) can hold the
    // tidying up: the daemon starts all the same, and the tidying goes on
    // beside it, under the slots' locks (§16 decision 250). What it did is
    // said in the log when it ends (decision 61).
    match tokio::time::timeout(TIDYING_WAITED, &mut tidying).await {
        Ok(tidied) => log_tidied(dir, tidied),
        Err(_) => {
            log::warn!(
                "tidying the cache folder {} took over {} s; the daemon starts, and the tidying goes on beside it",
                dir.display(),
                TIDYING_WAITED.as_secs()
            );
            let dir = dir.to_owned();
            drop(tokio::spawn(async move {
                log_tidied(&dir, tidying.await);
            }));
        }
    }
}

/// Says in the log how the tidying of the cache folder `dir` ended.
fn log_tidied(dir: &std::path::Path, tidied: Result<engine::CacheTidying, tokio::task::JoinError>) {
    match tidied {
        Ok(tidying) => log_tidying(&tidying),
        Err(ended) => log::warn!("{}", untidied_line(dir, &ended)),
    }
}

/// How long a start waits for the cache folder's tidying.
const TIDYING_WAITED: std::time::Duration = std::time::Duration::from_secs(60);

/// How often a running daemon renews its claims on the caches of the
/// repositories its entries record: a handful of files' dates, renewed
/// often enough that a machine that slept renews them within the hour it
/// is awake again.
const CLAIMS_RENEWED_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Renews, every hour the daemon runs, its data folder's claims on the
/// caches in `dir` of the repositories the entries in `config` record, so
/// that a data folder that can't see this one, as a container its host,
/// keeps them though no worker took a slot for 30 days (§16 decision 250).
pub(super) fn renew_claims_hourly(
    dir: std::path::PathBuf,
    owner: engine::CacheOwner,
    config: Arc<dyn ConfigStore>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval_at(
            tokio::time::Instant::now() + CLAIMS_RENEWED_EVERY,
            CLAIMS_RENEWED_EVERY,
        );
        // The ticks' clock stops while the machine sleeps, so a machine
        // that slept renews within its first hour awake; ticks a busy
        // runtime missed are one renewal, not one each.
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let Ok(loaded) = config.load().await else {
                log::warn!(
                    "the claims on the repository caches aren't renewed this hour: the configuration can't be read"
                );
                continue;
            };
            let recorded = recorded_repositories(&loaded);
            let (root, owner) = (dir.clone(), owner.clone());
            let renewed =
                tokio::task::spawn_blocking(move || engine::renew_claims(&root, &owner, &recorded))
                    .await;
            let failed = match renewed {
                Ok(failed) => failed,
                Err(ended) => {
                    let how = if ended.is_panic() {
                        "panicked"
                    } else {
                        "was canceled"
                    };
                    log::warn!(
                        "the claims on the repository caches in {} weren't renewed: the renewal {how}",
                        dir.display()
                    );
                    continue;
                }
            };
            for failed in failed {
                log::warn!(
                    "couldn't renew the claim on the cache {}: {}",
                    failed.path.display(),
                    failed.error
                );
            }
        }
    })
}

/// The log line for a tidying task that ended without a result: how it
/// ended, never a panic's message (I4).
fn untidied_line(dir: &std::path::Path, ended: &tokio::task::JoinError) -> String {
    let how = if ended.is_panic() {
        "panicked"
    } else {
        "was canceled"
    };
    format!(
        "the cache folder {} was not tidied: the tidying {how}",
        dir.display()
    )
}

/// Says in the log what tidying the cache removed, and what it couldn't.
fn log_tidying(tidying: &engine::CacheTidying) {
    for removed in &tidying.removed {
        let (id, count, bytes) = (removed.repository.as_str(), removed.count, removed.bytes);
        match removed.what {
            RemovedKind::Unrecorded => log::info!(
                "removed the cache of repository {id}, which no repository entry records: {count} cache slot(s), {bytes} bytes"
            ),
            RemovedKind::SpareSlots => {
                log::info!("removed {count} spare cache slot(s) of repository {id}: {bytes} bytes")
            }
            RemovedKind::UnfinishedFiles => log::info!(
                "removed {count} unfinished cache file(s) of repository {id}: {bytes} bytes"
            ),
            RemovedKind::Unclaimed => log::info!(
                "removed the cache of repository {id}, which no Ladderback's data folder has claimed in the 30 days since it was found: {count} cache slot(s), {bytes} bytes"
            ),
        }
    }
    for failed in &tidying.failed {
        log::warn!(
            "the cache {} could not be tidied: {}",
            failed.path.display(),
            failed.error
        );
    }
}

#[cfg(test)]
mod untidied_tests {
    use super::untidied_line;

    #[tokio::test]
    async fn a_panicked_tidying_is_logged_without_its_message() {
        let ended = tokio::task::spawn_blocking(|| -> () { panic!("canary-1384-secret") })
            .await
            .expect_err("the task panics");
        let line = untidied_line(std::path::Path::new("/cache"), &ended);
        assert!(!line.contains("canary-1384-secret"), "{line}");
        assert_eq!(
            line,
            "the cache folder /cache was not tidied: the tidying panicked"
        );
    }
}

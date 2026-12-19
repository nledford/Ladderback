# Decision 250: Whose repository caches may a daemon's start remove?

**Only its own. Each data folder claims the repository caches its workers use, with a file in the repository's folder of the cache that holds the data folder's path, and the tidying at start ([decision 61](61-tidying-the-workers-cache-at-start.md)) removes the cache of a repository no entry records only once no data folder that still exists claims it but its own. A cache no data folder claims, made by a build from before claims, is kept for 30 days after a tidying first finds it, then removed** (recorded 2026-12-19, §4.1; [#2535](https://github.com/nledford/Ladderback/issues/2535)).

It amends decision 61's first point, a repository no entry records, and its point on two daemons sharing one cache folder. The rest of decision 61 stands: spare slots, unfinished files, locks, links and the log.

## Why

- **The cache folder is not the data folder's.** It comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from the data, config and state folders. A second Ladderback of the same user on a data folder of its own (a trial, a rollback test, `ladderback serve` from a checkout beside the installed service) shares the cache folder and records none of the first one's repositories, so its start removed every idle cache of the first one. On 2026-12-19 a rollback test started on a copy of the hub's data folder removed the hub's 39 GB cache of its NAS repository; the hub's next backup read it again over the network.
- **A claim names a data folder by its path, its links resolved.** A copy of a data folder holds the same machine ID ([decision 144](144-a-copied-data-folder-stops-maintaining.md)) and any file the original holds, so no identity kept in the data folder tells the two apart; their paths do. A claim's file is named by the 64-bit FNV-1a hash of the path, which every build computes the same, and holds the path itself.
- **A data folder that is gone claims nothing.** A claim whose path no longer exists is a data folder that was removed or moved: it keeps no cache. A moved data folder claims the caches its entries record again at its next start, so moving one costs no cache.
- **Claims are made at start and when a worker takes a slot.** At start for the repositories the entries record, those an earlier build made included; at a slot for a repository added since. So a cache a daemon uses is claimed before another's start can find it.
- **Two data folders can share one repository's cache.** Both claim it, rustic reads the same cache whoever wrote it, and the slots' locks keep their workers apart as before ([decision 59](59-where-the-workers-keep-rustics-cache.md)). Each that stops recording the repository lets go of its claim at its next start, and the last one removes the cache.

## Decided

1. **Where.** `<cache folder>/<repository ID>/owners/<16 hex digits>`, holding the data folder's path, written whole under another name and then renamed, so no tidying reads half a path. Every folder made on the way is 0700, like a slot's.
2. **At start, for each repository folder of the cache.** A repository an entry records: claimed. While an entry records no ID: nothing is removed as no entry's, as before. Otherwise, another data folder that exists claims it (or a claim that can't be read may): kept, its own claim let go of. Only its own claim, or claims of data folders that are gone: removed as decision 61 says, the claims going with the last slot. No claim at all: kept, and dated by a file `unclaimed` the first time; removed 30 days after that date, with its own log line.
3. **What is kept still loses its spare slots and old unfinished files,** another data folder's cache included: both are guarded by the slots' locks, as when two daemons recorded one repository before.
4. **A link is never followed:** a claims' folder or an `unclaimed` file that is a link counts as none, and nothing is written or removed through it.

## Cost

- **A build from before claims, beside this one,** still removes this build's caches it doesn't record: it can't be fixed. One running beside this build for 30 days loses its idle caches to this build's next start after that.
- **A repository a daemon stopped recording before it moved to this build** keeps its cache 30 days longer than it did, since its claim was never made.
- **A data folder on a disk that isn't mounted** counts as gone: another data folder's start may then remove a cache both used, and the first one's next job reads it again.
- **Two data folder paths with the same 64-bit hash** would share a claim; with the few data folders that share a cache folder, the chance is negligible.

## Considered and rejected

- **A cache folder per data folder,** named by the data folder's machine ID. A copy of a data folder has the same machine ID, as the rollback test that removed the hub's cache did, so it fixes nothing there; and the caches already in place would need moving or would be left behind.
- **Keeping it a known limit,** with `just try` isolating the cache folder (it already does) and the guide warning. A trial beside the installed service is a common path, and its cost is a cold cache of tens of GB.

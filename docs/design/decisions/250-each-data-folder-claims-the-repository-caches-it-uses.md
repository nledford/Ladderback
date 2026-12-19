# Decision 250: Whose repository caches may a daemon's start remove?

**Only its own. Each data folder claims the repository caches its workers use, with a file in the repository's folder of the cache that holds the data folder's agent ID and path, renewed at each start and each slot a worker takes. The tidying at start ([decision 61](61-tidying-the-workers-cache-at-start.md)) removes the cache of a repository no entry records only once no other data folder claims it: none that still exists, and none that renewed its claim in the last 30 days. A cache no data folder claims, made by a build from before claims, is kept for 30 days after a tidying first finds it, then removed** (recorded 2026-12-19, §4.1; [#2535](https://github.com/nledford/Ladderback/issues/2535)).

It amends decision 61's first point, a repository no entry records, and its point on two daemons sharing one cache folder. The rest of decision 61 stands: spare slots, unfinished files, locks, links and the log.

## Why

- **The cache folder is not the data folder's.** It comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from the data, config and state folders. A second Ladderback of the same user on a data folder of its own (a trial, a rollback test, `ladderback serve` from a checkout beside the installed service) shares the cache folder and records none of the first one's repositories, so its start removed every idle cache of the first one. On 2026-12-19 a rollback test started on a copy of the hub's data folder removed the hub's 39 GB cache of its NAS repository; the hub's next backup read it again over the network.
- **A claim names a data folder by its agent ID and its path, links resolved.** A copy of a data folder holds the same agent ID ([decision 144](144-a-copied-data-folder-stops-maintaining.md)), so the ID alone doesn't tell the two apart; their paths do. Two containers with the same layout sharing one cache volume have the same path, so the path alone doesn't either; their agent IDs do. A claim's file is named by the 64-bit FNV-1a hash of both, which every build computes the same, and holds both.
- **A data folder this one can't see may still run.** A container and its host sharing a cache folder each see the other's path as missing. So a claim whose path is missing keeps its cache until 30 days after its last renewal, and only then counts as a data folder that was removed or moved.
- **A claim made at a path that now leads to this data folder is its own,** when it holds this data folder's agent ID: a data folder moved and linked back from its old path finds the claims it made there.
- **Claims are made, or renewed, at start and when a worker takes a slot.** At start for the repositories the entries record, those an earlier build made included; at a slot for a repository added since. So a cache a daemon uses is claimed before another's start can find it.
- **Two data folders can share one repository's cache.** Both claim it, rustic reads the same cache whoever wrote it, and the slots' locks keep their workers apart as before ([decision 59](59-where-the-workers-keep-rustics-cache.md)). Each that stops recording the repository lets go of its claim at its next start, and the last one removes the cache.

## Decided

1. **Where.** `<cache folder>/<repository ID>/owners/<16 hex digits>`, holding the agent ID, a line break and the data folder's path, written whole under another name and then renamed, so no tidying reads half a claim. Every folder made on the way is 0700, like a slot's. A claim that can't be written is tried once more, its claims' folder made again: another start may have removed the cache between the folder's making and the claim's writing.
2. **At start, for each repository folder of the cache.** A repository an entry records: claimed. While an entry records no ID: nothing is removed as no entry's, as before. Otherwise, another data folder claims it (one that exists, one renewed in the last 30 days, or a claim that can't be read or holds no agent ID and path): kept, its own claims let go of. Only its own claims, or claims of data folders gone for 30 days: removed as decision 61 says, the claims going with the last slot. No claim at all: kept, and dated by a file `unclaimed` the first time; removed 30 days after that date, with its own log line.
3. **What is kept still loses its spare slots and old unfinished files,** another data folder's cache included: both are guarded by the slots' locks, as when two daemons recorded one repository before.
4. **A link is never followed:** nothing is written or removed through a claims' folder that is a link, and claiming through one is a failure the log names. An `unclaimed` that is a link or a folder dates nothing: the cache is kept, and the log names it.

## Cost

- **A build from before claims, beside this one,** still removes this build's caches it doesn't record: it can't be fixed. One running beside this build for 30 days loses its idle caches to this build's next start after that.
- **A repository a daemon stopped recording before it moved to this build** keeps its cache 30 days longer than it did, since its claim was never made.
- **A data folder no daemon runs any more** keeps its caches until the folder is removed, and 30 days after; the user removes the folder, or the caches.
- **A data folder moved away, with a new one made at its old path,** keeps the caches it claimed there: the new one has an agent ID of its own, so its start keeps them as another's, and the moved one's as a data folder that exists. They stay until one of the two is removed; no cache is lost.
- **A data folder on a disk that isn't mounted for 30 days** counts as gone: another data folder's start may then remove a cache both used, and the first one's next job reads it again.
- **A start whose clock runs behind** dates a cache found unclaimed early, and one whose clock runs ahead takes a claim for older than it is: either removes a cache sooner than 30 days.
- **Two claims with the same 64-bit hash** would be one; with the few data folders that share a cache folder, the chance is negligible.

## Considered and rejected

- **A cache folder per data folder,** named by the data folder's machine ID. A copy of a data folder has the same machine ID, as the rollback test that removed the hub's cache did, so it fixes nothing there; and the caches already in place would need moving or would be left behind.
- **Keeping it a known limit,** with `just try` isolating the cache folder (it already does) and the guide warning. A trial beside the installed service is a common path, and its cost is a cold cache of tens of GB.

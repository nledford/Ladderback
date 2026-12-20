# Decision 250: Whose repository caches may a daemon's start remove?

**Only its own. Each data folder claims the repository caches its workers use, with a file in the repository's folder of the cache that holds the data folder's agent ID, device and inode, and path, renewed at each start, each slot a worker takes, and every hour the daemon runs. The tidying at start ([decision 61](61-tidying-the-workers-cache-at-start.md)) removes the cache of a repository no entry records only once no other data folder claims it: none that still exists, and none that renewed its claim in the last 30 days. A cache no data folder claims, made by a build from before claims, is kept for 30 days after a tidying first finds it, then removed** (recorded 2026-12-19, §4.1; [#2535](https://github.com/nledford/Ladderback/issues/2535)).

It amends decision 61's first point, a repository no entry records, and its point on two daemons sharing one cache folder. The rest of decision 61 stands: spare slots, unfinished files, locks, links and the log.

## Why

- **The cache folder is not the data folder's.** It comes from `XDG_CACHE_HOME` or `LADDERBACK_CACHE_DIR`, apart from the data, config and state folders. A second Ladderback of the same user on a data folder of its own (a trial, a rollback test, `ladderback serve` from a checkout beside the installed service) shares the cache folder and records none of the first one's repositories, so its start removed every idle cache of the first one. On 2026-12-19 a rollback test started on a copy of the hub's data folder removed the hub's 39 GB cache of its NAS repository; the hub's next backup read it again over the network.
- **A claim names a data folder by its agent ID and its path, links resolved.** A copy of a data folder holds the same agent ID ([decision 144](144-a-copied-data-folder-stops-maintaining.md)), so the ID alone doesn't tell the two apart; their paths do. Two containers with the same layout sharing one cache volume have the same path, so the path alone doesn't either; their agent IDs do. A copied volume in another container has both the same: the folder's inode tells it apart, and a rename keeps it.
- **The device number doesn't count.** It can change across a reboot or a remount (a btrfs subvolume, a network mount, an external disk), and the folder's own claims would then read as another's. A claim's file is named by the 64-bit FNV-1a hash of the agent ID, the inode and the path, which every build computes the same; it holds them, with the device for whoever reads it.
- **A data folder this one can't see may still run.** A container and its host sharing a cache folder each see the other's path as missing. So a claim whose path is missing keeps its cache until 30 days after its last renewal, and only then counts as a data folder that was removed or moved.
- **A claim made at a path that now leads to this data folder is its own,** when it holds this data folder's agent ID and inode: a data folder moved and linked back from its old path finds the claims it made there.
- **Claims are made, or renewed, at start, when a worker takes a slot, and hourly.** At start for the repositories the entries record, those an earlier build made included; at a slot for a repository added since. So a cache a daemon uses is claimed before another's start can find it. Every hour the running daemon renews its claims on the recorded repositories' caches, so one whose repositories take no slot for 30 days isn't taken for gone. The hour is counted on a clock that stops while the machine sleeps: a machine that slept renews within its first hour awake.
- **Two data folders can share one repository's cache.** Both claim it, rustic reads the same cache whoever wrote it, and the slots' locks keep their workers apart as before ([decision 59](59-where-the-workers-keep-rustics-cache.md)). Each that stops recording the repository lets go of its claim at its next start, and the last one removes the cache.

## Decided

1. **Where.** `<cache folder>/<repository ID>/owners/<16 hex digits>`, holding the agent ID, the folder's `<device>:<inode>` and its path, one a line. It is written whole under a name of its own for each write (made new, never through a link) and then renamed, so no tidying reads half a claim and two writes at once don't meet; a claim that doesn't hold what this data folder would write is written again, not only renewed. Every folder made on the way is 0700, like a slot's. A claim that can't be written is tried once more, its claims' folder made again: another start may have removed the cache between the folder's making and the claim's writing.
2. **At start, for each repository folder of the cache.** A repository an entry records: claimed. While an entry records no ID: nothing is removed as no entry's, as before. Otherwise, another data folder claims it (one whose path exists or can't be looked at, one renewed in the last 30 days, or a claim that can't be read or holds no agent ID and path): kept, its own claims let go of. Only its own claims, or claims of data folders gone for 30 days: removed as decision 61 says, the claims going with the last slot. No claim at all: kept, and dated by a file `unclaimed` the first time; removed 30 days after that date, with its own log line.
3. **A gone data folder's claim is checked once more** after the cache's free slots are locked and before any goes: one renewed meanwhile keeps the whole cache but its spare slots.
4. **The start doesn't wait on the tidying for more than a minute.** A claim naming a path that hangs, as a dead network mount, can hold it up; the daemon starts, says so, and the tidying goes on beside its workers. It still removes only a slot whose lock it holds, and says in the log what it removed when it ends. The races that leaves are in Cost.
5. **What is kept still loses its spare slots and old unfinished files,** another data folder's cache included: both are guarded by the slots' locks, as when two daemons recorded one repository before.
6. **A link is never followed:** nothing is written or removed through a claims' folder that is a link, and claiming through one is a failure the log names. An `unclaimed` that is a link or a folder dates nothing: the cache is kept, and the log names it.

## Cost

- **A build from before claims, beside this one,** still removes this build's caches it doesn't record: it can't be fixed. One running beside this build for 30 days loses its idle caches to this build's next start after that.
- **A repository a daemon stopped recording before it moved to this build** keeps its cache 30 days longer than it did, since its claim was never made.
- **A data folder no daemon runs any more** keeps its caches until the folder is removed, and 30 days after; the user removes the folder, or the caches.
- **A container's data folder path that also exists on its host** (or the reverse) keeps the container's caches after the container is gone, as long as the path exists where the other daemon looks.
- **Taking a new agent ID** ([decision 144](144-a-copied-data-folder-stops-maintaining.md)) makes the claims made under the old ID another data folder's: their caches stay until that folder's path is gone for 30 days. It is a deliberate, rare action; removing the old claims by hand frees them.
- **A data folder moved to another file system** gets a new inode: the claims it made at its old path stay another's, and their caches stay while that path exists.
- **Copies of a data folder at a mount root can share an inode** (every btrfs subvolume's root is inode 256): two such copies with the same agent ID at the same path, sharing a cache folder, are one data folder to the claims.
- **A tidying still running after the start's minute** races the workers. No data is at risk, since a slot is removed only under its lock, but a warm cache can be lost:
  - a job that took slot 0 while the tidying walked it is moved to another slot;
  - a slot handed out but not yet locked can be removed as spare;
  - a repository added during the tidying can lose its free slots and its fresh claim.

  The same holds for two daemons starting together, and for a tidying that removes a cache while a claim on it is made or renewed: each decides on what it found a moment before. A lock on a repository's cache, held while its claims are read and while it is removed, would close these ([#2544](https://github.com/nledford/Ladderback/issues/2544)).
- **A repository folder whose slots can't all be listed** keeps its claims, and the log names it: a slot that wasn't listed may be in use.
- **A data folder moved away, with a new one made at its old path,** keeps the caches it claimed there: the new one has an agent ID of its own, so its start keeps them as another's, and the moved one's as a data folder that exists. They stay until one of the two is removed; no cache is lost.
- **A data folder on a disk that isn't mounted for 30 days** counts as gone: another data folder's start may then remove a cache both used, and the first one's next job reads it again.
- **A start whose clock runs behind** dates a cache found unclaimed early, and one whose clock runs ahead takes a claim for older than it is: either removes a cache sooner than 30 days.
- **Two claims with the same 64-bit hash** would be one; with the few data folders that share a cache folder, the chance is negligible.

## Considered and rejected

- **A cache folder per data folder,** named by the data folder's machine ID. A copy of a data folder has the same machine ID, as the rollback test that removed the hub's cache did, so it fixes nothing there; and the caches already in place would need moving or would be left behind.
- **Keeping it a known limit,** with `just try` isolating the cache folder (it already does) and the guide warning. A trial beside the installed service is a common path, and its cost is a cold cache of tens of GB.

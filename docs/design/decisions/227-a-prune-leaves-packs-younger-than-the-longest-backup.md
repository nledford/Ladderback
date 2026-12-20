# Decision 227: How young a pack does a prune leave alone?

**Amended by decision 257** (2026-12-20, #2185): the budget a backup runs with follows the `keep-delete` its repository is pruned with, and each prune's `keep-pack` follows the longest budget its own `keep-delete` allows, the shorter of it and 6 days, plus the margin; `every_backup_budget` is gone ([decision 257](257-a-backups-deadline-follows-the-keep-delete-its-repository-is-pruned-with.md)).

**Every prune and prune preview runs with rustic's `keep-pack` at the longest budget any backup runs with, plus the prune margin's fixed hour: 23 h today** (recorded 2026-12-14; #2186). The value is decided in `domain` (`KeepPack`), derived from the same budget the plan runner gives every backup (`every_backup_budget`), and carried to the worker in the prune's job spec, which refuses a shorter one or none.

## Why

- **I3 had a second race.** rustic indexes a running backup's packs every 5 minutes, before the snapshot that uses them exists. A prune that runs meanwhile finds them unused and marks them, and the snapshot then waits up to about two weeks for recovery ([background.md §2.2](../background.md#22-why-lock-free-matters)). A prune started by hand during this machine's own backup, and a rustic CLI backup, are held by nothing.
- **The budget alone isn't enough.** A backup may write its snapshot as its deadline passes, and clocks run a little apart. The 1 h margin that covers these for the deadline (I3) covers them here too.
- **Planning time is judged from its start.** rustic fixes the time it measures `keep-pack` from only after it has listed the snapshots and walked their trees, which on a large repository or a slow backend can outlast the margin. The worker notes the time before planning and looks for an indexed pack written between that time less `keep-pack` and the plan's end less the `keep-pack` it planned with. Finding one, it plans again with `keep-pack` raised by twice the planning's length; finding one again, the prune fails and marks nothing.
- **Clocks are compared across machines.** A pack's time is the backing-up machine's clock and the plan's time the pruning machine's. [Decision 166](166-the-hub-holds-a-prune-while-another-machine-backs-up.md) refused that comparison for a filter that would hold fewer prunes; here a clock apart only moves the window, and the margin covers an hour of difference.

## Consequences

- **Space comes back later.** A prune leaves an unused pack younger than 23 h for the next prune to mark, a week later on a weekly schedule, and a prune `keep-delete` after that mark deletes it: about one prune interval later than before.
- **A prune reads the index files once more** after planning, to look for a pack written in planning's gap; from rustic's cache when it has one. **Many prunes plan twice:** the gap is as long as planning, so any pack written in the span of planning's length one `keep-pack` before it sends the prune back to plan again; on a busy, large repository with a long planning that is most prunes. A planning that grows longer than twice the one before it, with a pack in each gap, fails the prune with `operation-failed`.
- **#2185 raises it.** When a backup's budget follows its repository's `keep-delete`, `keep-pack` follows the same budget in the same change. [Decision 257](257-a-backups-deadline-follows-the-keep-delete-its-repository-is-pruned-with.md) made it the shorter of the prune's `keep-delete` and 6 days.
- **The review counts only what is marked now.** Young unused packs a prune leaves aren't counted as marked; slice 2 of #2186 says that they are left for the next prune.
- **A spec from an older daemon is refused.** It names no `keep-pack`; the prune fails with `invalid-job-spec` and deletes nothing, and the next one, from the restarted daemon, runs.

## Known limits

- **Packs not yet indexed.** rustic reads the index before planning and lists the packs only after it, and gives a pack in no index file the plan's own time, so a running backup's packs from up to 5 minutes before planning began until the listing, about 5 minutes plus planning's length, are judged unused, and a prune that rewrites the index still marks them. The backup lists them again unmarked; only a backing-up clock ahead of the pruning one lets the marked entry win.
- **A backup run again (I8)** reuses the earlier run's packs, which may by then be older than `keep-pack`.
- **A recent large forget** leaves young unused space that still counts toward `max-unused`, so a prune may repack old, partly used packs without freeing the young space.

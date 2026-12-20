# Decision 257: Which `keep-delete` does a backup's deadline follow?

**The one its repository is pruned with, when this machine is the only one that may prune it until the deadline: the shorter of its scheduled prune's `keep-delete` and the 6 days a prune a person starts keeps. Otherwise rustic's 23 hours. Each prune's `keep-pack` follows the longest budget its own `keep-delete` lets a backup run with** (recorded 2026-12-20; #2185; §7.3, the long-backup guard's first and third layers; I3).

## Decided

1. **Judged at the turn.** A backup's pruner is judged as it takes its turn in the queue, not as it is built: the entry is read anew, so maintenance moved, a lease that ended or an entry removed while it waited counts. The backup use case in `app` (`RunOperation`, through `WhoPrunes`) judges it, so the scenarios drive the wiring the daemon runs.
2. **Pruned here.** A backup takes its repository's `keep-delete` only when all of these hold:
   - the entry asks this machine to maintain it (`maintenance = "local"`);
   - the machine runs the maintenance its configuration asks for (not a copied data folder, [decision 144](144-a-copied-data-folder-stops-maintaining.md));
   - no listing of the repository showed another agent's snapshots of the last 30 days ([decision 62](62-another-agents-recent-snapshots-come-from-another-machine.md), as [decision 156](156-an-agent-knows-others-snapshots-from-its-last-listing.md) keeps them), which a second owner would make;
   - paired with a hub, it holds a live lease on the repository ([decision 151](151-a-paired-machine-maintains-only-under-its-hubs-lease.md)) and the backup leans on it (point 4);
   - serving as the hub, the hub holds its own lease in its ownership registry, live and not past its expiry, with no recovery hold ([decision 207](207-the-hubs-own-maintenance-claims-in-its-lease-registry.md)): a lease it would be granted isn't enough, as a machine may be granted it first.
3. **The shorter of two.** A scheduled prune keeps what it marks for its entry's `keep-delete`, and a prune a person starts for the default 6 days ([decision 184](184-maintenance-runs-on-its-own-schedule.md), point 1). A backup takes the shorter, so a scheduled `keep-delete` of 10 days still gives 6 days less the margin.
4. **A lease bounds the deadline from its end.** Under a lease, the deadline is the earlier of the index read plus the budget and the lease's end plus rustic's 23 hours less the margin: once the lease ends, the hub may grant the repository to a machine that prunes it with rustic's `keep-delete`. The lease's end is read on this machine's wall clock, moved back by as much as that clock was set back since the lease was taken. While the backup runs it leans on the lease: no sync releases it, as a running maintenance already keeps it, and none of its later prunes is held by it. A lease whose release a sync has begun lends no budget.
5. **Anyone else.** Any other backup assumes rustic's 23 hours, as every backup did before. A grant carries no `keep-delete` yet, so a hub-owned repository's agents take it too.
6. **`keep-pack`.** A prune keeps every pack younger than the budget a backup takes under the prune's own `keep-delete`, plus the margin's hour: the shorter of that `keep-delete` and 6 days. The worker refuses a shorter one ([decision 227](227-a-prune-leaves-packs-younger-than-the-longest-backup.md)).

## Why I3 holds

- **The prune that deletes is the one that counts.** A pack a backup's index points to is deleted only by a prune at least its own `keep-delete` after the mark, so a backup is safe while no prune that may run before its deadline has a shorter `keep-delete` than the one its budget came from.
- **This machine's prunes.** A scheduled prune waits, and is then skipped, while this machine backs up to its repository (decision 184, point 5), so a lowered `keep-delete` reaches no backup that started under the old one. A prune a person starts keeps 6 days, never shorter than any budget here.
- **Another machine's prunes.** Paired, none may prune before the lease ends: the hub grants the repository to no one else while it binds, and the backup's lean keeps this machine from releasing it. From its end, the deadline leaves rustic's 23 hours, the shortest `keep-delete` any prune runs with. On the hub, its own lease gives the same. A standalone machine has no lease; a listing that saw another agent's recent snapshots keeps it at rustic's budget.

## Consequences

- **Space comes back later.** At the defaults, an unused pack younger than 6 days is left for the next prune to mark, so a weekly prune frees it about two weeks after it stopped being used, rather than one.
- **A first backup of a large folder can finish,** if it takes less than 6 days less the margin, and on a paired machine if its lease has that long to run plus 22 hours.
- **A held-back release isn't sent later.** The sync that holds it takes the hub's answer, which no longer lists a repository the configuration doesn't ask for, so the lease runs out at the hub on its own, as one a running maintenance kept does; the hub can grant it once it has (I1).
- **An upgrade can refuse a prune once.** A prune spec from a daemon older than this decision, whose `keep-pack` is 23 hours beside a longer `keep-delete`, run by a newer `ladderback worker`, is refused with `invalid-job-spec`: the safe direction. The next prune, from the new daemon, runs.

## Known limits

- **The margin is the fixed hour.** No prune's length is recorded yet (#1779).
- **Two standalone owners nobody listed.** A standalone machine lists a repository only when a person or a prune asks for its snapshots, so a second owner that hasn't backed up in the last 30 days, or a repository never listed, still gives the long budget. I1's standalone warning (`maintenance-other-hosts`) is all that tells of it.
- **A daemon that stops mid-backup.** A lean lives in the daemon's memory. A daemon that stops ends its backups' operations as failed at its next start. A worker that outlived it, if one can, would be counted by no scheduled prune's wait, as before this decision, but now with up to 6 days of budget.
- **A grant's `keep-delete`.** `RepoGrants` doesn't carry one, so on a hub-owned repository the other agents keep rustic's 23 hours until it does.

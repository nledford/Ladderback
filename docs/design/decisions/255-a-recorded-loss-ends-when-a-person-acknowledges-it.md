# Decision 255: Which repository conditions does a person end, and which does evidence end?

**A condition of the repository's current state ends only on evidence; a recorded loss, which no evidence can undo, ends when a person acknowledges the loss they were shown. Two conditions join decision 231's list: `snapshots-removed-elsewhere`, raised by the repository's maintenance owner when Ladderback's snapshots disappear and no Ladderback forget or rewrite selected them (#2181), and `restic-writing`, raised while the newest judgment of a scheduled prune found restic writing to the repository, and ended by a later judgment that finds it quiet (#2446). Coverage is unchanged. Amends [decision 231](231-repository-damage-is-its-own-answer-beside-coverage.md), points 1, 2, 4 and 5** (recorded 2026-12-19, the maintainer's calls on #2181 and #2446; the names, the tenure's start, `LocksUnchecked` and the cap of 1,000 decided by the maintainer 2026-12-20).

## Why

- **Snapshots removed by another program went unseen.** On 2026-12-11 a hand `rustic forget` with no host filter applied one machine's retention to every machine's snapshots in a shared repository, and Ladderback showed the same green status before and after (#2166). The person learns of such a loss only when a restore finds the history gone.
- **Only the maintenance owner can tell.** Under I1 it runs every forget Ladderback makes, so it alone knows which removals were Ladderback's. Another machine can't tell the owner's forget from a foreign one.
- **A loss isn't a state a check can clear.** Decision 231 lets nothing dismiss a condition, since an incomplete index lasts until a check finds it whole. A removed snapshot stays removed: with no acknowledgment, the condition would never end, and a mark that never ends teaches people to ignore it.
- **A refused prune said so only in history.** A scheduled prune refused because restic is active (#2391, #2398) leaves a failed row and a `prune.failed` notification for each refused run. Between them, nothing on the machine's status or the repository's row says that its prunes stay refused while restic writes.

## Decided: how conditions end

1. **Two ways.** A condition of the repository's current state (`index-incomplete`, `restic-writing`) ends only on evidence, as decision 231's point 4 says for its own. A recorded loss (`snapshots-removed-elsewhere`) ends when a person acknowledges it, and nothing else ends it. This replaces decision 231's "nothing dismisses a condition" in point 1. The machine needs attention while its list isn't empty, whatever its coverage says: a reader that takes no coverage reason for health reads the list too (I11, decision 223).

## Decided: snapshots removed elsewhere (#2181)

2. **Who judges.** Only the repository's maintenance owner, during its current tenure: a standalone machine with `maintenance = "local"` from its first listing, a paired machine from the lease it holds, and the hub under its own claim ([decision 207](207-the-hubs-own-maintenance-claims-in-its-lease-registry.md)). Every other machine raises nothing.
3. **What it watches.** Every snapshot carrying Ladderback's machine and plan tags, from any machine, seen in a listing since its tenure began. An untagged snapshot is the person's, and is never watched (I6). A listing is whole and holds at most `MAX_LISTED_SNAPSHOTS`, or it fails, so the watched set is bounded by it.
4. **Ladderback's own removals** are the IDs a forget or a rewrite selected, recorded before the worker deletes anything, so a forget stopped partway (`maintenance-partial`), or a crash during one, never raises the condition. A selection stops counting for an ID once a listing that began after that forget or rewrite ended still shows it: a forget canceled or crashed before its delete exempts nothing for good.
5. **Raising it.** A listing that lacks a watched ID Ladderback didn't select raises `snapshots-removed-elsewhere`, with the count, each machine and plan the snapshots belonged to, and when each loss was first seen. Its words say what to do: stop the other program, and why the rustic or restic CLI mustn't maintain a shared repository, linking the guide's entry on prevention (append-only storage, protected snapshots; #2166). Ladderback can't bring back what was removed.
6. **One condition per repository.** A loss seen while the condition stands joins it. It is announced as decision 231's point 2 says, once per repository and condition: a loss that joins a standing condition isn't announced again, and one seen after an acknowledgment ended it is.
7. **Acknowledging it.** A person acknowledges it on the repository's Snapshots page, on the owner, in a signed-in session; neither an API token nor MCP may, since an acknowledgment says a person saw the loss. MCP and the status summary read it. The acknowledgment carries the losses the page showed, and covers only those: a loss seen after the page was read stays raised. An acknowledged loss stays a line in the repository's history.
8. **A cap on what waits.** Losses awaiting acknowledgment are kept as IDs up to 1,000; beyond that, only their counts, by machine and plan, and the condition says that it names the rest by count alone. Nothing is dropped silently.
9. **What is stored.** This condition can't be derived from the operation log, since a listing isn't kept. The owner stores each watched ID with its machine and plan, the tags it can't read once the snapshot is gone; each forget's and rewrite's selection; each loss awaiting acknowledgment, with when it was first seen; and the acknowledged history. That amends decision 231's point 5, "deriving, not storing", for this condition.

## Decided: restic writing (#2446)

10. **The judgment is stored.** Each scheduled prune's assessment judges restic (`restic_activity`, #2173) before the lease and other checks, and stores that judgment for the repository, with when the assessment began and ended, whatever became of the prune after it. A prune a person starts stores nothing: its refusal is the answer to their request. That amends decision 231's point 5 for this condition, as point 9 does.
11. **Raising and ending it.** It stands while the repository's newest stored judgment is `Active`. It ends when an assessment that began after the newest `Active` one ended stores `Quiet`: no fresh restic lock and no recent restic snapshot, as `restic_activity` decides. `LocksUnchecked` ends nothing, since it found nothing about the locks. Judgments match the repository by the ID its entry records, or, for an entry that records none, by its alias, as decision 231's point 3 says.
12. **Where it shows.** Only while this machine's maintenance of the repository is `local`, since it is about this machine's prunes; `clears-here` is then true by decision 231's rule. Its words say that the repository's scheduled prunes are refused while restic writes to it, and that a later scheduled prune ends the condition once restic stops. Where the locks can't be read (a REST server, rclone), once restic's last snapshot is past the window its words say that the prunes run again, but that Ladderback can't see restic's locks there, so it can't tell whether restic still writes.

## Decided: on the hub

13. **The upward relay.** The hub, as an owner, judges every machine's snapshots like any other owner. When a paired machine owns the repository, its report carries its `repository-attention` list by repository ID, `snapshots-removed-elsewhere` and `restic-writing` alike, and the hub shows each condition once per repository, never once per affected machine. That relay is not built yet (#2545).

## Alternatives rejected

- **The owner watches only its own plans' snapshots:** misses the machines that actually lost snapshots in the incident, and a hub owner with no plans of its own sees nothing.
- **Every machine watches its own plans:** a machine that isn't the owner can't tell the owner's forget from a foreign one, and two standalone machines sharing a folder have no hub to relay the owner's selections.
- **Watching the owner's own backups from the operation log too:** a forget that stopped before the upgrade recorded no selection, and a removal another owner selected is in that owner's log, so both would raise false alarms.
- **Prevention instead of detection** (`delete-never` on Ladderback's snapshots, the repository's append-only mode): restic ignores both, unmarking a snapshot changes its ID, and append-only blocks the owner's own forget. It becomes a guide entry under #2166.
- **Ending a loss on a check, like the other conditions:** no check can find the removed snapshots again, so it would never end.
- **Deriving `restic-writing` from the operation log:** a prune refused for the lease after its judgment stores nothing, so on a paired machine without a lease the condition would never end.
- **Ending `restic-writing` on `LocksUnchecked`,** since the prune goes ahead anyway: on a REST server or rclone the condition otherwise never ends once raised. Its cost is that a prune that ran without knowing whether restic writes goes back to being said only in history, the gap #2446 closes. Rejected by the maintainer, 2026-12-20.

## Known limits

- **A removal before the tenure's first listing** isn't seen, and neither is one made before the upgrade's first listing.
- **Another machine's snapshot** made and removed between two of the owner's listings isn't seen.
- **Until the upward relay is built** (#2545), a machine that isn't the owner shows nothing of a loss, and the hub's card for another machine shows neither condition, #2446's own acceptance included.
- **A restored or re-created state database** forgets the watched IDs, the acknowledgments and the judgments together, so the watch starts over from the next listing, with no false alarm.
- **Two machines both set to maintain one repository** without a hub break I1, which Ladderback can't see there: each reads the other's forgets as removals by another program, and its words blame the CLI.
- **On a backend whose locks can't be read,** `restic-writing` never ends once raised, unless the repository's maintenance here stops being `local`.
- **Between a refusal and the next scheduled prune** the condition stays, though restic may have stopped long before: a repository whose prunes run weekly can show it for a week after restic stops.

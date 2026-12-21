# Decision 255: Which repository conditions does a person end, and which does evidence end?

**A condition of the repository's current state ends only on evidence; a recorded loss, which no check can undo, ends when a person acknowledges the loss they were shown, or when the snapshot returns. Two conditions join decision 231's list: `snapshots-removed-elsewhere`, raised by the repository's maintenance owner when Ladderback's snapshots disappear and no Ladderback forget or rewrite selected them (#2181), and `restic-writing`, raised while the newest judgment of a scheduled prune found restic writing to the repository, and ended by a later judgment that finds it quiet (#2446). Coverage is unchanged. Amends [decision 231](231-repository-damage-is-its-own-answer-beside-coverage.md), points 1, 2, 4 and 5** (recorded 2026-12-19, the maintainer's calls on #2181 and #2446; the names, the tenure's start, and `LocksUnchecked` decided by the maintainer 2026-12-20; points 1 to 9 amended by the maintainer 2026-12-21, before anything of #2181 was built).

## Why

- **Snapshots removed by another program went unseen.** On 2026-12-11 a hand `rustic forget` with no host filter applied one machine's retention to every machine's snapshots in a shared repository, and Ladderback showed the same green status before and after (#2166). The person learns of such a loss only when a restore finds the history gone.
- **Only the maintenance owner can tell.** Under I1 it runs every forget Ladderback makes, so it alone knows which removals were Ladderback's. Another machine can't tell the owner's forget from a foreign one.
- **A loss isn't a state a check can clear.** Decision 231 lets nothing dismiss a condition, since an incomplete index lasts until a check finds it whole. A removed snapshot almost always stays removed: with no acknowledgment, the condition would never end, and a mark that never ends teaches people to ignore it.
- **A refused prune said so only in history.** A scheduled prune refused because restic is active (#2391, #2398) leaves a failed row and a `prune.failed` notification for each refused run. Between them, nothing on the machine's status or the repository's row says that its prunes stay refused while restic writes.

## Decided: how conditions end

1. **Two ways.** A condition of the repository's current state (`index-incomplete`, `restic-writing`) ends only on evidence, as decision 231's point 4 says for its own. A recorded loss (`snapshots-removed-elsewhere`) ends when a person acknowledges it, or when every snapshot it names is back (point 6), and nothing else ends it. This replaces decision 231's "nothing dismisses a condition" in point 1. The machine needs attention while its list isn't empty, whatever its coverage says: a reader that takes no coverage reason for health reads the list too (I11, decision 223).

## Decided: snapshots removed elsewhere (#2181)

2. **Who judges.** Only the repository's maintenance owner, during its current tenure: a standalone machine with `maintenance = "local"` from its first listing, a paired machine from the lease it holds, and the hub under its own claim ([decision 207](207-the-hubs-own-maintenance-claims-in-its-lease-registry.md)). Every other machine raises nothing.
   - **A lease that lapsed.** The next lease from the same hub continues the tenure when its epoch is exactly one more than the last: epochs only rise, so no other machine held one between. A gap in the epochs, another hub, or a hub that was recovered starts the watch over.
   - **A standalone tenure** ends when the configuration stops saying `local` for the repository, or records another ID for it.
   - **Starting over** drops the watched snapshots, never a recorded loss.
3. **What it watches.** Every snapshot carrying Ladderback's machine and plan tags, from any machine, seen in a listing since its tenure began. An untagged snapshot is the person's, and is never watched (I6); nor is one whose tags of a kind disagree, which names no owner. The worker reports the owner tags apart from the tags a listing may cut short, so a long tag list hides no owner. A listing is whole and holds at most `MAX_LISTED_SNAPSHOTS`, or it fails, so the watched set is bounded by it. Every listing the daemon runs is judged in one place, and an owner lists each repository at least once a day, with the wait after a failed listing that #2217 set.
4. **Ladderback's own removals** are the IDs a forget or a rewrite selected, recorded before the worker deletes anything, so a forget stopped partway (`maintenance-partial`), or a crash during one, never raises the condition. A selection stops counting for an ID once a listing that began after that forget or rewrite ended still shows it: a forget canceled or crashed before its delete exempts nothing for good. A forget or rewrite whose selection can't be recorded fails before it deletes anything.
5. **Raising it.** Two listings in a row that lack a watched ID Ladderback didn't select raise `snapshots-removed-elsewhere`; the owner runs the second at once. The condition gives the count, each machine and plan the snapshots belonged to, and when each loss was first seen.
   - **Order.** Listings are judged in the order they began: one that began before the last one judged is discarded, since a snapshot made between the two would look removed.
   - **A changed snapshot isn't a loss.** `rustic tag` and `repair snapshots` write a new file with a new ID, and keep the first ID in `original`. A missing ID whose `original` a listed snapshot shares is no loss.
   - **Its words** say to stop the other program, that a prune, Ladderback's own included, can make the loss permanent, and why the rustic or restic CLI mustn't maintain a shared repository, linking the guide's entry on prevention (#2166). Ladderback can't put a removed snapshot back yet (#2577).
6. **One condition per repository.** A loss seen while the condition stands joins it. It is announced as decision 231's point 2 says, and sent once to the notification channels, since the time to act is short: a loss that joins a standing condition isn't announced or sent again, and one seen after the condition ended is. A loss withdraws itself when a later listing shows its snapshot again, or one that shares its `original`, as after storage undeletes a file; the condition ends with its last loss.
7. **Acknowledging it.** A person acknowledges it on the repository's Snapshots page, in a signed-in session; neither an API token nor MCP may, since an acknowledgment says a person saw the loss. MCP and the status summary read the condition and its count. The machine that recorded a loss shows it and can acknowledge it, though it no longer maintains the repository: judging a removal needs ownership, having seen one doesn't. An acknowledged loss stays in the history on the Snapshots page; it isn't an operation.
8. **No cap, and an exact acknowledgment.** Every loss is kept as a row, never as a count alone: each was a watched snapshot, so listings bound them. The page shows them in pages, with totals by machine and plan. A repository's losses are numbered in the order they were raised, and an acknowledgment covers those up to the last number when the page was read: one raised later stays raised.
9. **What is stored.** This condition can't be derived from the operation log, since a listing isn't kept. That amends decision 231's point 5, "deriving, not storing", for this condition. The owner stores:
   - for each watched snapshot, what can't be read once it is gone: its ID, `original`, root tree ID, time, machine, plan, hostname and paths. The hostname names a machine that may be gone later; the tree ID lets #2577 put the snapshot back while its data still exists;
   - each forget's and rewrite's selection;
   - each loss, with its number, when it was first seen, and when it was acknowledged;
   - the tenure, and when the last listing judged began.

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
- **Ending a loss on a check, like the other conditions:** a check doesn't bring removed snapshots back, so it would almost never end.
- **Keeping 1,000 losses and counting the rest** (this decision until 2026-12-21): an acknowledgment can't say exactly which counted losses it covers, and a counted snapshot can't be put back.
- **Waiting for a signed removal log inside the repository** (#2047): it would survive a change of owner and a lost database, but depends on what each storage backend allows. The selections of point 4 can come from it later.
- **Holding prune while a loss waits:** Ladderback's own prune can make a loss permanent, but a hold has a use only once a snapshot can be put back, so #2577 decides both.
- **Deriving `restic-writing` from the operation log:** a prune refused for the lease after its judgment stores nothing, so on a paired machine without a lease the condition would never end.
- **Ending `restic-writing` on `LocksUnchecked`,** since the prune goes ahead anyway: on a REST server or rclone the condition otherwise never ends once raised. Its cost is that a prune that ran without knowing whether restic writes goes back to being said only in history, the gap #2446 closes. Rejected by the maintainer, 2026-12-20.

## Known limits

- **A removal before the tenure's first listing** isn't seen, and neither is one made before the upgrade's first listing.
- **Another machine's snapshot** made and removed between two of the owner's listings isn't seen.
- **Until the upward relay is built** (#2545), a machine that isn't the owner shows nothing of a loss, and the hub's card for another machine shows neither condition, #2446's own acceptance included.
- **A re-created state database** forgets the watched IDs, the acknowledgments and the judgments together, so the watch starts over from the next listing, with no false alarm. **One restored from an older copy** lacks the selections made since, so Ladderback's own forgets after that copy can be raised as losses; a person acknowledges them.
- **A `local` setting removed and put back while the daemon is down** isn't seen, so what another owner's forget removed meanwhile is raised as a loss.
- **A rewrite that leaves files out** keeps `original`, so the snapshot counts as changed, not removed.
- **Two machines both set to maintain one repository** without a hub break I1, which Ladderback can't see there: each reads the other's forgets as removals by another program, and its words blame the CLI.
- **On a backend whose locks can't be read,** `restic-writing` never ends once raised, unless the repository's maintenance here stops being `local`.
- **Between a refusal and the next scheduled prune** the condition stays, though restic may have stopped long before: a repository whose prunes run weekly can show it for a week after restic stops.

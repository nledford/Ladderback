# Decision 210: A paired machine says why its maintenance is paused, and the hub names who holds each claim it refuses

**A paired machine's maintenance standing on each repository it keeps is one of maintaining, under a live lease, paused for a reason, or not its own. The hub's `RepoGrants` carries its verdict on every claim of the report it answers that it didn't grant: `refused`, naming the holder's hostname when one machine, the hub included, holds the lease, or none when another machine uses the repository; or `deferred`, in its start window or before the claimant proves its lease. The machine keeps the last verdict with its leases, shows the reason in words on the repository list and the Snapshots page, and tells `repo.claim_rejected` once each time a claim enters a refusal, naming the holder in the event's `machine` field** (recorded 2026-12-06; #2046, slice 1a).

**Amended by [decision 213](213-a-machine-that-leaves-its-hub-holds-its-maintenance.md)** (2026-12-08, #2078): a machine that left its hub, paired again or not, is paused `held-after-leaving` on each repository it asks to maintain while its hold runs, before every other reason and a live lease, with `until` saying when the hold ends.

## Why

- **The pause said the wrong thing.** Decision 158 shows only that a paired machine holds no lease, and the Snapshots page promised maintenance would start "once the hub grants one". A claim the hub refuses because another machine holds the lease is never granted while that holds, so the promise was false and the person had no way to learn who maintains the repository.
- **One type for every place.** `MaintenanceStanding` is derived in the domain from the leases, the verdict and what the machine knows of itself, and the page, the repository list and the notification all read it. A new reason can't ship without its words: the web UI's match on it has no wildcard.
- **The first reason that holds is given**, in this order: not asked to maintain (`NotOurs`); a live lease (`Maintaining`); no recorded repository ID (`NoRecordedId`); held pending by the hub (`AwaitingApproval`); past the most one report names (`LeftOutOfReport`); a failing listing (`ListingFailing`, since its first failure), before the refusal it causes, since a failed listing reports another machine's snapshots (decision 156); the hub's `Refused` or `Deferred`; a lease that ran out (`LeaseExpired`); and otherwise `AwaitingGrant`, for no answer yet, `GrantsWithheld` or `epoch-lower`.
- **Verdicts ride the answer the machine already takes.** Granted still means named in `grants`, so I1's path and the `lease-entry` signatures are unchanged. The two new lists are required, with no default: a hub older than its machines is refused by them, and the release notes say to upgrade the hub first. Before 1.0 no shim is kept (decision 88's rule for meanings is met: no older peer can read the new meaning as the old).
- **A holder's name fits one frame.** The hostname is cut to 63 bytes at a character boundary, so a `RepoGrants` refusing every one of the 9 repositories a report page names stays under 4096 bytes; an answer to a paged report comes in pages of its own (#2213). The hub's pages show the full name.
- **Told once per refusal.** The verdicts are kept in their own table beside the leases, with a `told` flag, written with the leases and never by the watch that notes pauses (decision 158's race). The sync tells refusals right after it takes the hub's answer. A restart tells nothing again; a grant clears the verdict, so a later refusal is told again. A change of holder alone isn't a new refusal.
- **The way out.** A refusal names its holder and offers the existing "Stop maintaining from this machine" dialog, which sets the entry's maintenance to `none`. No page sets `hub`; the copy says it can be set.

## Consequences

- `GrantsPayload` gains `refused: [{ repo_id, held_by }]` and `deferred: [repo_id]`; a repository named twice across `grants`, `refused` and `deferred` is refused as a malformed answer.
- The repository list's `maintenance-paused-since` is replaced in place by `maintenance-standing` (`state`, `reason`, `held-by`, `since`, `until`).
- Migration `0016_machine_verdicts.sql` adds `machine_verdicts (repo_id, verdict, held_by, told)`.

## Known limits

- **The approval screen can't list what will pause** (item 4), since the hub keeps no pending machine's report, and **a listing while pending** (item 5) stays as it is: both wait for slice 3.

## Amended: the hub tells a refused claim (2026-12-08, #2046, slice 1b)

**The hub keeps each claim it refused in a machine's last report, with why (`held` by a named machine, or `shared`) and whether it told it, and its watch of its machines, every 30 seconds, tells `repo.claim_rejected` through the hub's own rules once each time a claim enters a refusal. The hub's event names the claimant in `machine`, the repository by the hub's own alias for it, else the first 8 digits of its ID, and the holder in a new `holder` field (`{holder}` in a template). The machine's own event moves its holder from `machine` to `holder` too**, so `machine` stays the machine a hub's event tells of (decision 122).

- **Two machines, two fields.** On the hub the event names both the machine that claimed and the one that holds the lease; one field can't carry both. 1a's `machine` key shipped in no release, so it changes with no shim.
- **Told is kept, not remembered.** A report replaces the machine's rows, and `told` carries over while the claim stays refused, whoever holds it, and while the hub puts the claim off for its own start window, recovery mode or recovery hold, which don't end what refused it; a grant, another deferral or a report without the claim clears it, so a later refusal is told again. A restart of the hub or of the machine tells nothing again.
- **Each refusal has a number.** A claim entering a refusal gets a number the hub never gives again, and the watch marks told only the numbers it told, so a refusal entered anew while the watch told the one before is still told.
- **Off the sync.** The watch tells, not the report that refuses, so a slow channel never delays a machine's grants. A refusal is marked told whether or not a rule sends it, as the Recovery Kit's views are; only a configuration that can't be read leaves it to the next watch.
- **Migration `0018_ownership_verdicts.sql`** adds `refused`, `held_by`, `told` and `refusal` to `ownership_reports`, and the table `ownership_refusal_numbers`.

Known limits: a refusal whose holder was removed from the hub since names no holder, so its message reads as the `shared` one; and a refusal told whose marking failed in the store is marked at the next watch without being told again, but a hub that stops before that tells it again after its start.

## Amended: the hub shows a machine's refused claims (2026-12-09, #2046, slice 1b)

**The hub's dashboard answers, with each machine, the claims of its last report the hub refused (`refused-claims`): the repository by the hub's own alias for it, else the first 8 digits of its ID, and why. A machine's card counts them under the term Maintenance ("2 claims refused"), only when there is one, and its page gives a warning for each, naming the machine that holds the lease, or saying other machines use the repository, and the way out on the machine itself.** This replaces the known limit that they showed only on the machine.

- **A removed holder keeps its lease.** Removing a machine from the hub doesn't end its lease, since it may still be pruning until it next connects (I1). A claim it holds names no holder; the page says a machine removed from the hub holds the lease, until when while it binds (its end plus the hour of grace), and reads the machines again then. Once that lease no longer binds, or passed to another machine, the page says what held when the machine last reported, which stays true until its next report. It never tells the person to remove the holder again.
- **Told when decided.** The hub tells its browsers `machine-claims` after each report whose transaction may set, keep or clear a refusal, recovery mode and the recovery hold included, before the answer is signed and even when a step after the transaction fails; the dashboard and the machine page read the machines again on it. Like every machine event, it reaches a session or a browser with sign-in off, never a token or an AI agent.
- **Short IDs when the configuration can't be read.** A hub whose `config.toml` can't be read names each repository by its short ID rather than hiding its machines.
- **Not attention.** A refused claim doesn't make its machine need attention (decision 198): its backups run. Choosing who maintains a repository from the hub is #1445, the later way out.

## Amended: a refusal is dated apart from the pause (2026-12-15, #2092)

**A machine keeps when its hub first refused each claim, and the Snapshots page says it beside since when maintenance is paused.** The pause can start earlier, when a lease runs out, so one date can't say both.

- **On the machine's clock.** The refusal is dated by when the machine sent the request it answered, not by the hub's signing time, so it reads on the same clock as the pause.
- **The first refusal.** A refusal the hub repeats keeps its first date; one after a grant or a deferral is dated anew. The pause and its 14-day `repo.maintenance_paused` keep their own date.
- **Stored.** Migration `0025_machine_verdict_refused_at.sql` makes `machine_verdicts (repo_id, verdict, held_by, told, refused_at)`, and `maintenance-standing` gains `refused-at`. A refusal kept before the column has none until the hub refuses again, and the page then leaves the refusal undated.

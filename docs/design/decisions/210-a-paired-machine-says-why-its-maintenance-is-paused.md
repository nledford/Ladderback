# Decision 210: A paired machine says why its maintenance is paused, and the hub names who holds each claim it refuses

**A paired machine's maintenance standing on each repository it keeps is one of maintaining, under a live lease, paused for a reason, or not its own. The hub's `RepoGrants` carries its verdict on every claim of the report it answers that it didn't grant: `refused`, naming the holder's hostname when one machine, the hub included, holds the lease, or none when another machine uses the repository; or `deferred`, in its start window or before the claimant proves its lease. The machine keeps the last verdict with its leases, shows the reason in words on the repository list and the Snapshots page, and tells `repo.claim_rejected` once each time a claim enters a refusal, naming the holder in the event's `machine` field** (recorded 2026-12-06; #2046, slice 1a).

**Amended by [decision 213](213-a-machine-that-leaves-its-hub-holds-its-maintenance.md)** (2026-12-08, #2078): a machine that left its hub, paired again or not, is paused `held-after-leaving` on each repository it asks to maintain while its hold runs, before every other reason and a live lease, with `until` saying when the hold ends.

## Why

- **The pause said the wrong thing.** Decision 158 shows only that a paired machine holds no lease, and the Snapshots page promised maintenance would start "once the hub grants one". A claim the hub refuses because another machine holds the lease is never granted while that holds, so the promise was false and the person had no way to learn who maintains the repository.
- **One type for every place.** `MaintenanceStanding` is derived in the domain from the leases, the verdict and what the machine knows of itself, and the page, the repository list and the notification all read it. A new reason can't ship without its words: the web UI's match on it has no wildcard.
- **The first reason that holds is given**, in this order: not asked to maintain (`NotOurs`); a live lease (`Maintaining`); no recorded repository ID (`NoRecordedId`); held pending by the hub (`AwaitingApproval`); past the most one report names (`LeftOutOfReport`); a failing listing (`ListingFailing`, since its first failure), before the refusal it causes, since a failed listing reports another machine's snapshots (decision 156); the hub's `Refused` or `Deferred`; a lease that ran out (`LeaseExpired`); and otherwise `AwaitingGrant`, for no answer yet, `GrantsWithheld` or `epoch-lower`.
- **Verdicts ride the answer the machine already takes.** Granted still means named in `grants`, so I1's path and the `lease-entry` signatures are unchanged. The two new lists are required, with no default: a hub older than its machines is refused by them, and the release notes say to upgrade the hub first. Before 1.0 no shim is kept (decision 88's rule for meanings is met: no older peer can read the new meaning as the old).
- **A holder's name fits one frame.** The hostname is cut to 63 bytes at a character boundary, so a `RepoGrants` refusing every one of the 9 repositories a report names stays under 4096 bytes. The hub's pages show the full name.
- **Told once per refusal.** The verdicts are kept in their own table beside the leases, with a `told` flag, written with the leases and never by the watch that notes pauses (decision 158's race). The sync tells refusals right after it takes the hub's answer. A restart tells nothing again; a grant clears the verdict, so a later refusal is told again. A change of holder alone isn't a new refusal.
- **The way out.** A refusal names its holder and offers the existing "Stop maintaining from this machine" dialog, which sets the entry's maintenance to `none`. No page sets `hub`; the copy says it can be set.

## Consequences

- `GrantsPayload` gains `refused: [{ repo_id, held_by }]` and `deferred: [repo_id]`; a repository named twice across `grants`, `refused` and `deferred` is refused as a malformed answer.
- The repository list's `maintenance-paused-since` is replaced in place by `maintenance-standing` (`state`, `reason`, `held-by`, `since`, `until`).
- Migration `0016_machine_verdicts.sql` adds `machine_verdicts (repo_id, verdict, held_by, told)`.

## Known limits

- **The hub's own side waits for slice 1b** (#2075): the hub records no verdict per report, doesn't tell `repo.claim_rejected` itself, and its card and machine page don't show refused claims yet.
- **The approval screen can't list what will pause** (item 4), since the hub keeps no pending machine's report, and **a listing while pending** (item 5) stays as it is: both wait for slice 3.

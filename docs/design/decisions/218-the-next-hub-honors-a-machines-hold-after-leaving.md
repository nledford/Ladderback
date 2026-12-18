# Decision 218: The next hub honors a machine's hold after leaving

**While a machine is held after leaving its previous hub, its `Hello` tells the hub it pins how much of the hold is left, in whole seconds. That hub keeps an end on its own clock and, until then, maintains nothing of its own on the repositories that machine's reports named, nor on any repository while that machine is approved and hasn't reported since the hold began. Each refusal names the machine (`maintenance-held-for-machine-that-left`). A statement that the old hub is gone, heard with no hold, ends it** (recorded 2026-12-10; #2078, slice 4a-1).

## Why

- **The old hub's other machines may still maintain.** [Decision 213](213-a-machine-that-leaves-its-hub-holds-its-maintenance.md) holds the machine that left because a lease the old hub granted another machine may still run. The next hub's own maintenance of a repository that machine uses is the same risk: the hub is never refused as shared ([decision 207](207-the-hubs-own-maintenance-claims-in-its-lease-registry.md)), so without the hold it would maintain alongside the old hub's fleet (I1).
- **A duration, not a time.** The machine counts what is left on its own clock, rounded up, and the hub adds it to its own, so the two clocks never have to agree.
- **The `Hello` carries it,** since it reaches the hub from a waiting machine too, before any report. The field changes handshake 1 in place under `/sync/v1`; an older hub reads past it.
- **Only more refusing.** The hold is the machine's word in its signed `Hello`, so a lying machine can only delay the hub's maintenance, as it already can by asking to maintain a repository itself. A waiting machine refuses nothing, so a token holder nobody approves can't stall the hub.

## Consequences

- **Capped where it enters.** The hub reads 0 seconds as no hold, cuts anything longer than 7 days and an hour to that, and keeps a hold whose hub key it can't read as naming none; the `Hello` is taken either way. The machine's own report is capped the same way, so a clock set back never tells more. `ReportedHold` can only be made by `ReportedHold::heard`, so no caller skips the cap.
- **The later end wins.** The hub keeps one end per machine in `hub_holds_after_leaving` (migration `0021`), on its own clock. A `Hello` whose end is later moves it; an earlier one changes nothing. A stored end that can't be read is replaced by the one heard. A hold naming the hub hearing it is ignored, and a refused second computer's `Hello` keeps nothing.
- **Flushed before it is answered.** The hub flushes the drive before each `Welcome` that acknowledges a hold, whether or not the kept end moved, so a power cut never loses an end the machine was told the hub kept, even after an earlier flush failed and the machine retried. A statement ending a hold is flushed before the `Welcome` too, each time it is heard, whether or not a hold was still kept to end, so a power cut doesn't bring back a hold whose first flush failed.
- **Until the machine reports, the hub holds everything.** A new hold is kept as not reported yet. While the hold of an approved machine runs and that machine hasn't reported since, the hub's own claim, assessment and first delete are refused on every repository, since the hub doesn't yet know which repositories the machine uses. The machine's next report ends that in the same transaction.
- **Which repositories:** every one the machine's reports ever named (`repository_reporters`), even after a later report leaves one out. Its own claims are decided as before; its own hold keeps it from maintaining.
- **The three gates.** The hub's claim, its assessment and a prune's first delete judge the hold. Each reads the holds and the repository's reporters together, in one step: the claim in the registry's write transaction, the other two in one read transaction. Read apart, a machine's `Hello` and its report could both land between the two reads, and neither would show its hold. Among several held machines, the refusal names the one whose hold ends last, by hostname, by its tombstone's after removal, or none.
- **How it ends.** The hub's clock passes the end; or a `Hello` carries the person's statement ([decision 217](217-a-person-ends-the-hold-after-leaving-at-the-machines-terminal.md)) and no hold, which deletes it. A `Hello` with neither changes nothing.
- **Removing the machine** ends the wider hold at once, since only an approved machine counts, but not the hold on what it reported: a removed machine still holds those for up to 7 days and an hour after its last `Hello`.
- **Logged and told once.** A new hold logs one line with the machine's hostname and ID and tells `machine-noted`; a longer end does neither.

## Known limits

- **The hub learns only of repositories the machine reports,** at most 9 per report to a hub before pages; to one that reads pages, as many as 8 pages hold, its claims first: up to 72 claims, and more repositories that ask no lease (#2213). A repository it starts using after this session's report waits for its next one (#2045).
- **A run the hub started before it heard of the hold runs to its end.** A prune stops at its first delete.
- **A clock set forward on the hub ends the hold early.**
- **A data folder restored from before the hub heard of the hold** drops what it kept: the hub behaves as before this decision until the machine's next `Hello`, as decision 207's restore from an old backup.
- **A statement ending a hold isn't logged by the hub as ending it.** The hub can't tell whether a statement ended a hold, and logging each would repeat at every sync while it stands; the statement itself is logged once when first heard (decision 217).
- **Every machine of the fleet must run this release:** an older machine tells no hold, and an older hub ignores one.
- **A row whose machine ID can't be read fails the hub's claims, every machine's report and so its sync** until a person mends the database. One whose end can't be read, beyond the times the hub reads either way, fails them until the machine's next `Hello` replaces it.

## Amended: other machines' claims (2026-12-10, #2078, slice 4a-2)

The hold now keeps other machines from the repositories too, as the hub's own maintenance is kept from them; slice 4a-1 left their claims decided as before.

- **Refused while the hold runs.** Another machine's claim on a repository the held machine's reports ever named is refused for that hold, and the machine is shown it as another machine using the repository, as a shared repository's claim (maintainer's choice). No lease is granted until the hold ends. The held machine's own claims are decided as before.
- **A lease granted before the hub heard the hold is withdrawn** (maintainer's choice). Its claim is refused too, proved or not, so the hub's next answer leaves the lease out and its holder lets it go: an online holder stops at its next sync. The registry keeps the lease binding until it runs out, so no other machine is granted the repository meanwhile; once the hold ends, its claim is decided as [decision 194](194-a-holder-renews-only-the-lease-it-proves-it-holds.md) decides one whose holder no longer proves its lease.
- **Until the held machine reports** (maintainer's choice), another machine's claim on a repository no lease binds is put off, as in the start window, keeping its earlier refusal; a holder that proves its lease is renewed.
- **Decided in the report's transaction.** The holds and each repository's reporters are read in the transaction that decides the report, so a held machine's `Hello` or report can't land between the reads.

**Known limits:**

- A holder that can't reach the hub isn't told; it keeps maintaining until its lease's expiry, as any holder cut off from its hub does.
- While the hub is in recovery mode or its recovery hold runs, its answers withhold every grant (`GrantsWithheld`) rather than leave one lease out, so a holder keeps a lease granted before the hold until it runs out.
- A run the holder already started, a prune past its first delete, goes on to its end.

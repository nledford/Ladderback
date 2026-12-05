# Decision 207: The hub's own maintenance claims in its lease registry

**The hub's own forget, prune, check and adoption of a repository it asks to maintain itself (`local`) claims a lease on it in the registry where the hub decides machines' claims, in the same step, and runs only under that lease. While a paired machine's lease binds, an hour past its expiry included, the hub's run is refused before anything is stored, naming the machine (`maintenance-held-by-machine`). While the hub's own lease binds, a machine's claim is refused as held by another, as for any holder. A prune judges the hub's lease again at its first delete, renewing nothing** (recorded 2026-12-05; #2027, from #2026's review, finding M2).

## Why

- **Two owners at once.** Before this, the hub's own maintenance read only its configuration and `MaintenanceLeases`, which answers "no lease needed" on a machine that isn't paired, and a hub isn't. Nothing read `RepositoryOwners`. So a hub whose configuration asked `local` for a repository a paired machine held a live lease on ran its prune beside the machine's: two maintenance owners, which I1 forbids.
- **One decision, no window.** The hub's claim is decided where machines' claims are, under the registry's one lock (in memory) or one immediate transaction (SQLite), as `claim_own` on the `OwnershipRegistry` port. A check of the registry followed by a separate grant would leave a moment in which a machine's report could be granted the repository between the two.
- **Judged at the assessment, claimed in the slot.** An assessment only reads: it judges whether the claim would be granted (`would_claim`), writing nothing, so an assessment refused afterward or dropped leaves no lease. The claim itself is made only in `take_slot`, under the configuration's write lock, after the paired-machine check and before the run is stored, so a refusal there stores nothing.
- **The hub's lease is a lease like any.** It has an epoch from the same counter, lasts 7 days from the hub's last start of its own maintenance of the repository, is renewed at each start, never to an earlier expiry, and binds an hour past its expiry. A machine's claim sees it, so the hub and a machine never both hold the repository. The run records the lease's epoch, as a machine's run does (decision 151).
- **Not refused as shared.** A machine's claim is refused while other machines use the repository, since only the hub may maintain a shared repository. The hub's own claim is the owner several machines share (§7.3, "Owner"), so it isn't.
- **Only on the hub's own registry.** Whenever the daemon serves as the hub, its own registry decides, whatever a lease cache left from an earlier pairing says. A repository whose ID isn't known is refused, as a paired machine's is.
- **Recovery binds the hub too.** In recovery mode, or on another machine than its data folder records, it claims nothing for itself (`maintenance-hub-recovering`; decision 137), and its recovery hold refuses its own maintenance as before (decision 185).
- **No flush before the run.** A machine's new grant is flushed to the drive before it is sent, so a power cut can't take back a grant a machine holds (decision 178). The hub's lease is never sent: a power cut that loses it ends the hub's run too.
- **A prune checks again at its first delete** (decision 161). The hub's prune compares the hub's own lease, read without renewing it, with the epoch it started under, and deletes nothing when it lapsed or a machine was granted the repository since. It then fails with its own code, `maintenance-hub-lease-lapsed`, since the paired machine's message would tell the person to check that the hub can be reached.

## The start window, for the hub's own claims

After its start, the hub may have lost a grant it gave (decision 178). A machine's claim waits for every approved machine. The hub's own claim waits only for the machines that could hold a lease on that repository: those whose reports the hub records as having ever named it, that were approved at the start or whose last report named any repository, and that haven't reported since. Its own binding lease is renewed during the window, and another machine's binding lease refuses it, whether or not that machine was removed since.

- **The record.** `repository_reporters` keeps, for each machine still on the hub, every repository its reports ever named; a machine is granted a lease only on a repository it reported, so it covers leases too. Unlike `ownership_reports`, a row stays when a later report leaves the repository out, and it goes when the machine is removed.
- **What it changes.** A repository no approved machine has reported is the hub's at once, even inside the window: a hub upgraded while a laptop is away no longer waits a week to maintain its own private repositories. A repository a machine reported waits for that machine, as before.
- **The way out.** The refusal, `maintenance-hub-starting`, names the machines waited for by hostname, the first five and a count of the rest: they connect, or a person removes them on the Machines tab.

## What a refusal names

The holder is named by the hostname the hub's registry keeps for it: `maintenance-held-by-machine { alias, machine }`. A holder the hub has no record of, because a person removed it, is named as a removed machine, whose lease binds until it runs out: `maintenance-held-by-removed-machine { alias }`.

## Known limits

- **The hub never releases its own lease: it lapses** (#2032). When a person moves maintenance of a repository from the hub to a machine, the machine's claim is refused for up to 7 days and an hour after the hub's last start of its own maintenance there.
- **A data folder restored from an old backup.** The record of reporters is as old as the backup. A hub restored from a backup taken before a machine first reported a repository doesn't wait for that machine there, and may claim a repository whose lease it granted after the backup. The recovery hold covers a real recovery (decision 185); a quiet restore of an old folder, which a person does by hand, isn't one.
- **A clock set back.** The hub renews its own binding lease during the window without proof, as no machine can be granted the repository before that lease stops binding. A restored lease that still binds is a true one, unless the hub's wall clock was set back after the restore, the fault decision 194 rates for machines. This decision accepts that for the hub's own lease.

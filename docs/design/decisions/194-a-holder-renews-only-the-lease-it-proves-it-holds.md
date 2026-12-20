# Decision 194: A holder renews only the lease it proves it still holds

**The hub renews a lease only when the claimant's report of the repository proves that it still holds the lease at that epoch: the epoch floor it already reports with each repository (`ReposSnapshot`, `floor`), whose hub signature the hub checks, is at the binding lease's epoch and says `held`. A claim from the holder that proves less is refused, at any time, not only during the start window, and the hub sends it nothing for that repository. The wire doesn't change: every release since 0.6.0 sends that floor. The start window goes back to decisions 157 and 178: only a claim with no lease binding waits** (2026-11-30, #1709, the maintainer's choice of option C in #1867, replacing option B; §7.2, §7.3, I1).

**Amended by [decision 256](256-a-hub-resends-a-new-grant-its-run-made.md)** (2026-12-19, #2448): a grant whose answer was lost is sent again, unrenewed, when its holder claims during the same run of the hub that made it, so the holder regains its lease at its next report rather than after 7 days and an hour (its first consequence). A hub after any start, a restored one included, resends nothing, and this decision's proof alone decides.

**Amended by [decision 253](253-a-hub-keeps-the-public-halves-of-its-keys-where-backups-keep-them.md)** (2026-12-19, #2005): the hub keeps the public half of each hub key it uses in `hub-public-keys`, which backups keep, and a first recovery takes the replaced key from its newest line when `hub-key` doesn't exist; a damaged or exposed `hub-key` still keeps no replaced key. "A first recovery whose `hub-key` was lost keeps no replaced key" now holds only when that file names no key either, as on a hub that lost its disk before a release that writes it. A backup older than a later key keeps the older key, whose holders' floors were signed by the newer one.

## Why

A hub restored from a backup trusts the lease the backup records as its holder's, though its holder may have released it after the backup and another machine been granted the repository since:

1. A backup of the hub is taken while the laptop holds a repository at epoch 5.
2. The laptop releases it, and the NAS is granted it at epoch 6.
3. The hub is restored from the backup and started.
4. The laptop reports the repository first. The restored lease binds it, and the hub renews it at epoch 5 while the NAS holds epoch 6: two owners.

The NAS's floor of 6 would put the hub in recovery mode, but only once the NAS reports. Until then, the hub's record is the only evidence of who holds the repository, and it may be stale. The laptop itself knows better: its floor on the repository is 5, and since its release it no longer holds that lease, so it reports `held: false`.

## Decided

- **The proof is the floor the machine already reports.** Each `RepoPayload` in `ReposSnapshot` carries `floor: { epoch, expires_at, signature, held }` once the hub has granted the machine a lease there ([decision 137](137-a-hub-moves-by-handover-never-by-copy.md)). The signature is the hub's over the `lease-entry` of that grant, which names the machine, the repository, the generation and the epoch, so a machine can prove only a grant made to itself. `held` says the machine still holds the lease at that epoch on its own clock. A machine holds no lease below its floor, since it refuses such a grant, so a lease it holds is always at its floor.
- **The rule.** When the binding lease's holder claims (`local`), the hub renews it only if the claimant's floor on that repository is proven, at the lease's epoch, and `held`. Otherwise the claim is refused (a new `ClaimRefused::Unproven`), and the hub sends no grant for that repository, so a machine that let go of the lease isn't handed it back. The check comes before the one for a shared repository, whose holder is otherwise sent its lease unrenewed.
- **Always, not only during the start window.** The check uses no clock and no record of the start, so it holds when the hub's clock steps back after the start, and after the window ends, cases a check tied to the window misses (below). A holder that still holds its lease proves it at every report, so the check costs it nothing in the ordinary case. The window keeps decision 157's rule: while it holds a repository, a claim with no lease binding is refused with `Starting`.
- **A lease recovery mode gives back** is at the floor its holder proved, and the holder still holds it, so it renews as any other.
- **The counterexample.** The laptop's floor is 5 and not `held`: refused, and sent nothing. The NAS keeps epoch 6 and maintains under it. When the NAS reports, its floor of 6 puts the hub in recovery mode, as before. If it never does, the restored lease at epoch 5 runs out, and the next claim with no lease binding is granted once the window allows it.

## Compatibility

- **The message and its field:** `ReposSnapshot`, its `repos[].floor` (`FloorPayload { epoch, expires_at, signature, held }`), which `crates/api/src/sync.rs` already defines and every release since 0.6.0 sends (`held: self.holds(repository, now) == Ok(floor.epoch)`). No field is added, and the protocol number doesn't change.
- **What changes is a meaning.** `held` was informational, read only by recovery mode; it now decides a renewal. Decision 88's item 9 asks a new protocol number for a change in what ownership means, but its amendment of 2026-11-25 lets the sync protocol change in place before 1.0, as a breaking change. **The release that ships this needs a Breaking entry in `CHANGELOG.md`**, with its upgrade step: upgrade the hub; a machine since 0.6.0 needs no change.
- **An older machine** (0.6.0 or 0.7.0) already sends the floor with `held`, computed the same way, so a holder on it renews as before, and one that released its lease is refused. A machine that sends no floor for a repository, as one that forgot its floors when it paired with another hub, proves nothing: its claim on a lease the hub records for it is refused until the lease runs out, then granted at the next epoch. It never gets a second owner (I1).
- **An older hub** already reads the field, for recovery mode only, and renews as before: it keeps the #1709 bug until it is upgraded. The machine needs no change.

## Why not option B

Option B refused, during the start window, the renewal of a lease that already bound when the window was built. The adversarial review of its implementation (summarized in #1867) found three faults:

1. **High: the holder stops at its first report, not when its lease runs out.** A refused claim is left out of `RepoGrants`, and each `RepoGrants` replaces every lease the machine holds, so the holder dropped its lease at its first report after any start, a plain restart included. With one approved machine switched off, every restart started the pause again: with restarts more often than every 7 days and an hour, no held repository was maintained again. Sending the lease back unrenewed instead would let the #1709 laptop take epoch 5 again, which isn't below its floor.
2. **Medium (I1): a wall clock set back renews a stale lease.** The restored set was judged with the wall clock when the window was built. A hub that boots with its clock ahead leaves the restored lease out of the set; once its clock steps back, the lease binds again and is renewed: two owners.
3. **Medium: a lease recovery mode gives back on a restored repository was refused,** since the set named repositories, not leases.

Option C has none of these: a holder that proves its lease is renewed through any start, the proof uses no clock, and a lease given back is proved by the floor that gave it back.

## Consequences

- **A grant whose answer was lost can't be renewed.** A machine that never stored its grant, because the connection dropped after the hub's commit, the hub's flush failed ([decision 178](178-the-start-window-waits-on-every-approved-machine.md)) or the machine failed to store it, holds no floor at that epoch: its claims are refused until the lease runs out, 7 days and an hour, then granted at the next epoch. Nobody maintains the repository meanwhile, and neither side says why yet (#1900). That's rare, and the safe direction for I1.
- **A holder whose lease ran out on its own clock** but still binds on the hub, in its hour of grace, reports `held: false` and is refused; the lease runs out on the hub an hour later, and its next claim is granted at the next epoch. Before, it was renewed at the same epoch.
- **The start window no longer has a rule for renewals.** Decision 157's "only a claim with no lease binding waits" stands, and a holder that proves its lease renews through the window, as decision 157 intended.
- **The hub no longer flushes before a renewal.** Decision 178 marked each call that might store a grant without flushing it, and the start, and flushed before any lease while the mark was set, so that such a grant couldn't go out later as an unflushed renewal. Its machine never held that grant, so it can't prove it and is never renewed: the mark is gone, and only a new grant is flushed.
- **A recovered hub's key still proves the old one's grants, for a while** (#1468). The hub checks a floor's proof against its current key, then against each hub key a kept recovery replaced: the first kept recovery's own, then each key a recovery handed over to and a later one replaced. No signed statement names the first one, since a recovery handover names only the new key, so `hub-recover` reads the replaced key's public half from `hub-key` and keeps it as the last field of that recovery's line in `hub-recoveries`, where every later line's last field must be the key the line before handed over to; it is never sent to a machine.
- **A replaced key's trust ends.** A floor only a replaced key signed proves a lease only while the hub's clock reads before that recovery's `made_at` plus a lease's life and its grace, 7 days and an hour. By then every honest lease that key signed was renewed under the new key, whose grant replaces the machine's proof, or ran out. A recovery is often made because the key leaked, and a leaked key could otherwise sign a stale holder back into a lease the hub's restored record still binds, the #1709 case, forever. Within the window that risk remains, as the price of renewing the honest holders without a pause.
- **A floor a replaced key signed proves its holder's lease** by the same rule as any other, within that window. The recovery outranks it ([decision 137](137-a-hub-moves-by-handover-never-by-copy.md)), so a floor a replaced key signed, reported after the recovery, never puts the hub in recovery mode, a leaked key's included. A floor the hub kept *before* the recovery, while that key was its current one, isn't reclassified: it keeps the hub in recovery mode until a person ends it, slice 4 of #1468's ground. A floor signed by a key outside the chain proves nothing. Rotating the key by handover, when it is built, adds its keys to the same chain.
- **A first recovery whose `hub-key` was lost keeps no replaced key.** Its line has no last field, and the floors that key signed prove nothing: each holder's claim is refused until its lease runs out, and nothing is maintained on its repository for up to 7 days and an hour, then the next claim is granted at the next epoch. No second owner can follow (I1). A later recovery of a lost key knows that key anyway, as the one the recovery before handed over to, so its floors still prove. `hub-recover` says when the hub knows no replaced key. A key file that is damaged or that others can read counts as lost; one the operating system wouldn't read refuses the recovery before anything changes, so the person can run it again.
- **Not covered:** a machine whose own data folder was restored from a backup reports the floor and `held` of that backup. If it held the lease then, it can prove a lease it has since released. This decision doesn't close that case; a rewound machine is a separate problem from a rewound hub.

## Amends

- [Decision 157](157-the-hubs-start-window-runs-on-its-monotonic-clock.md): "its holder's lease is renewed all the while" now holds only for a holder that proves its lease, during the window and after it.
- [Decision 178](178-the-start-window-waits-on-every-approved-machine.md): its consequence naming #1709 as an open bug is closed by this decision. A grant that wasn't sent can no longer go out later as a renewal, so its mark and the flush before the first lease after each start are removed: "A grant whose flush failed isn't sent, then or later" now holds through the proof.

## Rejected

- **Option B, refuse the renewal of a lease that bound at the start during the window:** above.
- **Option A, refuse every `local` claim during the window:** it has option B's first fault, and pauses leases given in this run too.
- **Option D, an unproven lease puts the hub in recovery mode:** every machine that missed a grant would need a person.
- **Require the proof only during the start window:** it reopens the second fault, since a clock set back keeps a restored lease binding after the window ends, and a check tied to the window needs a record of what bound at its start.
- **Renew a claimant whose floor is below the lease's epoch, as one that never received its grant:** a grant lost before a backup, then a lapse and another machine's grant, then a restore, leaves a lease its holder never saw and another machine holding the next epoch. Renewing it makes two owners.
- **A new field naming the epoch the machine holds:** the floor already says it, with the hub's signature.

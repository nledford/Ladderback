# Decision 185: A hub recovered onto an empty disk takes its machines back pending, and grants nothing for 7 days and an hour

**`ladderback hub-recover` on an empty data folder, which holds no recovery key to compare the seed with, shows the fingerprint of the recovery key the seed derives and asks the person to match it with their Recovery Kit. The kit prints its recovery number, and the command asks for it: the recovery handover it signs carries that number plus one. A machine that follows the handover and that the new registry doesn't know comes in pending under its own machine ID and key, and a person approves the waiting machines in one list, with one step-up. For 7 days and an hour after the recovery the hub grants no lease and moves no owner, however few machines its registry holds; backups go on** (recorded 2026-11-29, decided by the maintainer's delegation of 2026-11-29; #1469, part of #1466; §7.1, I1).

**Amended 2026-12-04 (#1468, slice 5a, decided by the maintainer's delegation):** a machine follows a first recovery any number above its own, so long as the recovery key it pins signed that recovery's rotation; a gap inside the list is still refused. That is what lets a number typed above the kit's be followed, and it has two costs, so "a number above the kit's costs nothing" below no longer holds:

- **Forks no longer share a number.** Before, every recovery one recovery key signed carried the next number, so two recoveries from one kit, or one beside an ordinary recovery, both stood at the machine's number plus one. Now they can stand at any two numbers. A fork is therefore a recovery whose rotation verifies under the recovery key a machine followed *from*, but whose new recovery key isn't the one it pinned, at any number. Both forks are signed evidence, and the fork detection (#2023) looks for that, not for a second recovery at the same number. Until it is built the machine refuses such a list as it refuses a bad signature.
- **The numbers can run out.** The number is a `u32`. A recovery numbered 4294967295 leaves none for the next, so no later recovery can be followed and every machine would pair again with a token. `hub-recover` on an empty data folder refuses a typed number that leaves too little room above it (slice 5c sets the bound).

## Why

- **The gap.** `hub-recover` compares the seed with `hub-recovery-key` in the data folder, and [decision 120](120-agent-hub-connection-security.md) assumes the registry survives a lost key. When the disk dies with no backup of the data folder, neither is there, and every machine would pair again with a new token, one at a time, and lose its approval.
- **The kit is what is left.** The Recovery Kit is kept away from the hub ([decision 121](121-pairing-a-machine-with-its-hub.md)), so it holds what the empty folder lost: the recovery key's fingerprint, to check the seed against, and now the recovery number. The command shows the fingerprint and the person compares it with the kit, as the kit's second step already has them do.
- **Why the number.** A machine follows a recovery handover only when its number is above the highest it has followed (decision 120). The hub kept the number in `hub-recoveries`, which went with the disk, and it can't ask the machines: the handover is signed before any of them connects, by a seed the hub never keeps.
- **Pending, not approved.** The recovery key's public half is in every `Challenge`, so following the handover proves nothing about who a machine is. Approval stays a person's act, as for pairing (decision 120, "Pending approval"). What the recovery saves is a token per machine, not the look at each.
- **Why the hold.** The start window of decisions [157](157-the-hubs-start-window-runs-on-its-monotonic-clock.md) and [178](178-the-start-window-waits-on-every-approved-machine.md) waits on the machines the registry held at the start, and an empty registry holds none, so it would close at once. Meanwhile machines keep the leases the dead hub granted until those expire ([decision 137](137-a-hub-moves-by-handover-never-by-copy.md)). The dead hub renews nothing, so every such lease has run out 7 days after the recovery, and the hour is the grace the hub waits past a lease's end ([decision 147](147-the-hub-decides-leases-on-each-report.md)). After that no old lease is live, and the recovery number puts every new grant above every floor (decision 137).

## Decided

1. **The fingerprint, matched by the person.** On an empty data folder, `hub-recover` reads the seed as decision 120 has it, shows the fingerprint of the recovery key it derives, and asks the person to confirm it is the one on their kit before it changes anything. An answer other than yes changes nothing. It asks, as on any recovery, whether the old hub is stopped or gone, and records this machine's identifier (decision 137).
2. **The number from the kit.** The kit prints the recovery number of the recovery that made it, 0 on a hub's first kit. On an empty data folder `hub-recover` asks for it, and signs the recovery handover and the `recovery-rotation` to the new recovery key with that number plus one. Anywhere else the number still comes from `hub-recoveries`.
3. **Machines come back pending.** A machine that follows the recovery handover and whose ID the registry doesn't hold sends its key in handshake 1's `Proof` ([decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md), which supersedes decision 188) and is held pending under its own machine ID and key, rather than refused `proof-refused`. Nothing it reports is acted on until a person approves it.
4. **One list, one step-up.** The hub's page lists the waiting machines, each with its hostname, machine ID and key fingerprint, which the machine shows too, and approves those the person selects in one action with one fresh step-up (decision 120, "Who may make a token, approve or re-key"). Each approval is recorded and announced as a single one is.
5. **No grant for 7 days and an hour.** After the recovery the hub grants no lease, moves no owner and runs no maintenance of its own for 7 days and an hour on its monotonic clock, whatever its registry holds, approved machines included. Machines keep backing up, and keep the leases they hold until those expire.

## Chosen here, not by the maintainer

The maintainer's decision is silent on these. Each is the safest option found; the maintainer may change any of them.

- **What counts as empty.** The kit's path is taken when the data folder holds no `hub-recovery-key`, or holds one from a hub that has never been used: a registry with no machine (pending, approved or removed), no spent token and no handover or recovery recorded, as when the daemon started as a hub on the new disk before the person ran `hub-recover`. That hub's unused keys are then replaced, which `hub-recover` says before it asks for the confirmation. Otherwise it compares the seed with the stored key, as decision 120 has it, and refuses a seed that isn't that one; the refusal names this case and says to move the folder aside.
- **The entry is made at `Hello`.** The hub holds the machine once its signed `Hello` names a hostname, with the binding kind of this connection as the kind it may use. The hostname follows decision 120's rules, but a name or an ID already waiting in the intake isn't refused: the second machine waits beside the first, both flagged, and the person approves at most one under each name and each ID.
- **A rejection in the intake leaves no tombstone.** It drops that machine's key, as a lapse does, so a stranger that took a real machine's ID first can't lock the real one out. The stranger may come back within the week, and is rejected again.
- **The intake has bounds of its own.** It lasts as long as the hold, and holds at most 20 machines, apart from the 20 that pairing with tokens may hold, and at most 4 from one address, counted as sign-in waits count one. Behind a proxy every machine has the proxy's address, so they come in 4 at a time. A larger fleet is approved in batches: a machine refused `pending-limit` tries again on its backoff. A machine coming back after the week pairs with a token, as today.
- **The hold survives a restart and a power cut.** `hub-recover` writes it, and the time it has run, to a file beside `hub-recoveries`, synced with its folder as the key files are (decision 120, "The key files on disk"), before it serves the recovery handover. The hub adds its monotonic time to it at least every hour and at a stop, so a restart loses at most an hour of it, and a monotonic clock that doesn't count sleep only lengthens it. A hold file the hub can't read holds every grant. Settings shows the time left.
- **The number is shown back.** `hub-recover` shows the number it read beside the fingerprint, and asks for the confirmation of both together.

## Consequences

- **The fallback, not the expected path.** A hub whose data folder is backed up restores it ([Maintenance with a hub](../../guide/hub-maintenance.md#after-the-hub-restarts)) and recovers by decision 120's ordinary path, keeping its registry and its approvals. This decision is for a hub with no such backup; a default backup of the hub's own data folder is [#1770](https://github.com/nledford/Ladderback/issues/1770).
- **A disk lost with no backup costs minutes, not a token per machine:** the seed and the number at the hub's terminal, then one approval.
- **For that week no machine gets a grant.** Prune, forget and check wait for one, at least 7 days and an hour, and longer while the hub sleeps or is stopped; backups go on. A machine that still holds a lease from the dead hub maintains under it until it lapses, which the hold makes safe.
- **A machine that missed the last recovery can't follow this one.** The chain of `recovery-rotation`s was in `hub-recoveries`, lost with the disk, so a machine whose pinned recovery key is older than the kit's pairs again with a token.
- **A mistyped number below the kit's** makes every machine refuse the handover as a key it doesn't trust (`hub-key-mismatch`), and nothing is granted. The person moves the new data folder aside and recovers again from the same kit. A number above the kit's costs nothing: machines follow any higher one.
- **Built-in TLS needs [decision 186](186-a-machine-follows-its-hub-to-a-new-tls-key-never-to-a-new-address.md).** The rebuilt hub has a new TLS key, so a machine pinned to the old one reaches it only through that decision's retry; a hub at a new address is given to each machine. Behind a proxy nothing more is needed.
- **A hub or machine of a release before the one that builds decision 203** can't connect to one that builds it ([decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md), "Upgrading"); both are upgraded, the hub first.
- **The list can't vouch for a machine.** The registry is gone, so nothing tells a stranger that connects during the week from the real machines, and it can copy a real one's hostname or, from its snapshots' tags, its machine ID. The flag on a shared name or ID tells the person to compare a fingerprint with the machine. In the default deployment ([decision 182](182-the-default-deployment-is-a-home-network.md)) only a device on the person's own network can do this, and one that fills the intake's 20 places delays the real machines until the person rejects it.

## Scenario

```gherkin
  Scenario: A hub rebuilt on an empty disk from the Recovery Kit gets its machines back without a pairing token
    Given a hub whose laptop and NAS are approved, and whose Recovery Kit shows recovery number 2
    And the hub's disk is replaced with an empty one
    When the person runs hub-recover with the kit's seed, confirms its fingerprint and enters the number 2
    Then the laptop and the NAS follow the recovery handover numbered 3
    And both wait for approval under their own machine IDs
    When the person approves both in one list with one step-up
    Then both are approved, with no pairing token made
    And no lease is granted until 7 days and an hour have passed since the recovery
```

## Amends

- **Decision 120,** "Recovery from a leaked key" and "What losing the key costs": on an empty data folder the person, not the stored key, checks the seed, and the recovery number comes from the kit; a machine the registry doesn't know comes back pending after the recovery, without a token.
- **Decision 121,** "The Recovery Kit": the kit prints its recovery number.
- **Decision 137,** "Why": the window after a recovery onto an empty data folder lasts 7 days and an hour, whatever the registry holds.
- **Decision 178:** that window doesn't end when the approved machines have reported.
- **§7.2:** a machine the registry doesn't know, following that recovery, sends its key in handshake 1's `Proof` and is held pending, not refused.

## Rejected

- **Taking the seed with no check:** a mistyped seed would rotate the hub onto a chain no machine follows. The person's comparison with the kit stands in for the stored key.
- **Approving a machine because it followed the handover:** the recovery key's public half is no secret, so anyone who can reach the hub could join.
- **Closing the window once the approved machines have reported, as decision 178 does:** after an empty-disk recovery the machines that hold old leases are approved one by one, and one that comes back late could hold a lease while another is granted the repository.

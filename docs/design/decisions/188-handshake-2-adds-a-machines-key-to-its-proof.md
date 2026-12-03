# Decision 188: Handshake 2 adds a machine's key to its proof, and handshake 1 is frozen

**Handshake 1 (`/sync/v1`) is frozen: no field, label or message is added to it in place. Handshake 2, at `/sync/v2` with its labels starting `ladderback-sync-v2 `, is handshake 1 with one change: `Proof` also carries the machine's public key, which the machine proof already signs. A hub that speaks it lists 2 in `hub_handshakes`. A machine uses it only when it follows a recovery handover from a hub whose signed list names 2, or when `/sync/v1` answers 404, and speaks handshake 1 otherwise; a 404 on `/sync/v2` is judged against the signed list, as decision 120 has it. A release speaks handshakes 1 and 2, and dropping handshake 1 follows decision 88's rules** (recorded 2026-11-29, with the maintainer's approval to revise #1769; #1469, part of #1466; §7.2).

**Superseded by decision 203** (2026-12-03, #1468): handshake 2 is never built. Before 1.0 handshake 1 changes in place: its `Challenge` carries the hub's recoveries and its `Proof` the machine's key, both required ([decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md)). The rest of this record is kept as it was decided.

## Why

- **The need.** After a recovery onto an empty disk, the hub holds machines it doesn't know as pending ([decision 185](185-a-hub-recovered-onto-an-empty-disk-takes-its-machines-back-pending.md)). It checks a proof against the key it registered, and for such a machine it has none, so the machine has to send its key.
- **Handshake 1 is frozen.** [Decision 120](120-agent-hub-connection-security.md) ("Versions") changes the handshake family only by a new path and a decision. Its leave to add fields in place covered the fields in the first release, "which no hub has shipped", and 0.6.0 shipped hubs. That a reader ignores a field it doesn't know is tolerance, not leave to add one. [Decision 88](88-hub-and-agent-version-compatibility.md)'s amendment of 2026-11-25 would allow an in-place change before 1.0 as a breaking change; a new path keeps every paired machine on handshake 1 working, so it is taken instead.
- **Nothing new is signed.** The machine proof's signed bytes already hold the machine's key (decision 120, "The signed messages"), so handshake 2's proof is the same construction under its own label.
- **Only when it is needed.** Handshake 1 stays the path of every other connection, so handshake 2's code runs only in a recovery. The machine chooses it from the hub's signed list, so a party in the middle can neither hide it nor push a recovering machine onto handshake 1, where it would only be refused.

## Decided

1. **The path and its labels.** `/sync/v2` takes the messages, fields, encoding, bounds, binding kinds and order of handshake 1. The messages signed for one connection (hub proof, agent proof, `pair`, `paired`, `hub-signed`, `agent-signed`, `hub-refused`) take labels starting `ladderback-sync-v2 `, so none verifies on the other path. `handover`, `recovery-handover` and `recovery-rotation` keep their `ladderback-sync-v1 ` labels: each is signed once and stored, carries no nonce or binding, and verifies the same on both paths.
2. **`Proof { counter, machine_key, machine_proof }`.** `machine_key` is the machine's public key, its 32 raw bytes as unpadded base64url. A hub that registered the machine checks the proof against the registered key, and a `machine_key` other than that one is refused `proof-refused`, as a proof under a wrong key is. Only a machine in decision 185's intake is checked against the key it sent; on `/sync/v1` later, a machine in the intake is checked against each key the intake holds under its ID.
3. **The hub's list.** A hub that speaks handshake 2 lists 1 and 2 in `hub_handshakes`, which its proof signs.
4. **When a machine uses it.** A machine connects on `/sync/v1`. When that `Challenge` carries a recovery handover the machine follows, and its signed `hub_handshakes` names 2, the machine closes before `Proof` and connects again on `/sync/v2`, where it follows the handover again and sends `Proof` with its key. A 404 on `/sync/v1` sends it to `/sync/v2` too, so a hub that has dropped handshake 1 is still reached. Otherwise it stays on handshake 1. For handshake 2 this replaces decision 120's "tries the newer path first".
5. **A 404 on `/sync/v2`.** When the hub's signed list names 2, the machine refuses it as `handshake-hidden`, as decision 120 has it, sends no `Proof` and tries again later.
6. **A hub that doesn't list 2.** The machine follows the recovery on handshake 1. A hub that doesn't know it refuses it `proof-refused`, and the machine pairs with a token, as today.
7. **Both in a release.** A release speaks handshakes 1 and 2. Dropping handshake 1 is a breaking change, as dropping a protocol is under decision 88: before 1.0 under its amendment of 2026-11-25, and from 1.0 not before 6 months after the first release that builds this decision (item 4), whose machines reach a hub that speaks only handshake 2.

## Chosen here, not by the maintainer

The maintainer's brief is silent on these. Each is the safest option found; the maintainer may change any of them.

- **Handshake 1 first, then handshake 2.** The brief has a machine try handshake 2 first only when it follows a recovery, which it learns only from a `Challenge`; so it learns that on handshake 1 and connects again (item 4). Closing before `Proof` spends no counter, and the abandoned challenge expires as any does.
- **A `machine_key` other than the registered one is refused** (item 2), rather than ignored, so a proof never carries a key the hub didn't check.
- **The stored handover messages keep their labels** (item 1), so a recovery or a handover signed before this decision verifies on handshake 2.
- **Handshake 2 keeps `Pair` and `Paired`,** though a machine pairs on handshake 1, so pairing survives the day handshake 1 is dropped.
- **A 404 on `/sync/v1` tries `/sync/v2`** (item 4), and **decision 88's window counts handshakes too** (item 7), measured from the release whose machines do that.

## Consequences

- **Two handshakes to keep and test.** Decision 120's tests of handshake 1 ("Tests that pin it") run on both paths, with fixed vectors for the new labels, and each release's code speaks both.
- **A recovering machine makes one more connection,** the handshake 1 `Challenge` that shows it the recovery, before handshake 2.
- **A proxy that forwards only `/sync/v1`** hides handshake 2, and a recovering machine refuses it as `handshake-hidden`; §7.1 already says to forward the whole `/sync/` prefix.
- **A machine or hub of a release before the one that builds this decision** never uses handshake 2: a machine the recovered hub doesn't know pairs with a token.

## Amends

- **Decision 120,** "The handshake" and "Versions": the handshake family has two members, handshake 1 is frozen, and a machine uses handshake 2 only as item 4 says. Where 120 offers a later key-exchange group set, or a Noise KK handshake, "on `/sync/v2`", that now means the next path, `/sync/v3` or later.
- **Decision 88:** a release speaks handshakes 1 and 2, and dropping handshake 1 follows item 7.
- **§7.1,** "External", and **§7.2,** "Versions": the same.

## Rejected

- **An optional key field in handshake 1's `Proof`,** as first recorded in decision 185: it changes the frozen handshake in place.
- **Changing handshake 1 in place as a breaking change** under decision 88's amendment: every machine and hub would have to move together, which a frozen handshake 1 never asks.
- **Trying `/sync/v2` first on every connection,** as decision 120's general rule has it: the new code would run on every connection for a field only a recovery needs, and a hub that speaks only handshake 1 would answer each with a 404 first.
- **A message of its own after `proof-refused`, carrying the key:** a new message in the handshake family is a change to handshake 1 too.

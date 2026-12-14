# Decision 203: Handshake 1 carries the recovery chain and the machine's key

**Handshake 1, at `/sync/v1`, changes in place and gains two required fields: `Challenge.recoveries`, the hub's kept `recovery-handover` and `recovery-rotation` statements, at most 8, an empty list when there are none; and `Proof.machine_key`, the machine's public key, which the machine proof's signed bytes already hold. No `/sync/v2` and no handshake 2 are built. Before 1.0 every protocol and API stays at version 1 and changes in place, a change that breaks older instances included; from 1.0 the versioning rules apply as written** (recorded 2026-12-03, the maintainer's rule of 2026-12-03; #1468, part of #1466; §7.2). It supersedes [decision 188](188-handshake-2-adds-a-machines-key-to-its-proof.md), which was never built.

**Amended 2026-12-12 ([decision 219](219-a-hub-says-when-it-refuses-a-machines-connection.md), #2031):** a frame the hub can't read closes `version-mismatch` and the hub's release unless the machine's `Connect` named the hub's own build.

**Amended 2026-12-14 (#2212):** `Connect`, `Challenge`, `Hello` and `Welcome` gain an optional `reads` list, the message shapes each side reads ([§7.2.3](../multi-machine/versions.md), "Reads lists"). A side sends a new shape only when its peer listed it, and every new field is optional with a stated meaning when absent; this answers "Optional fields for compatibility" below for later shapes, not for this decision's two fields. A list is never refused: a reader takes its first 16 names, passes over longer and unknown ones, and so downgrades a later build that lists more rather than refusing it; the frame's bound bounds what it reads.

## Why

- **Recovery has to reach a machine.** A machine follows a recovery from its pinned recovery key ([decision 120](120-agent-hub-connection-security.md), "Rotation, recovery and the handover chain"), so it needs the hub's recovery statements before it checks the hub key. The `Challenge` that shipped in 0.6.0 carries none. A hub recovered onto an empty disk needs a machine's key to hold it pending ([decision 185](185-a-hub-recovered-onto-an-empty-disk-takes-its-machines-back-pending.md)), and the `Proof` that shipped carries none either.
- **The maintainer's rule.** Before 1.0, everything stays at version 1 and is changed in place; an existing instance is updated by a custom script when its data needs it (2026-12-03). Decision 188 froze handshake 1 and added a second path so that paired machines kept working; that cost is no longer one this project pays before 1.0.
- **It stays exercised.** The recovery code runs on every connection, with an empty list on a hub never recovered, not only in a rare recovery, so a fault in it shows at once rather than on the day it is needed.
- **Less to get wrong.** There is no second handshake path, no reconnect after a `Challenge`, no `handshake-hidden` downgrade to guard on the way to a recovery, and no later removal of handshake 1 to plan.

## Decided

1. **`Challenge { hub_nonce, hub_key, hub_handshakes, hub_proof, handovers, recoveries }`.** `handovers` is the hub's rotation handovers of decision 120, at most 8, as that decision has them; ordinary rotation isn't built, so a hub sends an empty list until it is. `recoveries` is the list the hub keeps in `hub-recoveries`, oldest first, at most 8, each recovery as its number, its time, the old and new recovery keys, the new hub key and the two signatures. It is required: a hub never recovered sends an empty list. The statements keep their `ladderback-sync-v1 ` labels and carry no nonce or binding, so `hub-proof` doesn't sign the list.
2. **`Proof { counter, machine_key, machine_proof }`.** `machine_key` is the machine's public key, its 32 raw bytes as unpadded base64url. It is required on every `Proof`, of a paired machine too.
3. **How a hub uses `machine_key`.** A hub that registered the machine checks the proof against the key it registered and ignores `machine_key`. Only a machine the registry doesn't know, during decision 185's intake, is checked against the key it sent, and held pending under it.
4. **When the two keys differ.** A registered machine's `Proof` whose `machine_key` isn't its registered key is judged by the registered key alone: a proof that verifies under it is accepted and the other key is neither stored nor logged; one that doesn't is refused `proof-refused`, as today. A key that changed is a re-key, by pairing again (decision 120).
5. **`hub_handshakes` lists only 1, and is kept.** It stays a signed field of `hub-proof` and `Welcome`. Removing it would change those signed bytes, their fixed vectors and the wire for no gain, and a set that names 1 alone makes the fallback and `handshake-hidden` rules of decision 120 idle until a later path exists. From 1.0, a new path uses it as decision 120 has it.
6. **The version rule.** Before 1.0, every protocol, handshake and API keeps version 1 and changes in place, with no new path or version number. A change that breaks older instances is allowed, with an entry under **Breaking** in `CHANGELOG.md` and its upgrade step. From 1.0, the versioning rules of decisions 88 and 120 apply as written.

## Upgrading

- **The hub first, then its machines,** as the upgrade notes already say. Both must run the release that builds this decision. An upgraded hub can't read an older machine's `Proof`, which lacks `machine_key`, and closes the connection with `protocol-error` (since [decision 219](219-a-hub-says-when-it-refuses-a-machines-connection.md), `version-mismatch` and the hub's release); that machine says it couldn't connect and keeps backing up locally ([decision 88](88-hub-and-agent-version-compatibility.md), item 6) until it is upgraded.
- **A machine upgraded first** can't read an older hub's `Challenge`, which lacks `recoveries`. It closes before `Proof`, sending nothing, and keeps backing up locally until the hub is upgraded.
- **No compatibility path is kept,** in either direction. Nothing stored changes here: the pin, the registry and the key files keep their form. Should an existing instance ever need data changed for this, a custom script updates it, as the maintainer's rule has it.

## Security

- **`recoveries` can only be stripped.** Each statement is signed by the recovery key before it, and a machine checks the chain from its pinned recovery key, so a party in the middle can't add or change one. It can drop the list, which only delays a recovery: a denial of service the handshake already allows, since that party can drop the connection.
- **`machine_key` is bound by the proof only where it is used.** The machine proof signs the machine's key with the nonces and the binding, but that binds the key only when the hub verifies the proof against it, which is for a machine the hub doesn't know: a party in the middle can't swap it then without breaking the proof. For a registered machine the hub checks the registered key and ignores `machine_key` (item 4), so the field binds nothing there. A hub trusts it only for a machine it doesn't know, which then waits pending for a person who compares fingerprints (decision 185); a registered machine is checked as item 4 says.

## Chosen here, not by the maintainer

The maintainer's rule settles the versioning. These follow from it; each is the safest option found, and the maintainer may change any of them.

- **`hub_handshakes` kept** (item 5), the smaller change and the one 1.0's first new path needs anyway.
- **A differing `machine_key` ignored for a registered machine** (item 4), rather than refused as decision 188 had it: the registered key alone decides, as it always has, and a refusal would add a code path that proves nothing more.
- **`machine_key` on every `Proof`,** not only in the intake, so the field is never optional and the path is the same on every connection.

## Consequences

- **One handshake to build and test.** Decision 120's tests of handshake 1 ("Tests that pin it") cover both fields, with fixed vectors for a `Challenge` with recoveries and a `Proof` with its key.
- **A release that builds this breaks machines a release behind** until they are upgraded; the release's **Breaking** entry says so, with the order above.
- **Every `Challenge` grows** by its two lists. At their largest, 8 recoveries of about 590 bytes each and 8 handovers of about 250, every number and time at its most, a `Challenge` is 5,974 bytes of JSON (`api::sync`'s `the_largest_challenge_fits_a_frame` measures it). That is over the 4 KiB frame bound, so the frames of the handshake get a bound of their own, 8 KiB (`MAX_HANDSHAKE_FRAME_BYTES`); every frame after the proofs stays under 4 KiB (decision 120, "Bounds before the proofs").

## Amends

- **Decision 88,** its amendment of 2026-11-25: before 1.0 the protocol, the handshake and the API stay at version 1 and change in place, with no new path or version number; from 1.0 the rules apply as written. Its amendment by decision 188 no longer holds.
- **Decision 120,** "The handshake", "Bounds before the proofs" and "Versions": `Challenge` carries `handovers` and `recoveries` and `Proof` carries `machine_key`; a handshake frame may be 8 KiB; before 1.0 the handshake changes in place on `/sync/v1`; a later key-exchange group set or Noise KK handshake, offered "on `/sync/v2`", is offered on a new path only from 1.0.
- **Decision 122,** "Decided": its rule that a handshake's label and path never change in place holds from 1.0; before it the handshake changes in place.
- **Decision 185,** item 3: the machine sends its key in handshake 1's `Proof`, not on handshake 2.
- **Decision 186,** "Rejected": handshake 1 is no longer frozen; the statement stays rejected because the exporter binding already proves the certificate key.
- **§7.1** and **§7.2:** the same.

## Rejected

- **Handshake 2 at `/sync/v2`** (decision 188): a second path, a reconnect after `Challenge` and a downgrade check, kept for compatibility the maintainer's rule doesn't ask for before 1.0, with its code run only in a rare recovery.
- **Optional fields for compatibility:** each would add a branch for an absent field that a release which builds this never sends, and an older peer is refused anyway at the other field.

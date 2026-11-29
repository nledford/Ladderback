# Decision 186: A machine follows its hub to a new TLS key, never to a new address

**When the hub's certificate key at an address a machine already knows isn't the one the machine pinned, the machine tries that address again over TLS 1.3 without the pin, offering only the hybrid key exchange, and goes on only if the hub's proof, bound to that session's `tls-exporter`, proves a hub key the machine already trusts: its pin, or a key its pin's handover chain or its recovery chain reaches. It then pins the new certificate key from a transport statement the hub signs for that session, and sends nothing else first. A hub at a new address is reached only at an address the machine is given: a stable name, recommended at pairing and on the Recovery Kit, or the person's own address setting (`ladderback pair <address>`)** (recorded 2026-11-29, decided by the maintainer's delegation of 2026-11-29; #1470, part of #1466; §7.1, §7.2).

## Why

- **The gap.** With built-in TLS, every machine pinned the hub's certificate key at pairing. A hub rebuilt after its disk died has a new TLS key, so its machines refuse the connection before `Challenge`, where the recovery handover arrives. [Decision 120](120-agent-hub-connection-security.md) priced a new TLS key at "a new address statement or a re-pairing", and a dead hub can sign neither.
- **The binding proves the hub without the pin.** A kind 1 proof covers the session's `tls-exporter` value (decision 120, "Binding to the TLS session"), so it verifies only on a session whose server end is the hub itself. A party in the middle terminates a session of its own, and the proof the real hub signs for its own session fails on the machine's.
- **The hub key is already the identity.** Behind a proxy it is the whole of it (decision 120), and a holder of a leaked hub key could already publish an address with a certificate key of its own in a transport statement. A recovery handover ends that key's trust, and with it the retry's.
- **Nothing before the pin.** The machine sends `Proof`, `Hello` and its reports only once it has pinned the new key, so a server that fails a check learns no more of the machine than its `Connect` tells.
- **No new address by itself.** A new address must be signed by a hub key the machine trusts, and the machine meets the rebuilt hub's key only once it reaches it. So the address is given: a stable name the person keeps pointing at the hub, or `ladderback pair <address>` on each machine.

## Decided

1. **When.** A machine retries when a pinned address it knows, the token's, one the person set, or one a transport statement listed, presents a certificate key other than the pinned one. An address behind a CA certificate (kind 0) is unchanged.
2. **How.** It opens the same address again with TLS 1.3 only, `X25519MLKEM768` alone, as every kind 1 connection offers, and a verifier that takes any certificate key but still checks the TLS 1.3 `CertificateVerify` signature. It sends `Connect` with binding kind 1 and checks the hub's proof under that session's exporter value, against its pin or a key its handover or recovery chain reaches, as at any connection (decision 120). A failed check closes the connection: the machine sends nothing more, keeps its pin and says what it says today.
3. **The pin.** The hub's signed statement names the certificate key it serves. The machine pins it for the address it dialed only when it is this session's certificate key, writing `hub-pin` before it sends `Proof`; the handshake then goes on as on any pinned connection.
4. **A new address.** Nothing finds it. The token's dialog and `ladderback pairing-token` recommend a stable name over an IP address, and the Recovery Kit says the same, and that a hub rebuilt at another address is set on each machine with `ladderback pair <address>`. An address given that way is a known address, so a new TLS key there goes through the same retry.

## Chosen here, not by the maintainer

The maintainer's decision is silent on these. Each is the safest option found; the maintainer may change any of them.

- **The statement rides in `Challenge`.** "Nothing else first" puts it before `Proof`, and the hub's `TransportStatement` is a message after the handshake. So `Challenge` gains an optional field: the fingerprint of the certificate key the hub serves on this listener, signed by the hub key under a label of its own (`ladderback-sync-v1 tls-statement`) over the hub key, the machine ID, both nonces, the binding and the fingerprint. An older machine ignores the field (decision 120, "Versions"); the handshake's label and path are unchanged. It tells a stranger only the key the TLS handshake already showed it.
- **A hub that sends no statement** (one older than this decision) leaves the machine on its old pin, refusing as today.
- **Only the address dialed is pinned again.** Another address that held the old key goes through the same retry when it is tried.
- **One retry per attempt.** An address that presents a key the hub's proof doesn't back costs one more handshake per attempt, within the backoff (§7.2, "Retries").

## Consequences

- **A hub rebuilt with a new TLS key at the same name gets its machines back with no step on them,** whether after `hub-recover` ([decision 185](185-a-hub-recovered-onto-an-empty-disk-takes-its-machines-back-pending.md)) or after a reset of the TLS key with the hub key intact, which no longer names machines that must pair again (decision 120, "The hub never makes a replacement by itself"; the reset isn't built).
- **`hub-key` alone now moves a machine's TLS pin.** A party with the hub key and a place in the network could already pose as the hub behind a proxy address, and point machines elsewhere by a transport statement; at a pinned address it also needed `hub-tls-key`, which sits beside `hub-key` in the same folder and backups. Now it doesn't. A recovery ends it, as for every use of a leaked hub key.
- **A server that presents another key learns the machine's `Connect`:** its machine ID, which is public in its snapshots' tags (decision 120, "Pairing"), a nonce and the binding kind.
- **A machine of a release before the one that builds this decision doesn't retry:** it refuses the new key as before, and pairs again or is updated first.
- **A hub at a new address** with no stable name costs a command on each machine; a dead hub can't announce it.

## Scenario

```gherkin
  Scenario: A hub rebuilt with a new TLS key at the same name gets its machines back
    Given a laptop paired with a hub over built-in TLS at "https://hub.home.arpa:9899"
    When the hub is rebuilt with a new TLS key at the same name, with its hub key intact
    Then the laptop tries the address again without the pin, on the hybrid key exchange
    And it pins the new certificate key the hub's signed statement names
    And it reports to the hub again, with no pairing token
```

## Amends

- **Decision 120,** "The hub key": a new TLS key no longer costs a new address statement or a re-pairing, and `Challenge` gains an optional signed statement of the certificate key.
- **Decision 121,** "The Recovery Kit" and the token's dialog: both recommend a stable name, and the kit says how a hub at another address is given to each machine.
- **§7.2,** "The handshake on the wire": the retry and the statement in `Challenge`.

## Rejected

- **Deriving the TLS key from the recovery seed:** `hub-recover` would recreate the same fingerprint, but a leaked TLS key could then never be replaced without re-pairing, and the TLS key would hang on the root key.
- **Documentation only:** every machine pairs again whenever a TLS key is lost.

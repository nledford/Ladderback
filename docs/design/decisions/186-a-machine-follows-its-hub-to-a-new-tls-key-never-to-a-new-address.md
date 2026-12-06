# Decision 186: A machine follows its hub to a new TLS key, never to a new address

**When the hub's certificate key at an address a machine already knows isn't the one the machine pinned, the machine tries that address again in a full TLS 1.3 handshake without the pin, offering only the hybrid key exchange, and goes on only if the hub's proof, bound to that session's `tls-exporter`, proves a hub key the machine already trusts: its pin, or a key its pin's handover chain or its recovery chain reaches. It then pins the certificate key that session presented, for that address, before it sends anything else; the handshake is unchanged. A hub at a new address is reached only at an address the machine is given: a stable name, recommended at pairing and on the Recovery Kit, or `ladderback pair <address>`** (recorded 2026-11-29, decided by the maintainer's delegation of 2026-11-29, revised the same day with the maintainer's approval; #1470, part of #1466; §7.1, §7.2).

## Why

- **The gap.** With built-in TLS, every machine pinned the hub's certificate key at pairing. A hub rebuilt after its disk died has a new TLS key, so its machines refuse the connection before `Challenge`, where the recovery handover arrives. [Decision 120](120-agent-hub-connection-security.md) priced a new TLS key at "a new address statement or a re-pairing", and a dead hub can sign neither.
- **The binding proves the certificate.** In kind 1 the hub's proof signs the session's `tls-exporter` value (RFC 9266; decision 120, "The signed messages" and "Binding to the TLS session"). TLS 1.3 derives that value from the session's master secret over the handshake's transcript, which holds the server's `Certificate` and `CertificateVerify`. So a proof that verifies on this session shows that the holder of the hub key terminates this very session, under the certificate key it presented and proved it holds. A party in the middle terminates a session of its own, and the proof the real hub signs for its session fails on the machine's.
- **A full handshake only.** A resumed TLS 1.3 session sends no `Certificate`, so its exporter vouches for no certificate key. The retry offers no ticket and no pre-shared key, keeps no session cache, and refuses a session that presented no certificate. Ladderback's client for a hub already offers neither resumption nor early data: the first is off as built, the second by decision 120 ("Scope"). A key update later in the session changes the traffic keys, not the exporter.
- **No new handshake.** Every hub that serves kind 1, 0.6.0 included, binds its proof to the exporter, so the retry changes nothing on the wire. What shows a machine a new TLS key with the hub key intact is on the hub's side and not built yet: decision 185's recovery and decision 120's reset of the TLS key.
- **The hub key is already the identity.** Behind a proxy it is the whole of it (decision 120). At a pinned address a holder of a leaked hub key also needed `hub-tls-key`, which this decision gives up (Consequences). A recovery handover ends that key's trust, and with it the retry's.
- **Nothing before the pin.** The machine sends `Proof`, `Hello` and its reports only once it has pinned the new key, so a server that fails a check learns no more of the machine than its `Connect` tells. The one exception is an address the person gives with `ladderback pair <address>` that the pin doesn't hold yet, where the key is written after `Proof` ("One exception to Decided 3", below).
- **No new address by itself.** A new address must be signed by a hub key the machine trusts, and the machine meets the rebuilt hub's key only once it reaches it. So the address is given: a stable name the person keeps pointing at the hub, or `ladderback pair <address>` on each machine.

## Decided

1. **When.** A machine retries when a pinned address it knows, the token's, one the person set, or one a transport statement listed, presents a certificate key other than the pinned one. An address behind a CA certificate (kind 0) is unchanged.
2. **How.** It opens the same address again in a full handshake: TLS 1.3 only, `X25519MLKEM768` alone, as every kind 1 connection offers, no resumption and no early data. Its verifier takes any ECDSA P-256 key, in a certificate of its own with no chain, and checks the TLS 1.3 `CertificateVerify` signature as the pinned verifier does, so the key it pins is one a pinned connection can verify. It sends `Connect` with binding kind 1 and checks the hub's proof under that session's exporter value, against its pin or a key its handover or recovery chain reaches, as at any connection (decision 120). A failed check closes the connection: the machine sends nothing more, keeps its pin and says what it says today.
3. **The pin.** Once the proof holds, the machine pins the certificate key the session presented for the address it dialed, writing `hub-pin` before it sends `Proof`; the handshake then goes on as on any pinned connection.
4. **A new address.** Nothing finds it. The token's dialog and `ladderback pairing-token` recommend a stable name over an IP address, and the Recovery Kit says the same, and that a hub rebuilt at another address is set on each machine with `ladderback pair <address>`. An address given that way is a known address, so a new TLS key there goes through the same retry.

## Chosen here, not by the maintainer

The maintainer's decision is silent on these. Each is the safest option found; the maintainer may change any of them.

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
    Then the laptop tries the address again without the pin, in a full handshake on the hybrid key exchange
    And it pins the certificate key of the session whose exporter the hub's proof signed
    And it reports to the hub again, with no pairing token
```

As built (`features/fleet/following_a_new_tls_key.feature`), the hub's name is `localhost`, which the test's computer resolves. The laptop, approved before the rebuild, reports to the hub again when its `hub-status` says the hub approved it, and pins the key the rebuilt hub serves. The full handshake on the hybrid alone, and the binding to that session's exporter, are proved by the TLS adapter's tests and the scenarios beside it.

One exception to Decided 3, as built: at an address the person gives with `ladderback pair <address>` that the pin doesn't hold yet, the new key is written with the address once the `Welcome` holds, after `Proof`. That is safe: the hub already proved a key the machine trusts on that very session, and an address given that way is kept only once its `Welcome` holds (decision 120, "Addresses and the transport statement"). At an address the pin already holds, the key is written before `Proof`.

## Amends

- **Decision 120,** "The hub key": a new TLS key no longer costs a new address statement or a re-pairing.
- **Decision 121,** "The Recovery Kit" and the token's dialog: both recommend a stable name, and the kit says how a hub at another address is given to each machine.
- **§7.2,** "The handshake on the wire": the retry.

## Rejected

- **Deriving the TLS key from the recovery seed:** `hub-recover` would recreate the same fingerprint, but a leaked TLS key could then never be replaced without re-pairing, and the TLS key would hang on the root key.
- **Documentation only:** every machine pairs again whenever a TLS key is lost.
- **A signed statement of the certificate key in `Challenge`,** as first recorded here: the exporter binding already proves the certificate key, and the statement would change handshake 1 in place, which decision 188 froze; [decision 203](203-handshake-1-carries-the-recovery-chain-and-the-machine-key.md) lets handshake 1 change in place before 1.0, and the statement stays rejected for the first reason.

# Decision 195: When the pairing form guesses the hub's own certificate

**The hub offers its own certificate first, and the pairing form guesses it, only when the page came over the hub's built-in TLS, the hub serves its own certificate, and the page's `Host` strictly matches the hub's own address: one of the names its certificate carries, in any case, at the port it listens on, an IPv6 address in brackets, and 443 when the `Host` names no port. Otherwise it offers a certificate authority's. The form follows the hub's answer, with Change** (recorded 2026-11-30, #1859).

## Why

The hub chose the certificate it offered first from the transport: its own whenever the page came over its built-in TLS. A reverse proxy at `https://ladder.example.com` that re-encrypts to the hub's built-in TLS on `192.168.1.10:9898` reaches the hub over that TLS, so the form guessed the hub's own certificate for the proxy's address. A machine given that token connects to the proxy, sees the proxy's certificate, and the pin fails: pairing is refused, and nothing said the guess was wrong. A pinned token can never verify at the address of a proxy that ends TLS itself, since the machine meets the proxy's certificate there, not the hub's (decision 120). The guide already said the guess follows the address the page was opened at; the code didn't.

Only the page's address tells the two apart. The certificate's names alone don't: `--allowed-host` lists the names a proxy's `Host` uses too, and they are in the certificate. The port does: a proxy serves its own port, usually 443, and the hub its listening port.

## Decided

- **A pure rule in the domain.** `HubOwnAddress` holds the port the built-in TLS listens on, as the listener bound it (a `--listen` port of 0 leaves it to the system), and the names its certificate carries. `matches` says whether a page reached over `https` at a `Host` came in at that address. A plain `http://` page never did: it shows no certificate to pin. It reads a `Host` as a token's address is read (decision 121's route), so both agree on brackets and default ports.
- **The hub's route decides.** `GET /api/v1/hub` answers `certificate: "pinned"` only over the built-in TLS, with the hub's own certificate, at its own address; `"ca"` otherwise. It reads the page's address from its `Host`, or from its request line when it has none, as the request checks do. Its other fields and the token it makes are unchanged, and nothing is written: the wire is unchanged.
- **The form follows the answer.** It already took the certificate it guesses from the route, and Change still opens the address and the certificate choice.

## Residual

The rule is strict, so it guesses wrong in two cases, and both fail closed (decision 186), with Change to correct the guess:

- **A proxy that ends TLS itself at the hub's exact name and port** gets the hub's own certificate guessed, since every allowed host is in the certificate. Its pinned token fails when a machine meets the proxy's certificate.
- **The hub reached at another port or straight through,** by port remapping (Docker's `--publish 443:9898`, a router's forward) or a proxy that passes TLS through untouched, gets a certificate authority's guessed, though a pinned token would verify there: the machine checks the pinned certificate's key, not its names or port. A machine given the guessed token refuses the hub's own certificate, which no certificate authority signed.

## Amends

- **Decision 121, "The hub's dialog":** the kind no longer defaults to the listener the page came in on, but to the hub's own certificate only at the hub's own address, as above.
- **Decision 193, answer 4:** the certificate the form names with its guessed address is the one the hub offers first under this decision.

## Rejected

- **Trusting `Forwarded` or `X-Forwarded-*`,** which any device on the network can forge (decision 182) and which would need a trusted-proxy setting.
- **Never guessing the hub's own certificate,** which asks every person on the default deployment, without a proxy, the question decision 193 removed.
- **A setting naming the hub's own address,** which the certificate's names and the listening port already give.
- **Keeping the transport's guess and documenting it,** which keeps a guess that can never verify.

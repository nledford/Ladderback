# Decision 214: A trusted proxy proves itself by its connection

**Ladderback can accept one configured admin account from an authenticated reverse proxy, on each request, but only when the proxy proves itself by its connection: on Ladderback's proxy socket, a Unix socket, as the one operating-system account `trusted-proxies` names (`"unix:<account>"`). An IP address proves nothing and is refused** (§10.1, #339). The [guide](../../guide/remote-access.md#sign-in-through-a-trusted-reverse-proxy) describes what the person configures on both ends.

**Amended by [decision 242](242-the-tray-is-a-second-binary-on-a-local-socket.md)** (2026-12-18, #1351): the proxy socket's listener code becomes a general Unix-listener module that also serves the daemon's **local socket**. The two stay separate sockets: `socket-group` would otherwise open the local client's access to the group. One thing changes for the proxy socket: its `Drop`, which removed the file at its path unconditionally, removes it only while it is still the socket it bound (its device and inode), as the shared module does for both. Its folder rules, `closed_to_others` included, are unchanged.

## Why

- Authelia and Authentik can already authenticate a person before a request reaches Ladderback. A single `Remote-User` contract works with either, without implementing an identity protocol or creating another user database.
- Ladderback is a single-admin service, not a multi-user service. Authorizing one exact account is narrower than trusting any signed-in user at the identity provider.
- On a Unix socket the system, not the client, says which account connected (`SO_PEERCRED` on Linux, `getpeereid` on macOS), and the socket's file mode keeps other accounts from connecting at all. Default deployments are a person's machines on a home network ([decision 182](182-the-default-deployment-is-a-home-network.md)), where the network's other devices are untrusted: an address is something any of them can take.
- A browser still needs a session for CSRF protection, but proxy sign-in must not turn that session's cookie into a credential that works without the proxy. The cookie is usable only with a fresh assertion on the socket, and the daemon never stores the session.
- The admin password still protects actions that require step-up and offers a way in when the proxy is down. Existing API tokens and agent connections keep their own authentication. A proxy session can't create an API token, which would outlive the browser session and work without the proxy.
- Every request on the socket counts sign-in waits under one fixed address, `0.0.0.0:0`, which is not loopback, so all proxied browsers share one wait as they did behind one proxy address, and no loopback rule applies to them.

## Rejected

- An IP address, a subnet or a host name in `trusted-proxies`, loopback's included. A device that takes the proxy's address by ARP spoofing, or while the proxy is off, would be the admin, and so would every client behind an address that stands for many: a container bridge's gateway, a NAT. Loopback TCP is every process on the machine. An old address entry stops the start with a message naming the socket mode; there is no shim.
- A forwarded client address as identity, and a client-supplied identity header that the proxy doesn't replace.
- A shared-secret header between the proxy and Ladderback: it is one more secret to keep out of argv, environments and logs (I4), and it proves nothing about the connection it arrives on.
- A client certificate pinned in `trusted-proxies`, for a proxy on another host: not in this decision; a later change adds it for hubs, which serve TLS. Until then a proxy on another host can't use proxy sign-in.

## Risk that remains

- Anyone who runs as the proxy's account, or as root, is the admin through the socket, as they can already read the proxy's own secrets. With `socket-group`, any account in that group can connect; only the proxy's account is trusted, and another account's `Remote-User` is ignored and logged once.
- A compromise of the proxy itself, or of the identity provider behind it.
- Changes take effect at the next start, like the rest of `[serve]`.

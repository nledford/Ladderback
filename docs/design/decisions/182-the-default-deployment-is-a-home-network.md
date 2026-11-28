# Decision 182: The default deployment is a home network with no access from the internet

**Ladderback's default deployment is a person's own servers and computers on their own local network, with no access from the internet. Security work weighs a finding by what it reaches in that deployment first** (recorded 2026-11-28; the rule is "Who is trusted" at the top of §10, beside decision 99).

**The maintainer's guidance:** keep the default security profile in mind: a user self-hosts Ladderback on their own servers, on their own LAN, without external WAN access.

**What this changes.** A review rates each finding against the default deployment. One that needs the daemon reachable from the internet, or needs one of the person's own machines already compromised, is low unless it reaches further than that. For example, a hub holding the hub key is the person's own server, so what that hub can make a machine do is bounded by decision 176, and its tests pin those bounds. A rate limit that only defends against that hub isn't a fix.

**What it doesn't change.** The local network is not trusted. Other devices on it, such as a guest's phone, a smart TV, or a compromised computer, are "other machines that can reach the address the daemon listens on" (§10). Every request check, sign-in, the hub's signatures and pinned TLS stay as they are, and I4 holds regardless. Access from the internet, through a reverse proxy or a tunnel the person runs, stays supported; the rules §10 gives for it stand, and a finding that reaches the internet-facing setup is weighed by what it reaches there. No existing defense is removed by this decision.

**Why** (the design's reasoning from that guidance): review time is finite, and a severity scale with no deployment behind it ranks a compromised home server's reach alongside an attack from the internet. Naming the default keeps the effort on what most people actually run, without leaving the less common setups undefended.

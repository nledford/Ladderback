### 4.3 Hub

This section decides what the hub adds to what an agent has.

Everything an agent has, plus:

- **Agent registry**: agent ID, identity public key, hostname (unique), version, last seen, online status, clock offset.
- **Aggregated op log.** It receives operation records and summaries from agents. Raw logs stay on the agent and are fetched on demand.
- **Dashboard** (built in part; #569, #1440, #1463, [decision 149](../decisions/149-the-hubs-dashboard.md)). `GET /api/v1/hub/dashboard` answers each approved machine, oldest approved first: whether it is online, the hub holding its sync connection ([decision 159](../decisions/159-long-lived-hub-connections.md)), when the hub last heard from it, its time zone when it told one, how many of its reports the hub let go of past the cap, its 10 latest operations, newest first, folded from its 40 newest reports, its plans as it last reported them, and the latest progress of the operation it runs (§7.2).
  - The hub tells its browsers when a machine starts waiting for approval, is approved, is removed or rejected, comes online or goes offline, reports an operation, its plans or a progress, or has its claims decided (`MachinePending`, `MachineApproved`, `MachineRemoved`, `MachineOnline`, `MachineOffline`, `MachineReported`, `MachinePlans`, `MachineProgress`, `MachineClaims` on `/api/v1/events`; [decision 154](../decisions/154-removing-a-machine.md)), only on a session's stream or the browser's with sign-in off, never an API token's or an AI agent's.
  - Each machine carries `coverage`, the answer the status summary gives, the hub deciding on its own clock ([decision 198](../decisions/198-a-machine-needs-attention-when-it-isnt-covered.md)): why it needs attention, its last good backup and `review-at`, when the page reads it again, counted from the answer's `read-at`, when the hub read it. A machine approved but not yet reporting its plans is given 15 minutes from its approval; one before decision 198, which tells no plan's overdue instant, keeps decision 175's rule, a plan more than 5 minutes past its next run. A hub before decision 198 leaves `coverage` and `read-at` out.
  - Each machine carries `refused-claims`, the claims of its last report the hub refused ([decision 210](../decisions/210-a-paired-machine-says-why-its-maintenance-is-paused.md)): the repository by the hub's alias, else its short ID; `held`, with the holder's hostname, none once the hub removed it, and then `until`, when its lease stops binding; or `shared`. The hub tells `machine-claims` after each report it answers that may change them.
- **Plan registry.** Agents publish their plans (minus secrets), so the hub knows the retention policy for each `ladderback-plan` tag.
- **Repo ownership registry.** It maps each rustic repository ID to its single maintenance owner (I1, §7.3).
- **Maintenance runner** for **hub-managed repos** (§7.3): forget, prune and check, serialized per repo by `OperationStore::try_start` (I7).
- **Downloads.** For hub-managed repos, the hub opens the repository with its own secret and streams `dump` output to the browser. No file contents cross the sync protocol.
- **Notifications** (§11).
- **Remote control** (milestone 5): "run now", cancel, and restore into a new folder on agents that allow it (§10.4). Plans are **view-only from the hub** in v1. Editing them from the hub is a post-v1 feature, opt-in per agent (§16, decision 2).

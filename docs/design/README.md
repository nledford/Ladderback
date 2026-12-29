# Ladderback — Technical design

> **Status:** Draft v0.6 · 2026-11-08
> **Name:** Ladderback (binary `ladderback`). A ladderback is a rustic chair style, a nod to Backrest. Ladderback is inspired by Backrest, never derived from it: Backrest is GPL-3.0, this project is MIT OR Apache-2.0.

A self-hosted backup manager for [rustic](https://rustic.cli.rs). It provides a web UI for connecting repositories, defining backup plans and schedules, and watching backup status and errors across several computers. Think "[Backrest](https://github.com/garethgeorge/backrest), but built on `rustic_core`". It is written from scratch in Rust, and the frontend is written in Leptos.

## Contents

The design is split by topic. A `§N` or `§N.N` mentioned anywhere in the repository points at the heading with that number below.

- [0. Invariants](#0-invariants)
  - [Safety invariants](#safety-invariants)
  - [Accessibility invariants](#accessibility-invariants)
- [1. Scope](#1-scope)
  - [Relationship to Backrest](#relationship-to-backrest)
- [2. Background: what we build on](background.md#2-background-what-we-build-on)
  - [2.1 `rustic_core` (library, Apache-2.0 OR MIT)](background.md#21-rustic_core-library-apache-20-or-mit)
  - [2.2 Why lock-free matters](background.md#22-why-lock-free-matters)
  - [2.3 Leptos](background.md#23-leptos)
- [3. Architecture](architecture.md#3-architecture)
  - [3.0 Runtime topology](architecture.md#30-runtime-topology)
  - [3.1 Domain model (DDD)](architecture.md#31-domain-model-ddd)
  - [3.2 Code architecture: hexagonal, with a DDD core](architecture.md#32-code-architecture-hexagonal-with-a-ddd-core)
- [4. Components](components.md#4-components)
  - [4.1 Worker process (the engine boundary)](components/worker.md#41-worker-process-the-engine-boundary)
  - [4.2 Daemon (agent)](components/daemon.md#42-daemon-agent)
  - [4.3 Hub](components/hub.md#43-hub)
  - [4.4 Web UI (Leptos CSR)](components/web-ui.md#44-web-ui-leptos-csr)
  - [4.5 Accessibility](components/accessibility.md#45-accessibility), with one file per component contract in `components/accessibility/`
  - [4.6 MCP server](components/mcp.md#46-mcp-server)
- [5. Scheduling](scheduling-and-config.md#5-scheduling)
- [6. Configuration](scheduling-and-config.md#6-configuration)
  - [6.1 Source of truth](scheduling-and-config.md#61-source-of-truth)
  - [6.2 Importing rustic profiles](scheduling-and-config.md#62-importing-rustic-profiles)
- [7. Multiple computers](multi-machine.md#7-multiple-computers)
  - [7.1 Pairing and identity](multi-machine/pairing.md#71-pairing-and-identity)
  - [7.2 Sync protocol (`/sync/v1`, WebSocket, JSON, versioned)](multi-machine/sync-protocol.md#72-sync-protocol-syncv1-websocket-json-versioned), with its parts in files of their own under `multi-machine/`
  - [7.3 Repository maintenance: exactly one owner](multi-machine/maintenance.md#73-repository-maintenance-exactly-one-owner), with its parts in files of their own under `multi-machine/`
- [8. Technology choices](technology.md#8-technology-choices)
  - [8.1 Frontend: Leptos CSR with an explicit REST API](technology.md#81-frontend-leptos-csr-with-an-explicit-rest-api)
  - [8.2 Backend crates](technology.md#82-backend-crates)
  - [8.3 Workspace layout](technology.md#83-workspace-layout)
  - [8.4 Internationalization and localization (Project Fluent)](technology.md#84-internationalization-and-localization-project-fluent)
- [9. Data model (SQLite)](data-model.md#9-data-model-sqlite)
- [10. Security](security.md#10-security)
  - [10.1 Web UI](security.md#101-web-ui)
  - [10.2 Repository secrets](security.md#102-repository-secrets)
  - [10.3 Agent ↔ hub](security.md#103-agent--hub)
  - [10.4 Restores](security.md#104-restores)
  - [10.5 MCP server](security.md#105-mcp-server)
  - [10.6 Repository locations](security.md#106-repository-locations)
- [11. Notifications](operations.md#11-notifications)
- [12. Packaging and deployment](operations.md#12-packaging-and-deployment)
  - [12.1 Versioning and releases](operations.md#121-versioning-and-releases)
- [13. Development method](development.md#13-development-method)
  - [13.1 Test first, always](development.md#131-test-first-always), with [mutation testing](development/mutation-testing.md#131-mutation-testing) in its own file
  - [13.2 Behavior first (BDD)](development.md#132-behavior-first-bdd)
  - [13.3 Test levels by ring](development.md#133-test-levels-by-ring)
  - [13.4 Definition of done](development.md#134-definition-of-done)
  - [13.5 Robustness rules](development.md#135-robustness-rules)
  - [13.6 Dependency checks](development.md#136-dependency-checks)
  - [13.7 Changes that touch several places](development.md#137-changes-that-touch-several-places)
  - [13.8 Pull requests and merging](development/pull-requests.md#138-pull-requests-and-merging)
  - [13.9 Dependencies, license and fixtures](development.md#139-dependencies-license-and-fixtures)
  - [13.10 Keeping AGENTS.md useful](development.md#1310-keeping-agentsmd-useful)
  - [13.11 Build profiles](development.md#1311-build-profiles)
  - [13.12 The Rust toolchain](development.md#1312-the-rust-toolchain)
  - [13.13 Formatting](development.md#1313-formatting)
- [14. Milestones](roadmap.md#14-milestones)
- [15. Risks](roadmap.md#15-risks)
- [16. Decisions](roadmap.md#16-decisions): where the decisions are and how to list them; each decision is its own file in [decisions/](decisions/README.md)
- [17. Open questions](roadmap.md#17-open-questions)

---

## 0. Invariants

Every later section serves these. Each one has a single enforcing component and a test that proves it.

### Safety invariants

| # | Invariant | Enforced by | Verified by |
|---|---|---|---|
| I1 | Among agents registered to a hub, each repository has at most one maintenance owner, keyed by its rustic repository ID. Ownership is a lease, so a lost or revoked owner stops on its own. A standalone agent can't rule out a second standalone owner and warns instead. | Hub ownership registry with leases, which the hub's own maintenance claims in too (decision 207); standalone warning (§7.3); the deletion guard: a prune marks that it deletes before its first delete, a standalone machine's too, and a pairing is refused while a prune of this machine deletes, a mark counting while its worker holds its deletion hold, which the kernel lets go of at the worker's exit (#2214, CodeRabbit's review of #2555); and a prune's first delete is refused while a pairing's attempt, renewed before each of its waits, is live, the mark and the attempt each written in one `BEGIN IMMEDIATE` transaction that reads the other, and the pin written under a held `BEGIN IMMEDIATE` lock that a mark waits on (#2215); a release a sync holds back while a maintenance runs or a backup leans on the lease is kept in the daemon's memory alone, the lease out of the machine's leases once the hub's grants leave it out, and sent at the first sync after, until the hub answers it (#2561) (`domain`, `app`, `store`, `engine`, the worker's deletion hold) | Two agents request `local` for one repo: the second is rejected; an expired lease stops scheduled maintenance; the hub's own run is refused while a machine holds the lease, and a machine's claim while the hub does; after a start, the hub's own claim waits only for the machines that reported the repository, and a removed holder's binding lease still refuses it; a machine's floor at an epoch the hub gave another holder starts recovery mode; an assessment on the hub stores no lease; the hub's own claim, assessment and first delete are refused while a machine held after leaving its previous hub reported the repository, or is approved and hasn't reported since; nor is another machine granted what such a machine reported, a lease granted there before the hub heard the hold being left out of its holder's next answer, nor any new lease while such a machine hasn't reported (`features/maintenance/ownership.feature`; `i1_a_claim_on_a_repository_a_held_machine_reported_*`, `i1_a_machines_claim_on_what_a_held_*`, `i1_a_lease_granted_before_the_*`, `i1_until_a_held_*` and `i1_another_machines_claim_on_what_a_held_*` in `domain`, `app` and the registry contract; `i1_the_hubs_own_*`, `i1_on_the_hub_*` and `i1_an_assessment_judges_the_hubs_own_claim_storing_nothing` in `domain` and `app`; `the_hubs_own_claim_waits_only_for_the_repositorys_reporters`, `i1_a_removed_machine_isnt_waited_for_but_its_lease_binds` and `i1_a_floor_at_the_counter_whose_lease_the_hub_holds_starts_recovery_mode` in the `OwnershipRegistry` contract; `a_registry_takes_the_reporters_migration_with_each_known_machine_a_reporter` in `store`; `the_holds_after_leaving` in the `OwnershipRegistry` contract and `i1_a_hold_after_leaving_whose_end_cant_be_read_is_replaced_by_the_next` in `store`; decision 218; a machine removed during its own report is still waited for: `a_machine_removed_during_its_own_report_is_still_waited_for` in `app` and `a_report_from_a_machine_removed_since_is_machine_gone` in the `OwnershipRegistry` contract, #1710); no pairing while a prune of this machine deletes, and no first delete while a pairing is under way (the `DeletionGuard` contract suite, the pairing attempt's part with its race of a prune and a pairing begun at once; `pairing.feature`'s "A prune whose first delete meets a pairing under way deletes nothing, and says so", "A pairing that has renewed past ten minutes from its start still stops a prune" and the two "stopped without ending" scenarios; `a_pairing_keeps_its_attempt_renewed_while_it_waits_and_ends_it_when_it_fails` and `a_prune_meeting_a_pin_written_over_ten_minutes_is_refused`; the `@e2e` "A machine with a pairing under way isn't paired again from its terminal", #2215; `pairing.feature`'s "Pairing is refused while a prune is deleting, naming the repository and the operation", "Pairing goes ahead once the prune has ended" and "A prune's marker left by a daemon that stopped mid-deletion is swept once its worker has ended"; the `@e2e` "A machine whose daemon stopped mid-deletion pairs from its terminal" and "A machine whose data folder another Ladderback holds isn't paired while a prune's marker is kept"; the `@ui` "While a prune deletes, the page doesn't pair and names the prune, by keyboard", #2214); a real prune worker spawned as the daemon spawns it (`i1_a_prune_worker_holds_its_deletion_hold_from_its_ask_until_it_exits`), the daemon's holds folder (`deletion_hold.feature`), the worker's deletion hold (`a_prune_holds_its_deletion_hold_until_its_worker_ends`, `a_prune_that_cant_take_its_hold_asks_nothing`), the contract's `dropping_the_markers_keeps_those_whose_worker_may_still_delete` and `a_marker_whose_worker_ended_no_longer_counts`, "A prune's worker that outlived its daemon keeps pairing refused until it ends", and the `@e2e` "A machine whose prune's worker outlived its daemon isn't paired from its terminal until the worker ends" (#2214); a lease whose release is held back permits nothing, and is released at the first sync after the backup or the maintenance ends, at the next one when that release fails, at the epoch the machine holds when it holds the lease again, or runs out at the hub after a restart (`i1_a_release_a_backup_held_back_is_sent_at_the_first_sync_after_it_ends`, `i1_a_held_back_release_that_fails_is_sent_at_the_next_sync`, `i1_a_lease_held_again_is_released_at_its_own_epoch_not_one_held_back`, `i1_a_lease_is_not_released_while_maintenance_runs_on_its_repository`, and the scenario "A lease a long backup leans on is released once the backup ends"; #2561) |
| I2 | Prune never uses `instant-delete` or `early-delete-index`. | `engine` builds `PruneOptions` itself; no config key exposes either flag (§7.3) (`engine`, `config-adapter`) | Unit test on the mapping; a config containing either key fails to load |
| I3 | No Ladderback backup writes a snapshot after its deadline (index read start + `keep-delete` − prune margin), except a snapshot write already in progress at the deadline, which the margin covers. | `Deadline` rule in `domain`; the budget from the `keep-delete` the repository is pruned with, judged at the backup's turn: the shorter of its schedule's and the default where this machine alone may prune it until the deadline, no later than a lease's end plus rustic's, and rustic's otherwise (`Pruner` in `domain`; `WhoPrunes` in `app`, whose backup leans on its lease against a release; decision 257); stop decision in `app`; worker watchdog, which refuses every snapshot write from when it notices the deadline (when it comes, or within one `watchdog_interval` of waking for a deadline that passed during a suspend, a gap the margin covers too) and ends the worker, once a backup that archives has wound down (decision 55); the daemon's stop at the deadline, with its grace period; backed by the owner's prune guard (§7.3) (`domain`, `app`, `engine`) | Fake-clock tests of the rule and the stop decision; unit tests of the budget at its bounds; fake-clock scenarios of a 30-hour backup under a 6-day `keep-delete`, ones where another machine may prune (the hub's, a machine's lease held elsewhere or ending mid-backup, another agent's snapshots, maintenance moved while it waited), a lowered `keep-delete` holding the scheduled prune, and a lease a backup leans on kept from a release; unit tests of the refusal, the wind-down and its 30 s limit; one `@e2e` scenario with a real worker, a short deadline and a scratch repo asserting no snapshot is written, and one where the deadline passes mid-backup and a check finds nothing to warn about |
| I4 | Resolved secrets never appear in argv, worker or hook environments, logs, hook templates, sync messages or the UI. Two exceptions. A repository password Ladderback generates on a proposal's confirmation page is shown exactly once, in the response to that page's Generate request; it is held only in the daemon's memory until approval stores it in its keyring entry, and is never stored anywhere else, logged, sent as an event or readable again (§16, decision 89). The hub's own secrets that a person must hold, a pairing token's text and the hub's recovery seed, are shown only to that person: in the response to their own request in the web UI, or on the hub machine's own terminal. Neither is logged, sent as an event or over the agent–hub link, or passed in argv or an environment, and the seed is written only to the hub's own seed file or to a file the person names (decisions 120, 121). | `JobSpec` on stdin, scrubbed environments and the `Redactor` (§3.1, §10.2); the pairing and Recovery Kit use cases (decisions 120, 121) (`domain`, `app`, `engine`, `platform`, `secrets`, `hooks`, `config-adapter`, `interop`, `spawn-gate`, `lifeline`) | A canary secret is absent from every log, event and child environment; a canary generated password appears in its one response and in no log, event, operation or proposal record, configuration or its history, MCP result or later response; the hub's log and the unused-token list hold nothing of a token (`pairing_from_a_terminal.feature`, `unused_pairing_tokens.feature`); the `recovery-kit` and `hub-recover` commands' seed reaches only the terminal or the named file (`recovery_kit.feature`, `fleet/hub_recovery.feature`) |
| I5 | No program but the repository's Ladderback maintenance owner prunes, forgets, rewrites or repairs a repository Ladderback maintains, restic and the rustic command line included. The UI and every exported rustic profile say so ([decision 222](decisions/222-no-program-but-the-owner-maintains-a-repository.md)). | Ladderback never invokes restic or the rustic command line (§7.3); every profile `interop` exports opens with the warning (§6.2); an alert on the repository's Snapshots page: a Warning while its entry asks this machine or the hub to maintain it, Information for when Ladderback maintains it from another machine while it asks nobody (§4.4) (`web`) | Unit test `restic_warning`; `ui/maintenance.feature`: a repository maintained here, left to the hub or left to nobody, and turning maintenance from here on and off; the writer's full-profile test `a_plan_is_written_as_this_profile_exactly`; `interop/export.feature`: an exported profile says Ladderback maintains its repository |
| I6 | Forget, run by any owner, only deletes snapshots that a plan owns, by tag, or that the user explicitly adopted or selected. | Forget algorithm (§7.3) (`domain`, `app`, `engine`) | Untagged snapshots survive a forget run |
| I7 | Maintenance operations on one repository run one at a time. | `OperationStore::try_start`, backed by a partial unique index (§9) (`app`, `store`) | Store contract test: a second maintenance start on the same repo is refused; `maintenance/serialization.feature` |
| I8 | Every backup a plan's schedule owes ends in exactly one reported outcome: a success, `backup.failed` followed by the retries its plan makes, or `backup.missed`. A backup the schedule started that an orderly stop or a crash cuts off is owed one run, whose outcome is its report. Two exceptions report nothing of their own: a run a person canceled (here or from the hub), and a run superseded by a later run of its plan. While the daemon is down, the hub's offline alert (decision 168) or a healthchecks channel's missing ping reports it. | The owed-run rule in `domain` (`OwedRun`, `FailureReason::report`, an exhaustive match, so a new end reason is classified before it compiles); the queue in `store`'s `close_ending_running` and `recover`, in the write that ends the backup; the announce path in `app` (`RecoverOperations`, `Scheduler`, `Notify`) and `domain::notifications::Event`; `backup.missed` (#415); Overdue (#1456) (decision 183) (`domain`, `app`, `store`) | `domain` unit tests of each failure reason's report; store tests of the owed run queued at an orderly stop and at recovery; `execution/scheduled_outcome.feature`, one row per way a scheduled backup ends, each told exactly once; `execution/owed_run.feature` |
| I9 | A hub command only starts or cancels a backup, until `RestoreRequest` adds a restore into a new folder behind `allow-hub-restore` (decision 109). The machine acts on a command only while `allow-hub-commands` is on, and only on one signed on its connection, requested within 15 minutes of the hub's time and not already remembered; a backup it already queued still runs. It runs only a plan the machine's configuration names. A machine starts at most 12 hub backups an hour, and at most one per plan every 5 minutes, counting each run it records. A hub may cancel any running or waiting backup: a scheduled one, a person's, or its own (decision 176's scope). No command reaches maintenance (forget, prune, check) or a restore in place, and none carries a plan's contents, a path, a repository's settings or a secret. A hub's read of a run's log ([decision 204](decisions/204-a-runs-log-is-kept-on-its-machine-and-read-from-the-hub-a-page-at-a-time.md)) changes nothing on the machine and passes the same switch. The machine's own defense is `allow-hub-commands = false` ([decision 191](decisions/191-what-a-hub-command-may-make-a-machine-do.md)). | `AnswerHubCommands::answer` in `app` (the off switch, freshness on the hub's time, the ledger, the run limits) and `AgentChannel::take` (signature and sequence on the connection); `AnswerHubCommands::answer_read` in `app`, which reads the run log and the operation and writes nothing, behind the same off switch; `domain::fleet` (`HubCommand`'s two kinds, `command_fresh`, `hub_run_admitted`); the command ledger in `store` (`commands.rs`); the plan runner's `HubRuns` in the composition root, which queues only a backup of a plan the configuration names and cancels only a backup (decision 176) (`domain`, `app`, `store`; the composition root, not mutation-gated) | `app` unit tests of `AnswerHubCommands`: a replayed command is `command-replayed` and runs nothing, a full ledger of 1,000 IDs refuses every command until its oldest is forgotten, the run limits, expiry, the off switch; `a_hubs_read_changes_nothing_on_the_machine` in `app`'s `hub_commands/tests.rs`, which compares the machine's operations, run log and command ledger before and after a read; `AgentChannel`'s tests of signature, sequence and expiry; the `CommandLedger` contract suite on the fake and SQLite; `domain` tests of `command_fresh` and `hub_run_admitted`; the composition root's `hub_runs.rs`: an unknown plan, backups only, no forget or prune by the time the hub's backup ends, and a full ledger that leaves the schedule and Back up now running; `fleet/hub_commands.feature`; `fleet/hub_reads_run_log.feature` and `fleet/hub_reads_run_log_e2e.feature` |
| I10 | A machine reports to at most one hub at a time, and a hub reports to no other hub; a machine switches hubs only by unpairing first (the gaps in a switch are #2045). | `domain::fleet::decide_one_hub`, the rule; in `app`, `AgentPairing::pins_no_other` (another hub's token is `pinned-to-another-hub`, pairing while serving as a hub is `hub-paired-with-a-hub`) and `hub_mode_allowed`; the composition root refuses to start as a hub while the machine pins one, refuses `ladderback pair` while its `config.toml` turns hub mode on or can't be used, or machines are paired with it, and sends a hub no reports to another hub (decisions 120, 169 and 207) (`domain`, `app`; the composition root, not mutation-gated) | `domain` tests of `decide_one_hub`; `app` tests `an_agent_pinned_to_another_hub_stops`, `a_machine_pinned_to_another_hub_never_connects`, `a_hub_pairs_with_no_other_hub`, `a_machine_paired_with_a_hub_may_not_serve_as_one` and `a_hub_pairing_with_a_hub_is_told_its_own_code`; the page's `409 pinned-to-another-hub` in `http`'s `machine_pairing/tests.rs`; the composition root's `serves_as_hub` tests in `src/hub.rs`; `fleet/one_hub_per_machine.feature`, its `@e2e` scenarios with the real binary among them, and `fleet/leaving_a_hub.feature` |

### Accessibility invariants

The web UI meets **WCAG 2.2 AA** ([PRODUCT.md](../../PRODUCT.md)). These rules bind like I1–I10: a change that breaks one doesn't merge. §4.5 is the design that delivers them.

| # | Invariant | Enforced by | Verified by |
|---|---|---|---|
| A1 | Every workflow can be completed with the keyboard alone, in a logical focus order. Focus is always visible, never hidden behind sticky UI, and never trapped (WCAG 2.1.1, 2.1.2, 2.4.3, 2.4.7, 2.4.11). | Native interactive elements and the shared component set (§4.5) (`web`) | Keyboard-only Playwright journeys through a helper with no pointer actions, which check focus visibility and obscuring after every Tab |
| A2 | Every control, image, chart and status has a role and an accessible name that contains its visible label, and status is never shown by color alone (1.1.1, 1.3.1, 1.4.1, 2.5.3, 4.1.2). | Semantic HTML first; status is icon + text + color (§4.5) (`web`) | axe-core on every page and state; UI steps find elements by role and name only, so an unnamed control fails its scenario |
| A3 | Changes nobody asked for (progress, an operation finishing, an agent going offline) reach screen readers without flooding them, and live updates can be paused (4.1.3, 2.2.2). | One app-wide announcer fed by `UiEvent`s; a "Pause live updates" control (§4.5) (`web`) | Announcer unit tests with a fake clock; screen-reader pass per milestone |
| A4 | Text has 4.5:1 contrast and UI components 3:1. Pages reflow at 320 × 256 CSS px without two-dimensional scrolling, resize text to 200 %, and survive user text-spacing overrides (1.4.3, 1.4.4, 1.4.10, 1.4.11, 1.4.12). | Design tokens; fluid layout with logical properties and relative units (`web`) | A token contrast test; axe-core; Playwright at 320 × 256, with 200 % root font size and with the 1.4.12 spacing stylesheet injected |
| A5 | Destructive actions can be reviewed and canceled, and step-up confirmation is no cognitive test: paste and password managers work (3.3.4, 3.3.8). | Confirmation dialog component; `autocomplete` attributes; paste never blocked (§4.5, §10.4) (`web`) | Keyboard and screen-reader journeys for restore and step-up confirmation |
| A6 | Form errors are identified in text, with a suggestion where one is known, and announced on submit (3.3.1, 3.3.3, 1.3.5). | Text field component and error summary (§4.5) (`web`) | Component contracts; journeys that submit invalid input |

The tray (decision 242, not built yet) is held to A1, A2 and A4 too: its status item has an accessible name with the state in words, its Linux icons are symbolic theme icons that panels recolor, and its menu works by keyboard alone. #1362's manual test verifies them with VoiceOver and Orca, since no browser suite reaches a native menu.

---

## 1. Scope

Users, purpose, positioning and product boundaries live in [PRODUCT.md](../../PRODUCT.md). This document covers how Ladderback delivers them. Engineering consequences of those boundaries:

- **Exactly one place runs `forget`/`prune`/`check` per repository** (I1). Backups on many hosts and a prune overlap safely within the limits in §2.2.
- **Profile compatibility is two-way:** import (§6.2) and export, checked by a golden test against the `rustic` CLI.
- **One binary** runs as daemon, hub, worker and CLI, with the web UI embedded (§12).
- **No Windows, but no needless barriers to it.** Paths go through `std::path`/`camino`, never a hard-coded `/`, and platform code is isolated in `adapters/platform`. Windows could be added later without a rewrite, but it isn't designed, built or tested for.
- **v1 command scope:** `copy`, `merge`, `rewrite`, `repair`, `webdav` and `mount` stay CLI-only. Restic must never maintain a Ladderback-managed repository (§7.3).

### Relationship to Backrest

Backrest wraps the `restic` CLI. Ladderback keeps its user-facing model (repos, plans, schedules, hooks, an op log, restore into a new folder) and changes what restic's locking and Backrest's single-host origins force on it.

| | Backrest | Ladderback |
|---|---|---|
| Engine | Shells out to `restic` | Links `rustic_core`, runs each operation in a child process (§4.1) |
| Forget with shared repos | Per-plan `restic forget` after each backup takes an exclusive lock and blocks other hosts' backups ([#244](https://github.com/garethgeorge/backrest/issues/244)) | One maintenance owner per repo; backups never wait for a lock (§7.3) |
| Missed runs on laptops | Skipped unless the schedule uses the last-run clock ([#372](https://github.com/garethgeorge/backrest/issues/372)) | Catch-up by default (§5) |
| Plan ↔ snapshot link | Tags `plan:<id>` and `created-by:<instance>` | Same idea: tags `ladderback-plan:<id>` and `ladderback-machine:<id>` (§7.3) |
| Multi-host | Peer sync; shared repos are pushed to clients **including passwords and backend keys** | Hub and agents; the hub keeps its own secrets and agents never send theirs (§10.2) |
| Secrets in config | Plaintext in `config.json`; `${VAR}` in repo URI, env and flags; a missing variable becomes empty | Command, keyring, file, env or inline sources; a missing reference fails the job (§10.2) |
| Retention | Counts only | Full `KeepOptions`, including `keep-within-*` |
| In-place restore | Not offered | Offered from the agent's own UI only, behind a dry-run summary (§10.4) |
| Not carried over | | `RunCommand` (arbitrary repo commands), multiple users, Windows |

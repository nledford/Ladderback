<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="crates/web/assets/brand/logo-dark.svg">
    <img src="crates/web/assets/brand/logo.svg" alt="Ladderback" width="380" height="80">
  </picture>
</h1>

[![Latest release](https://img.shields.io/github/v/release/nledford/Ladderback?sort=semver&label=release)](https://github.com/nledford/Ladderback/releases/latest)
[![Platforms: Linux and macOS](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS-blue)](#platforms)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

Ladderback backs up your computers on a schedule, shows your backups in one web page, and restores files right in the browser. It runs on your own machines and is built on [rustic](https://rustic.cli.rs), a fast, encrypted backup program.

> [!WARNING]
> **Ladderback is new software.** Version 0.9.0 runs scheduled backups and restores from them in your browser, checks and prunes your repositories on their own schedules, and has the hub, which shows every paired machine on one dashboard, a card for each. Restores arrived only in 0.4.0, the hub only in 0.6.0, and recovering a lost hub from its Recovery Kit only in 0.9.0. Before you rely on these backups, try restoring a file into a scratch folder. The `rustic` command-line program restores from any repository Ladderback backs up to, and stays your fallback. The [roadmap](#roadmap) has the order.
>
> **Until 1.0.0, any release can break what came before, with no deprecation period first:**
> - the configuration file, the database and the data folder;
> - the web API and the command line;
> - how machines and the hub talk to each other.
>
> Such a release bumps the minor version (0.6 to 0.7), and its entry in [CHANGELOG.md](CHANGELOG.md) lists the break under **Breaking**, with the steps to upgrade. An upgrade might mean editing `config.toml`, pairing machines again, or starting over with an empty history. Read that entry before you upgrade. Your backups are the exception: the snapshots in your repositories stay readable by `rustic` whatever changes.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/guide/start-page-dark.png">
  <img src="docs/guide/start-page.png" alt="Ladderback's start page: a header with the pages' links and a Settings menu, a note that sign-in is off with a link to set an admin password, a table of two plans, demo-home and demo-photos, each with the date and time of its next run, and links to start a backup and to how to write a plan by hand.">
</picture>

## What it does

- **Backs up on a schedule.** On the Plans page, choose what to back up, into which repository, how often, and how long to keep it. A laptop that was asleep catches up when it wakes.
- **Tells you when something goes wrong.** Notifications go to webhooks, ntfy and healthchecks.io.
- **Restores in the browser.** Browse a snapshot's folders and files, restore one into a new folder, or download a file, or a folder as a tar or zip archive.
- **Shares a repository safely.** Several computers can back up into one repository: backups never wait for a lock, one computer you choose maintains it, and Ladderback warns when it sees snapshots from other computers there.
- **Shows every machine on one dashboard.** One machine can be the hub: the others pair with it, and its Dashboard has a card for each, with whether it is online and when it last backed up ([The hub's dashboard](docs/guide/hub-dashboard.md)).

  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/guide/hub-dashboard-dark.png">
    <img src="docs/guide/hub-dashboard.png" alt="The hub's Dashboard, under a warning that sign-in is off: none of 3 machines needs attention, and each has a card, demo-hub, marked This hub, then demo-server and demo-laptop. Each card says the latest run succeeded and the machine is online now, with how long ago its last good backup was, how soon its next run is, its number of plans and its version.">
  </picture>

- **Keeps rustic as your way out.** Import your rustic profiles and export any plan back to one, so the `rustic` program can always back up, list and restore on the same repositories. While Ladderback maintains a repository, only Ladderback forgets, prunes or repairs it.

## Install

Ladderback runs on each machine it backs up. Install it the recommended way for your system, then start it with `ladderback install-service`, run as yourself; the [install guide](docs/guide/install.md) has each step, updating, removing, and what macOS asks for.

- **Debian 12 or newer, Ubuntu 22.04 or newer, 64-bit Raspberry Pi OS and Fedora:** the release's `.deb` or `.rpm` [package](docs/guide/install-linux-package.md), checked against the release's `SHA256SUMS`.
- **Any other 64-bit Linux:** the [install script](docs/guide/install-linux.md), `curl -fsSL https://raw.githubusercontent.com/nledford/Ladderback/main/scripts/install.sh | bash`
- **macOS:** the same script, which builds the release from source, [signed with your own certificate](docs/guide/install-macos.md#signing-your-build); then [grant Full Disk Access](docs/guide/install-macos.md#full-disk-access-and-photos).

Building from source, the release's archive by hand and cargo-binstall are in [Other ways to install](docs/guide/other-ways-to-install.md), and the [Docker image](docs/guide/docker.md) isn't a supported way to run Ladderback yet.

## Quick start

Open the web UI at `http://127.0.0.1:9898`, then:

1. **Create a repository** on the Repositories page, or connect one you already have.
2. **Add a plan** on the Plans page: what to back up, a schedule, and which snapshots to keep.
3. **Run it now** from the Operations page, and see its next run on the Plans page.
4. **Restore a file** from the Snapshots page into a new folder, to see that the backup works.
5. **Turn sign-in on** in Settings, on the Admin password tab.

[Getting started](docs/guide/getting-started.md) walks through each step. For people at home in a terminal and for rustic users, the [user guide](docs/guide/README.md)'s Advanced part covers `config.toml`, importing rustic profiles, secrets, sign-in and remote access.

## Ladderback or Backrest?

Ladderback borrows Backrest's user-facing model: repositories, plans, schedules, hooks, an operation log and restore into a new folder. The difference is the engine underneath. Backrest wraps the `restic` CLI. Ladderback links rustic's library, `rustic_core`, and inherits rustic's lock-free repository design.

**Ladderback may suit you better if you:**

- back up **several machines into one shared repository**. In Backrest, each plan runs `restic forget` after its backup, which takes an exclusive lock and blocks other hosts' backups ([backrest#244](https://github.com/garethgeorge/backrest/issues/244)). In Ladderback, backups never wait for a lock, and with the hub at most one machine maintains each repository, the one holding the hub's lease on it. For now the hub leases a repository only to a machine that is alone in using it, so a shared repository is maintained by none until M12 lets you choose its owner on the hub;
- don't want repository **passwords and backend keys copied to other machines**. Backrest's multi-host sync pushes shared repositories to clients, credentials included. With Ladderback's hub (since 0.6.0), the hub keeps its own secrets, and paired machines never send theirs. From 0.7.0 a machine takes only two commands from its hub, to run or cancel one of its own plans' backups, and pairing asks whether to let the hub run them, with `allow-hub-commands` as the default answer offered ([The hub's commands](docs/guide/hub-commands.md));
- back up **laptops**. Missed runs catch up by default, and the scheduler notices sleep and wake;
- want an **AI agent** to check on and run backups. Ladderback has an MCP server built in, `ladderback mcp`, which takes a token scoped to reading, running or previewing, and can't restore or delete. An AI agent can also propose plans, over the API or through MCP, which change nothing until a person approves them in the web UI;
- want **secrets out of the config file**: a password command, the system keyring, a file or an environment variable. A missing secret fails the job instead of silently becoming an empty string;
- want **time-based retention** (`keep-within-*`), not just counts;
- already use **rustic profiles** and want to keep backing up and restoring with the CLI on the same repositories;
- want **restores that don't overwrite by accident**. A restore goes into a new folder by default, and one over the original files is offered only from the machine's own web UI, behind a dry-run summary and a confirmation.

**Backrest is the better choice if you:**

- want the **most proven restores**. Backrest is mature. Ladderback's web UI restores a file or folder, and downloads one as a file, a tar or a zip, but these arrived only in 0.4.0 (M3), and some cases are still open, such as an in-place restore over a path that has since become a folder or a symlink;
- use **Windows**;
- use **restic** and want to keep restic maintaining your repositories. Neither restic nor the rustic CLI may forget, prune, rewrite or repair a repository Ladderback maintains;
- need **multiple user accounts** or a way to run **arbitrary repository commands** from the UI. Ladderback has neither;
- prefer restic's longer track record over rustic, which is the younger project.

The [technical design](docs/design/README.md#relationship-to-backrest) has the full comparison, with sources.

## For advanced users

For people at home in a terminal and for rustic users. The [user guide](docs/guide/README.md)'s Advanced part has each of these in full.

### Why a manager

Without one, each machine runs rustic from its own cron job or timer. Failures surface only if someone reads the logs, a laptop that was asleep at 02:00 silently skips its backup, and retention on a shared repository needs hand-coordination between hosts. Ladderback turns rustic into a managed service on each machine, with one place to see them all.

### Platforms

Ladderback supports Linux and macOS. Linux means 64-bit (x86_64 or aarch64) with glibc 2.35 or newer: 32-bit ARM and musl distributions such as Alpine aren't supported ([Install](docs/guide/install.md)). Windows is out of scope; Ladderback runs inside WSL2 as a Linux install, for files inside WSL, but [it isn't a way to back up Windows](docs/guide/install.md#windows-and-wsl2).

### One program, with its web UI

Ladderback is one self-contained program with its web UI built in. It runs headless on servers and as a user service on desktops and laptops ([Running as a service](docs/guide/running-as-a-service.md)). The web UI is drawn by one shared, keyboard-tested component set, accessible (WCAG 2.2 AA) and localization-ready, with Settings in tabs and a choice of a narrow or a full-width page.

### config.toml and rustic profiles

Plans can be written in `config.toml` as well as created, edited and deleted on the Plans page ([Plans in config.toml](docs/guide/first-plan.md)). Existing rustic profiles import as plans, and any plan exports back to a profile, so the `rustic` CLI always stays an option.

### Secrets

A repository's password can stay out of `config.toml`, in the system keyring, a file, an environment variable or a password command; a missing secret fails the job instead of silently becoming an empty string ([Moving a repository's password out of config.toml](docs/guide/secrets.md)).

### Restores

A restore goes into a new folder by default. A restore in place, over the original files, is offered only from the machine's own web UI, after a dry-run summary of what would change. Restores and downloads need a confirmation: the admin password, or the snapshot's short ID when sign-in is off ([Sign-in and remote access](docs/guide/remote-access.md)). The Snapshots page also shows each repository's stats.

### AI agents and MCP

`ladderback mcp` is an [MCP server](docs/guide/ai-agents.md) over stdio. An AI agent can read a status summary, with overdue plans and unreadable repositories, and plans, repositories, snapshots and history; run a plan and wait for it, cancel a backup, test a repository, preview a forget or a profile import, and export a plan as a profile. It drives a running instance, with a scoped API token when sign-in is on; a headless session of its own when none is running; or a throwaway scratch setup to try it on. Driving a running instance, it can also count what a draft plan would back up within the folders you allow, and propose plan changes. It can't restore, delete or change the configuration. `ladderback mcp call` runs the same tools from a shell or a script without an MCP client, printing each result as a line of JSON.

An AI agent whose API token has the Configuration permission can propose adding, changing or removing plans, over the REST API or through `ladderback mcp` driving a running instance. Nothing changes until a person approves it on the Pending changes page, with the same confirmation as a restore. A proposal that could delete snapshots shows what it would forget, before and after, and is approved from that preview. Proposals can't yet touch repositories, hooks or maintenance. The AI agents tab in Settings sets what an AI agent may do without a token, and [API tokens and AI agents](docs/guide/api-tokens.md) has which permissions to give.

## Roadmap

Ladderback 0.9.0 holds milestones M0 to M5, M8 and the MVP: backups run on their schedules, repositories are checked and pruned on theirs, snapshots can be browsed, restored and downloaded in the web UI, AI agents have a guide of their own, machines pair with a hub that shows each of them as a card on one dashboard, with a page of its own, and a hub lost with its machine can be recovered from its Recovery Kit. A milestone is done when its acceptance scenarios pass, including keyboard-only and screen-reader checks for the UI. [CHANGELOG.md](CHANGELOG.md) has what each release brought, and each [milestone's page](https://github.com/nledford/Ladderback/milestones) its issues.

The work comes in three phases: first the [MVP: Ready for real-world testing](https://github.com/nledford/Ladderback/milestone/12), what you need to use Ladderback for real and start testing it, released in 0.6.0; then the milestones before 1.0.0, in this order: M9, M17, M13, M20, M12, M14, M19, M15, M11, M16 and M10, with M18 an ongoing track beside them; and [after 1.0.0](https://github.com/nledford/Ladderback/milestone/13), M6, M7, and smaller improvements and rare edge cases. A release goes out every Tuesday with whatever has merged, so a milestone's work arrives as it lands rather than all at once, and 1.0.0 comes when the 1.0 must-haves are done.

- [x] **M0: Skeleton.** Workspace, CI, test tooling (acceptance scenarios, mutation testing, browser tests with accessibility checks) and an embedded web UI shell.
- [x] **M1a: Engine.** Backups through `rustic_core` in an isolated worker process, with live progress, warnings, cancellation and deadlines.
- [x] **M1b: Single-machine MVP.** Connect or create repositories; secrets; plans and hooks in `config.toml`; rustic profile import and export; manual backups with live progress; snapshot list; operation history; manual forget, prune and check.
- [x] **M2: Schedules and errors.** Scheduler with catch-up after sleep, time zones and retries; notifications to webhooks, ntfy and healthchecks; systemd and launchd service install; optional sign-in. The first usable release.
- [x] **M3: Browse, restore and automation.** Snapshot browser; restore into a new folder or in place; downloads as tar or zip; repository stats; scoped API tokens; an MCP server for AI agents; macOS builds from source that keep their Full Disk Access across upgrades. The first release with restores in the web UI.
- [x] **M3b: Shared UI components.** One accessible component set for every widget the pages use, the pages moved onto it, a full-width page option, and Settings in tabs.
- [x] **MVP: Ready for real-world testing.** Pairing machines with a hub and seeing them on its dashboard; offline alerts; at most one machine maintaining each repository, through the hub's leases, with the owner prune guard; the install, getting-started and hub docs. Released in [0.6.0](https://github.com/nledford/Ladderback/releases/tag/v0.6.0).
- [x] **M4: AI agents.** The AI agents tab in Settings; approving a proposal that could delete snapshots from its forget preview; the guide for AI agents and the MCP server. Released in [0.7.0](https://github.com/nledford/Ladderback/releases/tag/v0.7.0). More MCP tools, and proposals for repositories, hooks and maintenance, come after 1.0.0.
- [x] **M5: Scheduled maintenance.** Prune and check on their schedules, each check's result kept and shown, and a new repository's weekly check and prune; the maintenance queue, one at a time by default, and the daily copy of the database came in 0.7.0. Released in [0.8.0](https://github.com/nledford/Ladderback/releases/tag/v0.8.0). Forget on a schedule comes with the Recommended plan in M14.
- [ ] **M6: Notification channels.** Gotify, Discord, Slack, email, Telegram, Pushover, Pushbullet, web push and a webhook you template. After 1.0.0.
- [ ] **M7: Japanese.** The first language after English, with a language choice in the web UI. After 1.0.0, released once its review is done.
- [x] **M8: Hub, visibility.** The rest after the MVP: a page for each machine and a Back up menu on a paired machine's card (the cards came in 0.7.0), failures shown with their reasons, alerts when the hub goes down, and pairing tokens listed and revoked while the hub runs. Released in [0.9.0](https://github.com/nledford/Ladderback/releases/tag/v0.9.0). Podman and sync tested across releases come after 1.0.0, and signed release checksums with M18.
- [ ] **M9: Hub, pairing and recovery.** Pairing set up in the web UI, recovering the fleet when the hub's machine is lost, attaching a machine that has run on its own for months, and leaving a hub safely.
- [ ] **M10: Polish.** A run condition for metered networks, long tables, and the web UI's fixes. The last milestone before 1.0.0. Charts come after 1.0.0.
- [ ] **M11: Menu bar and tray icon.** Backup status at a glance in the macOS menu bar and the Linux tray, with Back up now, start at login, and a desktop notification when a backup fails and when it recovers. The hub's tray, with every machine's state, comes after 1.0.0.
- [ ] **M12: Hub, membership, managed maintenance and restore.** Moving machines between hubs safely and backing up the hub itself; a repository's owner chosen on the hub, so that a repository several machines back up to is maintained by exactly one; maintenance managed from the hub; opt-in restores from the hub; hub mode set up in Settings.
- [ ] **M13: Safety and upgrades.** Warnings for a lost password, an unplugged disk or a lost machine, database rebuild, what changed after an update, and going back a release.
- [ ] **M14: Set and forget.** The Recommended plan with automatic forget, a first-launch guide, a plain schedule choice, and an overview start page.
- [ ] **M15: API stability.** One paging contract for every list in the REST API, and the API's last breaking fixes.
- [ ] **M16: Documentation.** The user docs site, with references for the configuration, the CLI, the API and the error codes.
- [ ] **M17: Repository integrity.** A repository whose index lost data is shown as damaged rather than as a green run; prune refuses it; a prune stopped partway is found and finished; a guarded repair run by Ladderback; and taking over a repository restic managed.
- [ ] **M18: CI and code health.** Full CI on pull requests, mutation testing of every crate that enforces an invariant, a cap on file size, and signed release checksums. An ongoing track before 1.0.0.
- [ ] **M19: Running work, shown.** A running backup's speed, the time it has left and how long it has run, a long step shown as still working, and `status --watch` in the terminal.
- [ ] **M20: Notifications in Settings.** Notification channels and rules added, changed, tested and removed in Settings, and a warning when no rule would report a failed backup.

Not planned for v1: Windows, multiple users, and rustic's `copy`, `merge`, `rewrite`, `webdav` and `mount` commands (use the CLI). Repair comes only as M17's guarded repair of a damaged repository.

## Documentation

- [The user guide](https://nledford.github.io/Ladderback/) ([source](docs/guide/README.md)): installing and a first backup in the web UI, for everyone; then an Advanced part with the other ways to install, the service, `config.toml`, secrets, sign-in and remote access, API tokens and AI agents, the MCP server, and the hub: pairing machines, its dashboard, its commands and maintenance with it.
- [PRODUCT.md](PRODUCT.md): who Ladderback is for, what it does and doesn't do.
- [docs/design/](docs/design/README.md): architecture, safety invariants, data model, milestones and decisions.

## Contributing

[![CI](https://github.com/nledford/Ladderback/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/nledford/Ladderback/actions/workflows/ci.yml?query=branch%3Amain+event%3Apush)
[![MSRV](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnledford%2FLadderback%2Fmain%2FCargo.toml&query=%24.workspace.package%5B%27rust-version%27%5D&label=MSRV&color=orange)](Cargo.toml)
[![Commits since the latest release](https://img.shields.io/github/commits-since/nledford/Ladderback/latest?sort=semver)](https://github.com/nledford/Ladderback/commits/main)

Ladderback is built for its author's own machines first and published for other rustic users, without support promises. Questions and ideas go in [Discussions](https://github.com/nledford/Ladderback/discussions); bugs, design discussion and pull requests, once an issue has agreed on the change, are welcome too: [CONTRIBUTING.md](CONTRIBUTING.md) says how, under the [code of conduct](CODE_OF_CONDUCT.md). A security problem goes through the [security policy](SECURITY.md). Development is behavior-first and test-first; see [docs/design/development.md §13](docs/design/development.md#13-development-method) for the method and [AGENTS.md](AGENTS.md) for the working rules. Setting up the browser journeys on Fedora is in [§13.2](docs/design/development.md#132-behavior-first-bdd).

**Elsewhere:** [tangled.org/nateledford.com/ladderback](https://tangled.org/nateledford.com/ladderback) is a mirror of the code and its release tags, updated on every push to `main`. Issues, discussions and pull requests live here on GitHub; nobody reads ones opened on the mirror.

**New to Ladderback?** See [Your first contribution](CONTRIBUTING.md#your-first-contribution) to find a good first issue.

**Help test it.** Some setups haven't been tried on a real machine yet: other Linux distributions and desktops, keyrings, ARM, headless servers, Wi-Fi rules, WSL2. Each [issue labeled `needs real-world test`](https://github.com/nledford/Ladderback/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22needs%20real-world%20test%22) lists the steps and what to report; use a scratch repository and a made-up password.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

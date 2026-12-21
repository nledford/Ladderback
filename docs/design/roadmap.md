## 14. Milestones

Each milestone is finished when its feature files pass (§13.2). A [GitHub milestone](https://github.com/nledford/Ladderback/milestones) of the same name collects the issues that must close before it is finished; this section, not the milestone, says what each one delivers. From M1b to M5 each milestone ended with a release; since `0.8.0` a release goes out every Tuesday from `main` with whatever has merged, and a milestone names a theme, not a version ([operations.md §12.1](operations.md#121-versioning-and-releases)).

The work comes in three phases, each a set of [GitHub milestones](https://github.com/nledford/Ladderback/milestones): the MVP (done), then the milestones before `1.0.0`, then those after it. Releases follow a weekly cadence, not milestones ([decision 224](decisions/224-releases-follow-a-weekly-cadence.md)): every Tuesday a release PR opens from `main`, and its commits decide the version, a patch for fixes alone and a minor otherwise. Each milestone before `1.0.0` is titled with its theme and listed below in the order the work comes; M18 is an ongoing track outside that order. `1.0.0` ships when the 1.0 must-haves are done, not after a count of releases.

**Old names.** Decisions, issues and pull requests from before 2026-11-17 can use older milestone names. Until 2026-11-14 the hub's visibility was M4a, its control and maintenance M4b, and Polish M5; from then until 2026-11-17 they were M4, M5 and M6, and today they are M8, M9 and M10. M4 to M7 (AI agents, scheduled maintenance, notification channels, Japanese) were added on 2026-11-17. Until 2026-12-01, M9 was "Hub, control and maintenance", and its control half is now M12; M10 was "Polish", and its set-and-forget and safety work is now M14 and M13. Until 2026-12-06, M10 was "Polish and docs": its `1.0.0` gates are now M15 and M18 and its docs M16. Until 2026-12-11, M15 was "API and CI stability", holding what M18 has now. Until 2026-12-13, a milestone's GitHub title named its release, as in "Version 0.10.0: Repository integrity (M17)"; now it names its theme, "Repository integrity (M17)".

On 2026-12-20, notifications set up in Settings left M13 for M20, what a running operation shows left M10 for M19, and M6's and M7's GitHub milestones folded into "Version 1.2.0" and "Version 1.3.0".

### Done

| Milestone | Release | What it delivered |
|---|---|---|
| **M0** Skeleton | none | The workspace (§8.3), CI with its checks, the test runners and fakes, the worker protocol and the browser toolchain |
| **M1a** Engine | none | The worker over a pinned `rustic_core`: backup, prune and check jobs, cancel and deadline, the kill test (local and OpenDAL `fs`), `ladderback-*` tags |
| **M1b** Single machine | `0.1.0` | Repositories, secrets and redaction, plans in `config.toml`, profile import and export, manual backups and maintenance, request checks, the `l10n` crate and the accessible component set |
| **M2** Schedules and errors | `0.2.0`; `0.3.0` its fixes | The scheduler, run conditions (AC power), retries, notifications (webhook, ntfy, healthchecks), service install, optional sign-in; repository locations ([decision 80](decisions/80-repository-locations.md)) |
| **M3** Browse, restore and automation | `0.4.0` | The snapshot browser, restore and download, scoped API tokens, the MCP server, plan writing and proposals, macOS signing ([decision 71](decisions/71-signing-macos-builds-without-a-developer-id.md)) |
| **M3b** Shared UI components | `0.5.0` | The shared components the pages use, moved onto Tailwind ([decision 117](decisions/117-tailwind-first.md)), page widths and Settings as tabs |
| **MVP** Ready for real-world testing | `0.6.0` | Pairing, sync and the hub's dashboard with offline alerts; hub mode in `config.toml`; the repository ownership registry and the owner prune guard; the install and hub docs; full CI on pull requests |
| **M4** AI agents | `0.7.0` | Approving a proposal from its forget preview, the dry run of a draft plan, the MCP proposal tools, the AI agents tab in Settings and the AI agents guide |
| **M5** Scheduled maintenance | `0.8.0` | Prune and check on their schedules on the machine that owns maintenance, each check's result recorded and shown, and a created repository's default schedules (#974); its queue (#970) and the daily copy of the database (#1067) came in `0.7.0`. Forget isn't scheduled ([decision 184](decisions/184-maintenance-runs-on-its-own-schedule.md), point 10) |
| **M8** Hub: visibility | `0.7.0` to `0.9.0-rc.1` | Each machine's own page and the Back up menu on a paired machine's card (#1675; the cards came in `0.7.0`), and the dashboard's fixes: failures with their reasons, offline and failure announcements, clock offsets, the hub going down; pairing tokens listed and revoked while the hub runs (#1272). Sync contract tests across releases (#267) and Podman (#1203) moved after `1.0.0`, and signed release checksums (#1079) to M18 |

### Ahead

#### Before 1.0.0

| Milestone | What's left | Feature files |
|---|---|---|
| **M9** Hub: pairing and recovery | Pairing set up in the web UI (#1665); recovering the fleet when the hub's machine is lost (#1466, #1467, #1468, #1471); attaching a long-running standalone machine (#2046) and the hold after leaving a hub (#2078) | the files its issues add |
| **M17** Repository integrity | A repository whose index lost data its snapshots use shown rather than a green run (#2165); a prune that refuses such a repository with its own code (#2167); a repository missing packs needing attention until a check finds them all (#2234: packs the cold half lacks or holds at another size count, those the earliest listing marks for deletion don't, and the signal is the check's count and the repository's condition, with no summary warning; the maintainer's call on plan Q2, 2026-12-21, decision 231); a prune stopped partway found and finished (#2168); a guarded repair run by the repository's maintenance owner (#2172) and its guide (#2166); taking over a repository restic managed (#2173); the spike on a maintainer record inside the repository (#2047), which also finds a prune Ladderback didn't run. Before M12 and M14 make prune run more often | the files its issues add |
| **M13** Safety and upgrades | What fails silently on one machine: a repository's lost password (#1728); a backup's deadline that follows the repository's `keep-delete` (#2185); a local repository's disk unplugged (#1398), with a plan's own `overdue-after` (#1750); a repository said created but not saved (#1794); the keyring warnings (#1222, #993); `db rebuild` (#580). And upgrades: what changed after an update (#1916), going back a release (#1474), install-service waiting for a running backup (#1752) | `operations/db_rebuild.feature`, and the files its issues add |
| **M20** Notifications in Settings | Notification channels and rules added, changed, tested and removed in Settings, each secret kept in the keyring or a file, and saying when no rule would report a failed backup (#1730, #2300 to #2323). After M13, since a silent failure needs a channel to reach the person | the files its issues add |
| **M12** Hub: membership, managed maintenance and restore | The hub's membership: moving machines between hubs safely (#2045), a forked recovery's hold (#2104), the hub's data folder backed up (#1770, #1847), a lost or stolen machine (#1475), a proxy on another host (#2129). Forget, prune and check managed from the hub by plan tag (#572); restore and download from the hub (#575); a repository's owner chosen on the hub (#1445); hub mode set up in Settings (#1664). Each part with its own threat model, after M13 and M17's spike | `restore/hub_restore.feature` (new), and the files its issues add |
| **M14** Set and forget | The Recommended plan with automatic forget after its backups (#1395), the first-launch guide (#1393, #1394, #1400 to #1406), the plain schedule choice (#1396), and the start page as an overview with a plan's state from its schedule (#1455 to #1457), the state in the status the overview and the tray read (decision 242) | the files its issues add |
| **M19** Running work, shown | What a running operation shows while it runs: its speed and the time it has left (#1329, #2331 to #2334), how long it has run and when it last reported (#2335, #2336), a long step reported as still working (#1212), a backup shown starting while its worker opens the repository (#2071), and the terminal following work as it happens (#2189). After M14's overview and before M11, which both show it | the files its issues add |
| **M15** API stability | The `1.0.0` API gates: one pagination contract for every REST list (#2048), a PUT accepts its GET's answer (#1868), the wire contract's schemas in a golden file (#460), the commands scripts need (#2060), and the API's last breaking fixes (#1626, #2009). And what the tray reads (decision 242): the local socket with its `[local-client]` table, and one client crate for `ladderback mcp`, the CLI and the tray. Before M11 reads the API and M16 documents it | the files its issues add |
| **M11** Menu bar and tray icon | A status icon in the macOS menu bar and the Linux tray (#385), with its menu, start at login, and desktop notifications when a backup fails and when it recovers (#1359): `ladderback-tray`, a separate program that reads the daemon only through its API, on the local socket (§16, decision 242). After M15 settles the API it reads; the hub's tray (#1361) and pausing backups from it (#1357) come after `1.0.0` | the tray's state and menu scenarios, and its `@e2e` against the real daemon (decision 242) |
| **M16** Documentation | The user docs site (#216) with its pages and the generated references (#1190, #2008), and the guide for scripts and Shortcuts (#2059). After M11, so it documents the tray too | the docs site's link and build checks |
| **M10** Polish | The metered-network run condition (#578), long tables (#1503), the web UI's bugs, and the critique fixes the milestone still holds; the maintainer moved the others to "Version 1.1.0". The last milestone before `1.0.0` | metered-network scenarios in `execution/run_conditions.feature` |
| **M18** CI and code health | Ongoing before `1.0.0`, with no place in the order: an item is pulled when it cuts CI cost or closes a gap. The `1.0.0` CI gates: full CI on pull requests (#1744) and mutation testing of the invariant crates (#1747, #2086 to #2089); the file-size ratchet (#2111) and the splits of hotspot files; contract-suite cases (#2113); the dependency majors (#1817); signed release checksums (#1079) | the files its issues add |

#### After 1.0.0

| Milestone | What's left | Feature files |
|---|---|---|
| **M6** Notification channels (in "Version 1.2.0") | Gotify, Discord, Slack, email, Telegram, Pushover, Pushbullet, web push and a webhook the user templates (#380), with the channel config fix (#402) | `notifications/` scenarios for each channel |
| **M7** Japanese (in "Version 1.3.0") | Japanese, the translation workflow and a language choice in the UI ([decision 101](decisions/101-japanese-and-the-translation-workflow.md)), released on its own once the review of its text (#707) is done | the catalog tests and the `@ui` scenarios under `ja`, the language choice in `ui/` |
| **After 1.0** | Smaller improvements and rare edge cases, among them the rest of the AI agent setup (#518) and MCP tools (#961), sync contract tests across releases (#267), adoption (#574) and MCP connect mode (#577) from the hub, charts (#579), the CodeRabbit tooling (#1821, #1823 to #1825), Podman (#1203) and the rest of the custom CSS on Tailwind (#931). A rough order after 1.0.0, open to change with feedback, is in the "Version 1.1.0" to "Version 1.4.0" milestones: 1.1.0 takes the after-1.0 fixes worth most to people running Ladderback and the critique findings moved out of M10, 1.2.0 M6 and the AI agent and MCP follow-ups, 1.3.0 M7, 1.4.0 the hub's tray (#1361) and pausing backups from the tray (#1357) | with each issue |

---

## 15. Risks

| Risk | Mitigation |
|---|---|
| `rustic_core` is pre-1.0, so its API changes | Depend on one minor release of each crate. All usage goes through the `engine` crate. Contract tests run against a temp repo in CI |
| A `rustic_core` release changes behavior (a chunker cut, a prune rule) | Move to a new release only deliberately, in a commit of its own: its breaking changes read against I2 and I3, the kill test and contract tests green, and the engine's start of an `rclone:` server compared with rustic's `rclone.rs` (decision 58) |
| A `rustic_core` upgrade adds or changes option fields | Ladderback-owned option types with a parity test per mapped struct (§6.1) |
| Divergence from rustic CLI profile semantics (list replacement, hook levels, `use-profiles`) | Golden tests: parse the rustic repo's `config/*.toml` examples and compare against expected plans; export round-trip test (§6.2) |
| rustic CLI behavior Ladderback's export relies on changes (e.g. `[forget] filter-*` starts working, `[snapshot-filter]` semantics change) | Export golden test runs against the rustic CLI version CI pins |
| A long backup collides with prune's `keep-delete` window | Worker deadline, owner prune guard and duration warnings (§7.3); 6-day default `keep-delete` |
| Clock skew between agent and hub weakens the deadline | Clock offset recorded per agent; warning above 5 min; the 1 h margin absorbs smaller skew |
| SQLite failure on unusual filesystems | Daily copy, `db rebuild`, CI on btrfs and Docker volumes (§9) |
| Config upgrades break existing installs | Schema version and migrations from M1b; refuse newer schemas (§6.1) |
| Leptos 0.8 → 0.9 migration | Keep UI components thin and logic in `api`/view-models. Migrate once 0.9 is stable |
| Hard-coded strings creep into the UI and make localization a rewrite | Generated message IDs, the unused-ID lint and Playwright pseudolocale runs from M1b (§8.4) |
| Accessibility erodes as the UI grows | Invariants A1–A6 (§0); one component set with contract tests; role-and-name-only test locators; axe-core in CI; a screen-reader pass in each milestone's definition of done (§4.5) |
| ICU4X data bloats the daemon binary | Measured in M1b: with every locale's data compiled in, ICU4X adds 1.1 MB (4%) to the stripped release daemon, so v1 doesn't trim it. Generate data for the shipped locales only if a later change makes it much larger (§8.4) |
| The bundled time-zone data bloats the daemon binary | Measured at M1b: the copy of the IANA database adds 248 KB (0.7%) to the stripped release daemon and nothing to the web UI's wasm, which looks up no zone. Kept, because without it a host with no `tzdata` reads every zone as UTC (§16 decision 30) |
| macOS TCC permissions | A code signature that stays the same across upgrades (decision 71). Detect denials and link to the settings pane. Document this in setup |
| Memory use on very large repos | Worker isolation. Restore and `dump` need the full index (`to_indexed()`); measure early with a large test repo. Document `--no-cache` and cache dir options |
| Hub is a single point of control | Agents back up without the hub. Agent owner leases last 7 days without renewal, so an outage longer than that pauses agent-run maintenance; backups continue |
| Test-first discipline erodes under schedule pressure | Red-first check, mutation testing on changed code and the definition of done (§13); no coverage gate to game |
| Fakes drift from real adapters, so green tests prove nothing | Port contract tests run against both the fake and the real adapter (§13.3) |

---

## 16. Decisions

Decisions 1–6 recorded 2026-11-08. Decisions 7–12 recorded 2026-11-08 after the adversarial review. Decisions 13–16 recorded 2026-11-08 with the development method and license. Decisions 17–18 recorded 2026-11-08. Decisions 21–22 recorded 2026-11-08 with the robustness rules and the time library. Decision 25 recorded 2026-11-09 with manual maintenance. Decision 26 recorded 2026-11-09 with adoption. Decision 27 recorded 2026-11-10 with profile interop. Decision 29 recorded 2026-11-10 with the config history. Decision 30 recorded 2026-11-10 with the time-zone data.

Each decision is a file of its own in [decisions/](decisions/), named `NN-<slug>.md` after its number, with the question it answers as its heading (`# Decision NN: <question>`). The files are the index, and no table here repeats them ([decision 162](decisions/162-the-decision-files-are-the-index.md)): `just decision-index` prints one, a row per decision in number order, and `just lint` checks the files.

## 17. Open questions

To be answered by experiments rather than by decision:

1. Does a SIGKILL during an S3, B2 or SFTP upload leave a partial object under a final pack name? **Partly answered:** the kill test covers OpenDAL's `fs` service, which is safe only with `atomic_write_dir` ([worker §4.1](components/worker.md)); a remote OpenDAL service is still open (#1778).
2. Does a Full Disk Access grant on the launchd-started daemon carry over to the worker child process, or does the worker need its own grant? **Answered** on macOS 27.3 (#281): it carries over, and the worker needs none ([§12](operations.md#12-packaging-and-deployment)).
3. How long does prune take on a large repo? That sets `prune_margin` (§7.3). **Answered by design, not yet built:** `prune_margin` is 1 h plus the longest prune recorded for the repository, so it is measured per repository; recording prune durations is #1779, and until then the margin is 1 h.

To be decided in M8, when hub and agents first talk:

4. How far may hub and agent versions differ? **Decided** in [decision 88](decisions/88-hub-and-agent-version-compatibility.md).

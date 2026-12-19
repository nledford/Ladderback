# Decision 180: Pull-request CI until 1.0

**Until `1.0.0`, a pull request runs less CI: the Firefox and WebKit journeys only for the web UI and the journeys' own code, or the `browsers` label; the steps of `Check (macos-latest)` only for what macOS builds differently; the service managers only for their adapter, their script and the install-service code; and mutation testing only on changed code in the gated crates that enforce an invariant in §0. A change to CI itself runs everything. Pushes to `main`, the nightly run and manual runs run everything, as before, and every required check still reports on every pull request** (recorded 2026-11-28, §13.1, §13.8; the maintainer's decision). It overturns item 2 and, in part, both options [decision 172](172-three-ui-shards-per-browser.md) rejected: the release-build tests stay. [#1744](https://github.com/nledford/Ladderback/issues/1744) restores full pull-request CI before `1.0.0`.

**Amended by [decision 232](232-a-script-change-runs-only-the-lanes-it-feeds.md)** (2026-12-16): in item 5, a change to a script under `scripts/` runs the lanes whose jobs run that script, as its row in `scripts/changed-paths.sh`'s table says, and every job only for `changed-paths.sh` itself or a script with no row. The scripts items 1 and 3 name keep their lanes: `install-browser.sh` and `web-packages.sh` run Firefox and WebKit, and `service-contract.sh` the service managers.

**Amended by [decision 236](236-launchd-runs-in-the-macos-check.md)** (2026-12-16): item 3's checks against the real launchd run as the last steps of `Check (macos-latest)`, and a pull request whose `service` lane is on runs that leg too; the `Service managers (launchd)` job is gone.

## Why

- **The runners are the bottleneck.** GitHub Free runs at most 20 jobs at once. On 2026-11-28 that limit was saturated from 18:40Z until past 21:00Z, with a peak of 21 concurrent jobs, and pull requests queued for runners all that time.
- **The `@ui` journeys are most of the load.** They took 52% of the 2,811 runner-minutes used from 16:00Z that day. Firefox and WebKit are six of a full run's nine journey jobs.
- **Firefox and WebKit rarely find what Chromium doesn't.** Of the last 1,000 CI runs, 62 attempts ran all three engines. On a pull request, Firefox or WebKit never failed while every Chromium shard passed. Both such failures were on pushes to `main` on 2026-11-27, and neither was rerun.
- **What still guards the invariants.** Before `1.0.0` the maintainer puts development speed first. The safety invariants (I1 to I7) and the accessibility invariants (A1 to A6) stay covered on every pull request by `Check (ubuntu-latest)`, the Chromium journeys with axe-core and the keyboard, red-first in all three engines ([decision 97](97-red-first-in-every-engine.md)) and the mutants of the invariant crates.

## Decided

1. **Firefox and WebKit** (`ui-engines`) run on a pull request that touches `crates/web/` (its components, `style.css`, `index.html`, the Tailwind input) or `ui-tests/` (the steps, the support code, the package files that pin Playwright), that changes CI itself (item 5, which covers `.github/actions/browser/`, `.github/actions/npm-ci/`, `scripts/install-browser.sh` and `scripts/web-packages.sh`), or that carries the `browsers` label. They no longer run for `crates/l10n/`, the files of `crates/adapters/http` that serve the page, `features/ui/` or another `@ui` scenario, or `rust-toolchain.toml`. Like `no-behavior-change` ([decision 171](171-guide-only-and-no-behavior-change-lanes.md)), the label counts from the next push or re-run.
2. **`Check (macos-latest)`** runs its steps when a pull request touches `crates/adapters/platform/`, `crates/adapters/secrets/`, `crates/adapters/hooks/`, `crates/lifeline/`, the engine's guarded rclone and retention files and their tests, the rclone end-to-end test helper, `src/service.rs`, `src/main.rs`, `src/composition.rs` or `src/composition/`, a `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.config/nextest.toml`, `clippy.toml` or `.cargo/` (but `.cargo/mutants.toml`, which only cargo-mutants reads, on Linux), changes CI itself, or changes a Rust file that names an operating system (`target_os` or `macos` in any case, at the head or at the merge base, so a change that takes a `cfg(target_os = …)` out counts). Otherwise the leg moves to a Linux runner with every step off and reports as passing within seconds: decision 124's item 5, the `skip` and `os` of the matrix.
3. **The service managers** run for `crates/adapters/platform/`, `scripts/service-contract.sh` and `src/service.rs`, and for a change to CI. `src/main.rs`, the manifests, the lockfile and paths the script doesn't know no longer start them.
4. **Mutation testing** on a pull request mutates changed code only in a gated crate that enforces an invariant in §0: `domain`, `app`, `secrets`, `hooks`, `config-adapter`, `interop` and `spawn-gate` (I1 to I7) and `web` (A1 to A6), the Justfile's `mutants_pr_packages`, beside `mutants_packages`. The list follows the "Enforced by" column of the design README's §0: a gated crate joins it when it starts enforcing an invariant. `Changed paths` says which folders in `mutants-crates`, the shards pass each as cargo-mutants' `--file`, and the shards are sized by their mutant count ([decision 235](235-pull-request-mutation-shards-sized-by-mutant-count.md)). A pull request that changes none of their source skips the shards, and `Mutation testing (changed code)` reports as skipped, which counts as passing; a list that can't be read mutates every gated crate. The nightly run (`Mutation testing (full, shard k of 32)`) still mutates every gated crate, and `just mutants` locally is unchanged.
5. **A change to CI itself runs everything,** as decision 124's item 7 did: a pull request that changes `.github/workflows/`, `.github/actions/`, the `Justfile` or `scripts/` (Markdown aside) runs every job, and mutates every gated crate's changed code.
6. **Unchanged on pull requests:** `Check (ubuntu-latest)`, the Chromium shards and their required aggregate, `Red-first check`, `Release-build tests`, `Wasm tests (Node)`, the workflow lint, the dependency check, the title check, the docs-only and guide lanes and `no-behavior-change`. A failure of `Changed paths` leaves its outputs empty, and every job runs as on `main`; the mutation check still fails then, as decision 171 decided.

## What surfaces on `main` only

- **Firefox- and WebKit-only breakage** from the text (`l10n`, whose `Intl` formatting differs by engine), the server's headers, cookies and downloads, a changed scenario or a toolchain bump. Decision 172's record of the MVP week, 26 WebKit and 2 Firefox failures on `main`, is the cost the maintainer accepts. Red-first still runs a new scenario in all three engines.
- **macOS-only breakage that no changed file names:** a change to a function whose only macOS caller is in a file the change leaves alone (`crates/adapters/store/src/drive_flush.rs` calls `crate::copy::beside` under `cfg(target_os = "macos")`), `cfg(unix)` code, or behavior that depends on the file system.
- **The service managers' breakage** from `src/main.rs`, a dependency bump or the composition root.
- **A surviving mutant** in a gated crate that enforces no invariant (`api`, `l10n`, `notify-adapter`, `mcp`, `releases-adapter`, `signing-adapter`, `tls-adapter`): the nightly run finds it a day after the merge at the latest.
- **`engine`, `store` and `platform`** enforce invariants too (§0) but aren't gated, so no run mutates them, before this decision or after it.

The release-build tests and the wasm tests stay on pull requests though decision 172 counted 6 release-build failures on `main` in the MVP week: they are cheap.

## Exit

Full pull-request CI returns before `1.0.0`: [#1744](https://github.com/nledford/Ladderback/issues/1744) restores the lanes as they were before this decision and marks it superseded.

## Considered and rejected

- **Decision 172's full run on every pull request.** It is the queue above.
- **Skipping the macOS leg with a job-level `if`, or a second job of its name.** As decision 124 found, the first leaves `Check (macos-latest)` "Expected" for good, and the second puts two checks under one name when the leg runs.
- **Decision 172's draft macOS lane, a crate counting when any of its files names an OS.** It would catch the caller in an unchanged file above, but run over 80 commits on `main` it skipped the leg for 13, nearly all docs-only, so it saves nearly nothing; the maintainer chose the cheap check of the changed files.

## 13. Development method

Ladderback is built behavior first and test first. The two together are how the invariants in §0 stay true as the code grows.

### 13.1 Test first, always

**Rule:** no production code without a failing test that requires it.

Every change follows red, green, refactor:

1. write the smallest failing test that names the behavior;
2. make it pass with the smallest correct change;
3. clean up with the tests green.

A bug fix starts with a test that reproduces the bug.

**Exempt:** documentation, formatting, generated code, dependency bumps with no behavior change, and spikes. Spikes live on `spike/*` branches and are never merged; their findings are rebuilt test-first.

**How CI makes skipping it visible.** No tool can prove a test was written before the code. These checks make skipping test-first visible and costly:

1. **Red-first check**, for pull requests labeled `behaviour`.
   - **What it runs.** The pull request's first commit is a `test:` commit that adds the new tests and scenarios, with `todo!()` stubs for any new API so that it compiles. CI checks out that commit and runs exactly the tests it added, by name (`cargo test -- --exact`, and the new scenarios by name in both the Rust and the `@ui` runner). An `#[ignore]`d test isn't one of them: it never runs, so it can't be red.
   - **Each one must fail at run time.** A compile error doesn't count, because it would pass vacuously. A test that already passes specifies nothing new.
   - **Why each scenario is red.** Under each red scenario the log prints `failed at:`, its first failing step and the error's message on one line, cut at 200 characters, so a reviewer can tell the expected assertion from a page that never loaded or a server error. A report the script can't read prints `no failing step in the runner's output`; the scenario still counts as red.
   - **An undefined step.** A step with no definition is red in the Rust runners and shows as such; in the `@ui` runner it is reported as undefined, which is not a failure, so the check says `GREEN`.
   - **Its own workflow.** It runs in its own workflow, `.github/workflows/red-first.yml`, so adding or removing a label re-runs it alone and not the rest of CI.
   - **Build reuse.** The base tree's build starts from a copy of the latest build of `main` that CI's build cache holds (the script's `RED_FIRST_SEED`), and the `test:` commit's tree from a copy of the base tree's. So neither builds the dependencies again, only what changed since that build of `main` and the workspace crates. `just red-first <base>` runs the same script locally, where the base tree's build stays in `target/red-first` from one run to the next.
   - **Wasm tests.** `#[wasm_bindgen_test]` tests count. When the `test:` commit adds one, the script builds both trees for `wasm32-unknown-unknown`, lists each package's wasm tests, and runs the new ones by name with `wasm-bindgen-test-runner` (under Node, as `just test-wasm` does). Each must fail at run time, like a host test, and the results show in the same `red`/`GREEN` lines, marked `(wasm32)`.
   - **What wasm costs.** A pull request that adds no wasm test pays nothing. The workflow installs Node, the `wasm32` target and `wasm-bindgen-cli` at the version `Cargo.lock` pins, as `just setup` does.
   - **The UI build.** The `@ui` scenarios run against a UI built with the tree's `just web-test` recipe when its Justfile defines one, and with `trunk build --release` when it doesn't, so a tree can build the UI with the features its scenarios need.
   - **Every engine for `@ui`.** Each new `@ui` scenario runs in Chromium, Firefox and WebKit (`LADDERBACK_UI_BROWSER`, §13.2; [decision 97](decisions/97-red-first-in-every-engine.md)), so a bug only one engine shows can be red. Chromium stays primary: a scenario that fails there is red, and the required `UI journeys` job proves it passes at the head.
   - **Red outside Chromium only.** No required job runs Firefox or WebKit, so a scenario that fails only in them counts as red only if it also passes in that engine at the pull request's head. The script then moves the `test:` commit's tree to the head, builds its UI and binary again, and runs it there. Otherwise a scenario Chromium finds nothing wrong with, failing in Firefox for a reason the branch never fixes, would pass for red. The log shows each engine under the scenario's `red` or `GREEN` line (`firefox: red, failed at: …`, `firefox at the head: passes`).
   - **What the engines cost.** The workflow installs all three engines from the caches `.github/actions/browser` keeps for that set, which ci.yml's `Browser cache for the red-first check` job saves on each push to `main` (a pull request can restore only `main`'s caches), so it takes seconds per engine. It skips them when the script's `--plan` says the `test:` commit adds or changes no `@ui` scenario, and installs them when the plan can't be computed. Each new `@ui` scenario starts the runner three times; the head build happens only for a scenario red outside Chromium alone.
   - **Where the time goes.** The log gives each phase's wall time on a `took` line of its own: the seed copies, the checkouts, each tree's build, the UI build and each scenario run.
   - **Keep both builds.** In four successful Linux runs on 2026-12-08, the base build took 189–295 s and the `test:` build 171–299 s; copying each seed took 24–59 s. One [UI run](https://github.com/nledford/Ladderback/actions/runs/48098581688) took 30 s to install the browsers. These are phase wall times, not an experiment removing either build. The base's test list distinguishes new tests from existing ones, and copying a build before checkout makes Cargo rebuild workspace sources rather than trust a potentially stale binary. Keep both builds and that ordering until an alternative proves both properties; the timings alone do not establish a safe shortcut.
   - **Older trees, the rules, and macOS.** A tree whose `world.ts` predates `LADDERBACK_UI_BROWSER` runs in Chromium alone, and the log says so. The verdict's rules live in `scripts/red-first-ui.ts`, tested by `node --test` in `just lint`. WebKit on macOS moves focus to buttons and links with Option+Tab, not Tab, unlike Linux CI, so a local run's WebKit lines can differ from CI's.
2. **Mutation testing.** The [mutation-testing rules (§13.1)](development/mutation-testing.md#131-mutation-testing) are in their own file.
3. **Squash merge.** The check runs on the pull request before merge, and pull requests are squash-merged, so the failing `test:` commit never lands on `main` and `git bisect` stays clean.

There is deliberately **no coverage percentage gate**. Coverage counts executed lines, not asserted behavior; mutation testing measures the latter.

### 13.2 Behavior first (BDD)

Every user-visible behavior starts as a Given/When/Then scenario in `features/<context>/*.feature`, written in the ubiquitous language (§3.1) before any test or code for it. Scenarios describe outcomes, never endpoints, tables or crates. Tests of the test tooling itself are not scenarios but `node --test` files: `scripts/*.test.ts`, which `just lint` runs and which need no browser, and, beside the UI test tooling, `ui-tests/support/*.test.ts`, which `just test-ui <engine>` runs before the scenarios, those that need a browser (`*.browser.test.ts`) in that engine.

- **Runner:** the `cucumber` crate (cucumber-rs). `crates/app/tests/acceptance.rs` (`harness = false`) runs every scenario tagged neither `@e2e` nor `@ui`. Because it lives in `app`, `cargo mutants` runs it for every `app` mutant.
- **Default level:** steps drive `app` use cases with the in-memory fakes and the fake clock, so scenarios about sleep, deadlines, leases and catch-up run in milliseconds and deterministically.
- **`@e2e` scenarios** run from the root `tests/e2e.rs` against the real `ladderback` binary with scratch repositories. Rules enforced in adapters (request checks in `http`, the deadline watchdog in the worker) are specified this way.
  - **Blocking steps.** cucumber-rs polls every scenario of the runner from one task, so a step that blocks for long (`rustic_core`, waiting for a daemon to start, thousands of file writes) runs through `blocking(…)` in `tests/e2e.rs`, which waits on a blocking thread.
  - **Four at once.** The runner runs 4 scenarios at once, because each backup's worker uses every core.
  - **The stall check.** The run fails when the runner's thread was unavailable for more than 8 s, before the operation log's 10 s wait for a connection (#92) can run out.
  - **Raw HTTP.** A step that speaks raw HTTP to the daemon opens its connection with `testkit::net::connect`, never `TcpStream::connect`, which clippy bans: the runner starts `tokio::process` children, so tokio handles `SIGCHLD`. On macOS a signal that interrupts `TcpStream::connect` makes it return a stream that is not connected yet, whose write fails with "Socket is not connected" and whose read waits for its timeout and fails with `WouldBlock` (#170).
- **A time limit on each scenario.** Both Rust runners watch their scenarios with `testkit::scenario_watch` from a thread of its own.
  - A scenario that runs longer than its runner's limit (60 s for the acceptance runner, 120 s for the `@e2e` one) stops the run with exit status 1 and its name and line. So a step that waits for something that never comes fails within minutes instead of holding CI until it cancels the job (#246).
  - When the run ends, each runner names its slowest scenario, the figure the limit is chosen from. Raising a limit to fit a slow scenario is weakening a check.
- **How a hang shows.** When the runner's stdout isn't a terminal, as in CI or `just test > log 2>&1`, the scenario watch also writes a line on stderr as each scenario begins (`e2e runner: began "<scenario>" (<feature file>:<line>)`) and ends (`… ended "<scenario>" (…) after 3.2s`).
  - A run that hangs where the limit can't see it, after a scenario's `after` hook (its world being dropped) or at the runner's own end, then still shows in the log which scenarios ran last and whether any began and never ended (#638).
  - In a terminal the lines stay off, since cucumber's writer redraws its last lines there.
  - A hang that outlasts every limit fails CI's `just test` step at its own limit (§13.8), which keeps the step's log; the last `Running` or `Doc-tests` line cargo printed there names the suite that held it.
- **No process outlives its scenario.** A step that starts `ladderback serve`, or any process that runs until something stops it and inherits the runner's stdout or stderr, starts it as a `testkit::children::Owned`. The pipe holder in `tests/steps/operations.rs` needn't: its output is piped, and it lets go when the runner's end of its stdin closes.
  - The scenario's end drops it, whether the scenario passed, failed or panicked, and the scenario watch ends every one still running before it stops a run at its limit, since `std::process::exit` runs no destructor.
  - Ending one stops the process, kills the process group each of its children leads (the workers and hooks of a daemon still running each lead one), then kills and reaps it.
  - Why: a daemon left running would hold the runner's output pipe, and whatever waits for that pipe to close, `just red-first` among them, would wait for its own timeout (#499).
- **`@ui` scenarios** drive the browser. They share `features/` with the rest, but run under `@cucumber/cucumber` (Node) with Playwright, from M0. Both Rust runners skip them. Their steps find elements only by role and accessible name (`getByRole`), so a control a screen reader can't identify can't be tested either (A2).
  - **A step waits for what it expects until its own limit** (`ui-tests/support/patience.ts`, #1104): 30 s, or what `stepLimit(ms)` gives a step that needs longer, never a shorter deadline of its own. On a loaded machine the page is only slow, not wrong. Steps import `expect` from `ui-tests/support/expect.ts`, whose assertions wait that long too, and poll through `untilStepLimit`, which fails a second before the limit with the last value read. Where the page or the scripted daemon tells when the thing happened, as `Signal` does, the step waits for that rather than polling.
  - A wait for something to go away because the step caused it is such a wait. A check that something does *not* happen keeps a short window of its own, named and commented as one.
- **The `@ui` scenarios run three at a time.** `LADDERBACK_UI_WORKERS` (`ui-tests/cucumber.ts`) sets how many, 3 when unset or empty; 1 runs them one at a time, and anything but a whole number from 1 to 16 stops the run with an error.
  - Each worker is a thread with its own browser and its own shared daemon, and a scenario that starts a daemon of its own gives it its own scratch folder and port. So workers share only what they read: the binary, the built UI and the fixture repository.
  - A scenario must not depend on another having run before it, on the same worker or at all.
  - The red-first check runs one scenario, or an outline's few rows, so it sets 1 rather than start a browser and a daemon per worker for them (§13.1).
- **No daemon outlives its `@ui` worker** (`ui-tests/support/teardown.ts`, #866). A worker's end-of-run hook stops its shared daemon alongside the browser's close, not after it, and removes the scratch folder whatever failed; a scenario's own daemon stops the same way in its `After` hook. The hook waits for the browser past the 30 s Playwright gives one to exit before killing it, and its own limit covers that wait.
  - A daemon gets SIGTERM. One still running after `STOP_MS` is killed with the process groups its workers and hooks lead, as the e2e runner does, and the hook fails saying so: a daemon that doesn't stop in order is a fault to show, not hide.
  - A worker is a thread, and cucumber-js terminates it without an `exit` event, while its daemons are processes. So `startServer` tells the main thread each daemon's ID, and the main thread kills any still running, the same way, when the run's process exits.
  - Why: a hook that closed the browser first, within the same 30 s, timed out on a busy machine before the daemon got SIGTERM, and the daemon held its port and scratch folder after the run.
- **The `@ui` journeys run in three engines:** Playwright's Chromium, Firefox (Gecko: Firefox, Zen, LibreWolf, Tor Browser) and WebKit (Safari's engine, the closest stand-in for Safari that runs unattended, though not Safari itself), so a layout, focus-order or ARIA difference in one of them fails a journey (A1–A6 hold in every browser a person uses).
  - `LADDERBACK_UI_BROWSER` (`chromium`, `firefox` or `webkit`; `ui-tests/support/world.ts`) picks the engine, Chromium when unset; `just test-ui webkit` sets it.
  - `LADDERBACK_UI_SHARD=1/3 just test-ui [engine]` runs the first of three shards of the scenarios, as CI does; shards 1 to 3 together are every `@ui` feature file once. `scripts/ui-shards.ts` splits the files by their measured times in that engine (`ui-tests/timings.json`), longest first, each to the shard with the least time so far; a file the table doesn't name counts as the median file. `just ui-timings <run-id>` refreshes the table from a CI run's JUnit reports (`scripts/ui-timings.ts`). cucumber-js's own `--shard` still works and deals the scenarios out by count. Every shard runs the `node --test` files, which takes about 2 seconds in Chromium.
  - CI runs each in its own Linux jobs, from `.github/actions/browser`, which installs the engines it is given and their system packages, and each job names one engine and one of its three shards and runs on the one build of the web UI and the binary its run makes (§13.8). Only the Chromium check, `UI journeys`, is required (§13.8), and until `1.0.0` Firefox and WebKit run on a pull request only when it touches the web UI or the journeys' own code, changes CI, or carries the `browsers` label (§13.8). The red-first check runs a new scenario in all three (§13.1).
  - A step whose browser behavior differs by engine branches on `engine` from `world.ts`, with its reason, and never skips (grep `engine` in `ui-tests/` for the branches); a difference in the product itself is a `fix:` after a `test:` scenario that fails in that engine (decision 97).
  - One Firefox workaround covers every page rather than a step: Playwright 1.65's Firefox crashes the page once an element's `ariaLabelledByElements` is read both in the page's main world and in Playwright's own (#774, microsoft/playwright#43967), as axe-core and a lookup by role and name do on a page with `aria-labelledby`. So in Firefox each scenario's browser context takes the property off `Element.prototype` before the page's scripts run (`ui-tests/support/labeledby-crash.ts`). axe-core and Playwright's main-world reads then fall back to the `aria-labelledby` attribute, which names the same elements, and `ui-tests/support/labeledby-crash.browser.test.ts` checks that the scan still passes a name given that way and reports a reference to an element the page doesn't have. It comes out with the Playwright release whose Firefox has the fix (1.66).
- **A failed `@ui` scenario leaves a trace and a screenshot.** Each scenario's browser context records a Playwright trace (`ui-tests/support/world.ts`). A scenario that passes throws it away; one that fails keeps it, with a screenshot of the page, in `ui-tests/reports/failures/<engine>/`, at the step that failed, and its report names both files.
  - `just test-ui` empties `ui-tests/reports/` first and writes cucumber-js's JUnit report there too (`ui-tests/cucumber.ts`). Open a trace with `node_modules/.bin/playwright show-trace <file>` in `ui-tests` (not `npx`, for the reason AGENTS.md gives), or at trace.playwright.dev.
  - When a UI job fails, CI uploads the folder as an artifact named after the engine, the shard and the run attempt, kept 14 days, so a failure seen only on CI, such as a page crash, can be read from the run (#998). Every UI job uploads its JUnit report too, failed or not (`ui-junit-<engine>-<shard>`, also 14 days), for the scenarios' times.
  - A page that crashed has no screenshot; its trace still shows each step up to the crash.
- **What runs in a browser** ([decision 181](decisions/181-what-runs-in-a-browser.md)). An `@ui` scenario checks what only a browser can see or do: focus and keyboard walks, the pointer contracts, axe-core and the accessibility tree, computed style and emulated media, layout at 320 px with 200% text, live regions, routing, the content security policy, sign-in and the daemon's round trip. Every A1–A6 check and every journey stays in the browser. What a pure function decides (an order, a format, a wording, an input mapped to a state) is a host test in its crate, or a `wasm_bindgen_test` when the function is built only for wasm32, named after the scenario it replaces, and one `@ui` row stays as the check that the function reaches the page. No assertion is deleted: it moves to a cheaper runner that checks the same thing, or into a scenario that visits the same page.
  - **An outline's rows vary a browser axis:** colors, forced colors or reduced motion, direction, width, text size, input one engine handles differently, a locale that changes the layout, or a distinct page or component. An `@ui` outline has at most 6 rows unless a comment directly above each of its Examples names the axis and why (`# Browser axis: width; …`, from the list in `ui-tests/scripts/outline-rows.ts`), which the journey lint checks. The gallery checks each demo's address, axe-core scan and ARIA snapshot on one page load.
- **Running the `@ui` journeys on Fedora.** `just setup` installs the tools and Playwright's three browsers, but not the system libraries a browser needs to run the `@ui` journeys (`just test-ui`). On Fedora, work in a [toolbox](https://containertoolbx.org/) or [distrobox](https://distrobox.it/) container: it is the only place `dnf` works on an atomic host (Silverblue, Bazzite), and it keeps the host clean on Workstation and Server too.

  ```sh
  toolbox create ladderback && toolbox enter ladderback
  sudo dnf install nss atk at-spi2-core libdrm libxkbcommon libXcomposite libXdamage libXfixes libXrandr mesa-libgbm alsa-lib
  ```

  Outside a container, Workstation and Server take the same list with `sudo dnf install`; an atomic host can layer it with `rpm-ostree install`, which needs a reboot. This list is what headless Chromium needs to launch on Fedora 45; Firefox and WebKit may need more, and Playwright names their packages for Ubuntu and Debian only.
- **A milestone is done when its feature files pass** (§14).

Examples, one per core rule:

```gherkin
Feature: Catch-up after sleep
  Scenario: Missed hourly runs collapse into one
    Given the plan "home" runs every hour
    And the laptop slept from 09:00 to 13:30
    When the laptop wakes and the network is ready
    Then exactly one backup of "home" is queued
    And its trigger is "catch-up"

Feature: Forget only touches managed snapshots
  Scenario: Untagged history survives a forget
    Given the repository holds 40 untagged snapshots from an old cron job
    And it holds 10 snapshots managed by the plan "home"
    And the plan "home" keeps the last 3 snapshots
    When the maintenance owner runs forget
    Then 7 snapshots managed by "home" are deleted
    And no untagged snapshot is deleted
    And the repository page lists 1 unmanaged group

Feature: One maintenance owner
  Scenario: A second claim is rejected
    Given the agent "server1" owns maintenance for repository "nas"
    When the agent "laptop" asks to own maintenance for "nas"
    Then the claim is rejected
    And both machines show the rejected claim

Feature: Backup deadline
  Scenario: A backup that slept past its deadline writes no snapshot
    Given keep-delete for repository "nas" is 6 days and its prune margin is 2 hours
    And a backup of "home" started reading the index on Monday at 09:00
    When the laptop sleeps until the following Monday at 09:00
    Then the backup ends as failed with reason "deadline passed"
    And no snapshot from that backup exists

Feature: Restores from the hub
  Scenario: An agent that hasn't opted in refuses a hub restore
    Given the agent "laptop" does not allow restores from the hub
    When the hub requests a restore of a snapshot to "laptop"
    Then the restore is refused
    And no files are written on "laptop"
```

**Known CI traps of the scenarios.** Keyed by what you see; AGENTS.md keeps one line for each.

- **"Temporary failure resolving 'security.ubuntu.com'", then "install-browser: apt failed; trying once more in 30 s"** in a `UI journeys` job or the red-first job: the runner couldn't reach Ubuntu's package servers. The browsers' system packages come from a cache (`.github/actions/browser`), so this happens only when the cache misses, after a new runner image or Playwright version, and after Quad9 and one retry have failed too. Nothing in the change causes it; rerun the failed jobs once it clears (`gh run rerun <run-id> --failed`).
- **Version scenarios expect `Version …+<sha>` of a commit made during the run** (`version.feature`, `update_notice.feature`, `daemon_log.feature`; some wait out the whole 30 s step limit): the binary carries the commit it was built from, but the steps read the checkout's live git state (#590). Don't commit or edit tracked files while `just test-ui` runs; rerun without.
- **A layout scenario passes on macOS and fails on CI by a few pixels, or a line wraps** (the header's one-line and height checks): CI's Linux fonts are wider than macOS's. Leave real margin, measured with the text about 5% wider (or in a Linux container with DejaVu Sans, CI's font); never raise the scenario's limit.

### 13.3 Test levels by ring

Each ring of the architecture is tested at its own level:

| Ring | Tests | Tools | Examples |
|---|---|---|---|
| `domain` | Unit and property tests | `proptest` | `ForgetSelection` partitions, `Deadline`, lease transitions (I1: at most one maintenance owner per repository over random lease histories, `maintenance::lease::properties`), `NextRun` across DST, `WakeDetector`, `Redactor` |
| `app` | Use-case tests and BDD scenarios with fakes | cucumber-rs, fake clock | Catch-up, retries, overlap, claims, prune guard waiting, deadline stop decision, restore policy |
| Adapters | **Port contract tests** (§3.2), plus integration tests against real infrastructure and property tests | sqlx on SQLite (also on btrfs in CI), scratch rustic repos (local + one OpenDAL backend), rustic CLI golden tests, golden config files per schema version, `proptest` for the config file's round trip, WebSocket over loopback | Store contract and `try_start`, kill-at-random-points test, import list replacement, export round trip, config migrations, config written and read back, outbox replay |
| `http`, `web` | Request handling, view models and components | axum `oneshot` requests; Leptos view-model unit tests; `wasm-bindgen-test` for component structure; Playwright against the component gallery for component behavior; announcer tests (§4.5) | Host and Origin checks, auth, step-up confirmation; dashboard state from `UiEvent`s; dialog focus return; announcer merging |
| `l10n` | Catalog and formatting lanes (§8.4) | `fluent-bundle`, `fluent-pseudo`, `wasm-bindgen-test` (`just test-wasm`) | Every message ID and error code formats in `en-US` across its selector branches; `NUMBER` drives plural selectors; `NUMBER`/`DATETIME` in `de` and `ja` with both formatters |
| System | `@e2e` scenarios on the real binary; `@ui` journeys with axe-core and keyboard-only runs (§4.5) | cucumber-rs; `@cucumber/cucumber` with Playwright | First backup end to end; deadline with a real worker; hub pairing; restore into a new folder; each journey by keyboard alone |

Domain behavior is never mocked. Doubles replace ports only: slow, external or nondeterministic boundaries.

### 13.4 Definition of done

A change is done when:

- its scenarios exist and pass;
- the red-first check passed;
- no mutants survive in its changed code in a gated crate (§13.1);
- any new port has a contract test run against both fake and real adapter;
- every invariant in §0 it touches has a test;
- for UI changes: axe-core is clean, the journey works by keyboard alone, and new components have contract tests; the milestone's screen-reader pass covers them (§4.5);
- docs are updated, and `fmt` and `clippy` are clean, which includes the robustness rules (§13.5);
- paragraphs and list items in `docs/` run to at most 150 words, which `just lint` checks (`scripts/check-paragraph-length.ts`);
- the tracked text files spell in American English, but for the stored and wire values and the `behaviour` label, which `just lint` checks (`scripts/check-american-spelling.ts`);
- the user docs site in `docs/guide/` builds with the pinned mdBook and every link in it resolves, which `just lint` checks too (`just docs-site`; §16, decision 128); for a change to the site, axe-core finds nothing on its pages either (`just docs-site-a11y`, which the `Docs site` workflow runs; §13.8).

### 13.5 Robustness rules

These rules keep the daemon running and the workspace safe to work in. Rules 1 to 4 are §16, decision 21; rules 6 and 7 cite their own. The daemon runs unattended and owns the operation queue: a panic in it silently stops backups, and input it didn't expect is the likeliest cause of one.

1. **Never crash in non-test code.** No `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!` or `unimplemented!` outside tests.
   - Return typed errors through `Result` and `?`; use `let … else`, `ok_or` and `unwrap_or…` only where the fallback can't hide corruption.
   - The one exception is a provably infallible case, written `#[expect(clippy::expect_used, reason = "why it can't fail")]` with `.expect("…")`.
   - A poisoned mutex is `lock().unwrap_or_else(PoisonError::into_inner)` or an error, and a thread join is a `Result`.
   - **Enforcement.** Every production crate root (each `lib.rs`, `src/main.rs` and the `web` crate root; crate-level `//!` docs come first) carries `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]`. The deny is not in `[workspace.lints]`, which would also reach integration tests and the cucumber runners.
   - **In tests.** Clippy lets tests use `unwrap`, `expect` and `panic!` (`allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests`); `todo!`, `unimplemented!` and `unreachable!` stay denied in tests too.
   - **`clippy.toml`.** Clippy reads the nearest `clippy.toml` only, so the root file covers the crates without one and `crates/{domain,app}/clippy.toml` repeat its settings: this rule's three `allow-*-in-tests` and rule 7's two; `just architecture` checks that every `clippy.toml` and every crate root agree.
   - **Printing.** `src/main.rs` also denies `clippy::print_stdout` and `clippy::print_stderr`, because `print!` and `eprint!` panic when nobody reads what they print: a command writes through `output` and takes the failure (§4.5).
   - **Where it doesn't hold.** `testkit` is test support and has no deny. A red `test:` commit's `todo!()` stubs (§13.1) are the one place the lint doesn't hold, and the next commit removes them.
2. **Input-derived numbers are hostile.** Bytes from outside the process (the worker's stdout lines, the `JobSpec` on its stdin, `/api/v1` and other HTTP requests, `config.toml`, imported rustic profiles, later hub sync messages) never size an allocation unbounded and are never indexed unchecked.
   - Use `get()`, not `[i]` or `[a..b]`, on input-derived offsets.
   - Use checked or saturating arithmetic on sizes and counts.
   - Cap line and message lengths; the worker protocol's cap is in §4.1.
   - Slice strings only at char boundaries.
   - HTTP bodies are not read into memory by the M0 UI server, and axum's `DefaultBodyLimit` (2 MiB) bounds every extractor that does; a handler that needs more states its limit.
   - Clippy checks the indexing and the slicing (rule 7).
3. **Visible test skips.** A test that can't run here, such as `chmod 000` under root or a backend tool that isn't installed, calls `testkit::skip!(reason)`, never a silent early return or a bare `eprintln!`.
   - **The skip log.** The macro prints `SKIPPED <module path>: <reason>` to stderr and appends it to the file named by `LADDERBACK_SKIP_LOG`. `just test`, `just test-acceptance` and `just test-e2e` run through `scripts/with-skip-log.sh`, which points that variable at a fresh file in the target directory (`$CARGO_TARGET_DIR`, default `target/`) and lists its lines after the run, also when tests fail and without changing the exit status.
   - **`just test`.** It runs `cargo nextest` (which captures a passing test's stderr, so the log file is what makes a skip visible), the doc tests and both cucumber runners under that one log. nextest can't run the cucumber runners (`harness = false`), so `.config/nextest.toml` filters them out and `just test` runs them with `cargo test`. A failing suite doesn't stop the ones after it: all four run, and the recipe then fails, naming each suite that failed, so one CI run reports every failure. Only an interrupt (Ctrl-C, a canceled run) stops it early, at the suite it reaches.
   - **`.config/nextest.toml`.** The same file terminates a test that hangs for 120 s. Its `ci` profile retries a failing test twice, reports a test that passed on retry as flaky, runs every test despite failures and writes `target/nextest/ci/junit.xml`, which CI uploads.
   - **In CI.** CI runs `just test` with `NEXTEST_PROFILE=ci`, so skips show in its log; the macOS check runs `just test-macos`, which is nextest and `@e2e` alone (decision 237).
   - **`testkit`** is a dev-dependency only (`just architecture` checks it).
4. **Parallel agents.** Each agent works in its own git worktree under `.worktrees/<slug>`, which git, cargo-mutants and Docker builds ignore, with its own `CARGO_TARGET_DIR`, its own ports (never `just serve`'s 9898) and its own scratch folder.
   - **Shared paths.** It never runs `rm -rf` on a shared path, deletes its target directory when done, and keeps every `Cargo.toml` valid at all times: one broken manifest breaks every build in the workspace.
   - **Creating one.** `git worktree add --no-track -b <branch> .worktrees/<slug> origin/main` from the main checkout: `--no-track`, so a `git pull` in it can't try to merge `main` into the branch. The agent edits and runs commands only there. When a tool resolves relative paths against the main checkout, it passes absolute paths or the `.worktrees/<slug>/` prefix; a container that runs tests mounts the worktree, not the main checkout, which holds every other worktree.
   - **No `git stash`.** One stash serves every worktree, so a `pop` can take another agent's entry. For a clean tree, commit to the branch (a `wip:` commit, reset later) or check out a detached copy with `git worktree add --detach`.
   - **Who works on an issue.** An agent that starts on an issue labels it `in-progress`, and one choosing work skips an issue that carries the label. Work stays invisible on GitHub for hours before its pull request opens, and two agents on one issue duplicate it or collide. The label comes off when the pull request that closes the issue opens (a `Part of #N` pull request leaves it on, as its issue isn't done), or when the work stops, with a comment on what was learned. A label with no running agent behind it is removed at the next look at the queue: agents stop partway (a request budget, a crash), and a label left behind claims work nobody is doing. Someone who can't label issues says on the issue that they're working on it.
   - **Nested agents.** An agent may delegate to agents of its own, ones that edit code too. A nested agent starts without these rules, and one once edited the main checkout, so each task it is given names the worktree, branch and `CARGO_TARGET_DIR` it works in (its own, as above), the files it owns, and these rules (`AGENTS.md`). Agents that edit never share a worktree. The starter integrates their work, runs the checks that prove it (a subagent's report is a claim, not evidence), and gets the change its one adversarial review. Nested agents count toward item 5's limits.
   - **rustic's cache.** The `rustic` CLI run by hand (a fixture repository, a measurement) gets `--no-cache` or a `--cache-dir` inside the scratch folder: otherwise it writes to the developer's real cache folder, which `just try` and the tests keep out of (§16, decision 59).
   - **cargo-mutants.** The mutants recipes unset `CARGO_TARGET_DIR` and `CARGO_BUILD_TARGET_DIR` for cargo-mutants (the Justfile's `mutants_env`, which also sets what §13.1 says builds each mutant incrementally), so each of its jobs builds in its own copy of the tree. The config-file keys `build.target-dir` and `build.build-dir` are out of scope, because the repo sets neither.
   - **Why mutants need their own folder.** Cargo judges a crate up to date by file times and by paths relative to the workspace, not by where the copy is. In one shared target directory, a job can find the crate another job just built up to date and test that job's mutant instead of its own, so a mutant is counted caught, missed or timed out wrongly. Even with one job, the last mutant's build stays in that folder, and the worktree's next `cargo test` finds it up to date and tests the mutant.
   - **The daemons the tests start.** The same goes for them: a test that starts `ladderback serve` gives it a data and a config folder of its own with `testkit::daemon::isolate` (`LADDERBACK_DATA_DIR`, `LADDERBACK_CONFIG_DIR`), never the platform's, which a developer's own daemon uses. A shared operation log means racing migrations, `NewerSchema` on a branch older than the real database, and test writes in the real log.
   - **A scratch home for every test binary.** `just test`, `just test-macos`, `just test-release`, `just test-acceptance` and `just test-e2e` run through `scripts/with-test-home.sh`, which has Cargo and nextest start every test binary (the cucumber runners and the doc tests too) through a target runner, `scripts/test-home-runner.sh`. The runner points `HOME` and the XDG data, config, cache and state folders into one scratch home and removes the `LADDERBACK_*_DIR` overrides.
   - **What the scratch home checks.** Where the platform keeps the config, that home holds a `config.toml` of a newer schema, so a daemon that reads it refuses to start. After the suites, the recipe fails when anything else is left there, naming the paths, and when the runner never ran (a build for another target).
   - **Cargo's own `HOME`.** Cargo itself keeps the real `HOME`: changed for Cargo or the toolchain's wrappers, it rebuilds everything and writes to that folder. A raw `cargo test` or `cargo nextest run` gets none of this. For the same reason the runner keeps the toolchain managers' own folders for the test processes (`RUSTUP_HOME`, `CARGO_HOME` and mise's `MISE_*_DIR`, at the caller's values or their defaults in the real home): a test that runs `cargo`, `node` or `python` through a shim would otherwise have rustup install a toolchain, and mise write its wrappers and caches, into the scratch home.
   - **What it can't see.** The check can't see a file a test removes again, a write by a daemon that outlives the run, or a test that expects the daemon to refuse to start and gets that refusal from the planted config. The `@ui` journeys start the daemon from Node in scratch folders of their own.

5. **How many agents at once.** Whoever starts agents starts with 3 and keeps to these limits:
   - **Agents that edit code:** 2 or 3. Each has its own worktree (item 4), and every extra branch still costs a rebase and a review.
   - **Agents running heavy local work** (builds, test suites, mutants, Docker): 2 to 4, by what the machine can take. Here that's nearly every agent that edits code, because each one builds and tests in its own target directory.
   - **Read-only research** (searching code, reading docs, auditing separate modules): 5 to 8, and never more than 10.

   Each agent is asked for a short, structured report. Raise the number only for independent, read-only work, while the starter is waiting on its agents rather than the other way around. Lower it when edits conflict, work is duplicated, or requests start failing with HTTP 429.

   The limits are low for these reasons:
   - **Rate limits:** every agent draws on one requests- and tokens-per-minute budget, and past it, agents spend their time retrying.
   - **Cost:** each agent starts without the starter's context and rebuilds it by reading the same files again.
   - **The starter's context:** every report lands in the starter's context window, and many long reports leave it worse at combining them.
   - **Few truly independent pieces:** real work rarely splits into more than about 5, and the time saved past that goes on reconciling results.
   - **Review:** checking each agent's work is what limits throughput.
   - **One machine:** parallel builds compete for CPU, memory and disk, and slow one another. Under that load, timing-sensitive checks fail for reasons outside the change, such as an `@e2e` scenario losing its connection (`NotConnected`) or a mutant timing out.

6. **Unsafe code.** The workspace forbids it (`unsafe_code = "forbid"`, root `Cargo.toml`), and no source has any. Anywhere but the places below, unsafe code is refused. The maintainer allows it on three conditions (2026-12-18): no safe alternative exists, its use is told honestly (when, where and why), and it is documented and justified.
   - **The places.** The design allows it only in:
     - a single module of `crates/adapters/platform`, for a macOS reader of the Wi-Fi network's name, and only if the commands that reader runs instead stop working (§16, decision 80, point 11; none exists, since the commands do);
     - a single module of `crates/adapters/desktop`, macOS only, for the tray's `unsafe` calls, the `unsafe impl`s and unsafe method attributes of its `define_class!` declarations, and only those the tray's spike shows have no safe route, named in its amendment with the alternatives tried (§16, decision 242; none exists yet).
   - **The rules for each place:**
     - **Its lints.** That crate writes out its lint tables in full, because a crate can't take `lints.workspace = true` and override a lint, with `unsafe_code = "deny"`, `clippy::undocumented_unsafe_blocks` and `clippy::multiple_unsafe_ops_per_block` denied, and `#![expect(unsafe_code, reason = "…")]` on that one module.
     - **Its proof.** Every `unsafe` block, `unsafe impl` and unsafe attribute has a `// SAFETY:` comment naming the invariant or the platform's contract that makes it sound, and every `unsafe fn` it calls is listed in the module's documentation with the upstream line that states its contract.
     - **Its surface and review.** The surface is the smallest set of safe functions that does the job (one, for the Wi-Fi reader), each listed in the module's header, and the review checks every comment against the platform's documentation; inside a macro such as `define_class!`, where clippy may not see the blocks, the review is the only check.
   - **The rules for any unsafe code.** It is written only when absolutely necessary: when no safe API, crate or operating-system interface does the job. It is documented in the open: a `// SAFETY:` comment on each `unsafe` block, and a module header that says why no safe route exists. Until the design allows a place, `just architecture` refuses `unsafe` blocks and items everywhere, and any crate that doesn't take the workspace's lints; the `#[unsafe(…)]` attribute form is not refused yet (#2462).
7. **The lint set.** Beyond clippy's default `all`, `[workspace.lints.clippy]` in the root `Cargo.toml` turns on six lints, and `just lint` fails on any warning (§16, decision 105). Their settings, `excessive-nesting-threshold = 6` and `allow-indexing-slicing-in-tests = true`, are in every `clippy.toml`, and `just architecture` checks that the files agree. Each lint is there for one reason:
   - **`cognitive_complexity`**, at clippy's default of 25: no function harder to follow than that lands unnoticed. A function over it is split, not exempted. Clippy has no cyclomatic-complexity lint.
   - **`excessive_nesting`**, at 6 blocks: it catches the deep nesting the cognitive score misses. Early `continue`s, `let … else` and helpers flatten it.
   - **`allow_attributes` and `allow_attributes_without_reason`**: every exemption is `#[expect(…, reason = "…")]`, whose reason says why the case is safe. An expectation that no longer fires is a warning itself, so a stale exemption gets deleted. One that fires in some builds only (a feature, a target, a test build) sits under the `cfg_attr` of those builds. `allow_attributes` sees outer attributes only, so `just architecture` refuses an inner `#![allow(…)]`.
   - **`indexing_slicing` and `string_slice`**: rule 2's `get()` and char-boundary slicing, checked. Tests may index (`allow-indexing-slicing-in-tests`), but not slice strings unchecked, and a contract suite or a step file is not a test to clippy: they use `get()`, iterators or patterns. Where an index is clearer, an `#[expect]` gives the proof in its reason.

   Left out: `too_many_lines`, which mostly flags exhaustive `match`es over closed enums; `missing_docs`, a decision of its own; and `arithmetic_side_effects`, which flags all arithmetic, not only input-derived numbers.

8. **Decisions.** How a §16 decision is filed and numbered:
   - **Decision files.** A §16 decision is a file, `docs/design/decisions/NN-<slug>.md`, and its heading, `# Decision NN: <question>`, is its entry in the index: §16 keeps no table of them (decision 162). `just decision-index` prints the index; `just lint` fails on a bad name or heading, two files with one number, or a row linking a decision in §16.
   - **Numbers.** A decision gets its number when its branch rebases before merging, the next after the highest on `main`. Branches open at the same time can't see each other's decisions, so a number taken earlier can clash, and the branch that merges second renumbers its file and every reference to it. Two decision files never share a path, so a branch that adds one is updated from `main` before it merges whenever `main` has added one since their merge base (§13.8), and `just lint` then fails it until it renumbers.

### 13.6 Dependency checks

**`cargo deny`, with the policy in `deny.toml` at the repository root** (§16, decision 43).

`just deny` runs `cargo deny --locked --all-features --workspace check` (`--workspace` because `web` is not a dependency of the root package) against the lockfile for the host targets (Linux and macOS, both architectures) and `wasm32-unknown-unknown`, and checks four things:

- **Advisories.** RustSec vulnerabilities, unmaintained and yanked crates fail. An advisory that can't be fixed with `cargo update -p <crate>` inside the requirements of `Cargo.toml` and of the crates above it is listed under `ignore` with its ID, why it doesn't reach Ladderback, and what ends the ignore; there is no entry without a reason.
- **Licenses.** An explicit allow list of permissive licenses, compatible with MIT OR Apache-2.0, built from what the tree uses.
  - An `OR` expression passes on any one allowed term, so `self_cell`, which offers `Apache-2.0 OR GPL-2.0-only`, is used under Apache-2.0 and GPL stays off the list.
  - The one dependency that has only a copyleft license, `option-ext` (MPL-2.0, file-level copyleft, which we never modify), is allowed by name as an `exception`, so a second MPL-2.0 crate fails.
  - A license not on the list is the maintainer's decision, not an edit made to turn the check green.
- **Bans.** Wildcard requirements are denied; duplicate versions only warn, because the tree has some we don't control. `chrono` is denied except as a dependency of `suppaftp`, `rmcp` or `schemars`, which can't drop it (decision 22), so a Ladderback crate that starts to use it fails.
- **Sources.** crates.io only, and no git repository: the engine crates come from their crates.io releases too (decision 7).

**npm audit.** `just npm-audit` runs `npm audit --audit-level=high` on `crates/web/package-lock.json` (the Tailwind CLI, which builds the shipped stylesheet in the release build) and `ui-tests/package-lock.json` (the UI test harness). Every package in both is a dev dependency, so all of them are audited: `--omit=dev` would leave nothing. A high or critical advisory fails it; a low or moderate one is printed and passes.

- **An advisory with no fix.** npm audit has no ignore list. A transitive advisory the direct dependency hasn't fixed yet is fixed with an `overrides` entry in that folder's `package.json`, pinning the patched version, with a comment in the pull request on why and what ends it. Where no patched version exists, the job stays red until one does or the maintainer accepts it; it isn't a required check, so it doesn't block merging.
- **Dependabot.** `.github/dependabot.yml` covers both lockfiles for security updates only, as for Cargo, with the `build` prefix, so its pull requests pass the title check and stay out of the changelog.

**In CI.** The `Dependencies (cargo-deny)` job runs `just deny`, then `just npm-audit`, on pull requests that touch more than docs, and every night.

- The RustSec and npm advisory databases change without any code change, so a new advisory first turns the nightly run red, before a pull request does; an open pull request's next run shows it too.
- A scheduled run notifies no one, so a failed nightly run opens an issue titled "Nightly dependency check failed", or comments on the open one.
- It is not a required check yet; the maintainer may add it to the ruleset once it has proved stable.
- `just verify` leaves both out because they need the network.

**The Docker image's base.** The `Containerfile`'s `debian:13-slim` is pinned by digest (operations.md §12), so it never moves on its own. `.github/dependabot.yml` proposes a new digest of that tag once a week, after a 7-day cooldown, so the image takes in Debian's security fixes, with the `build` prefix as for npm. A new Debian release, `14-slim`, is never proposed: moving to one is a pull request of its own, like a runner image bump.

**The BuildKit image the release builds with.** `release-image.yml` builds and pushes the image with a BuildKit container, `moby/buildkit` pinned by the digest of its multi-platform index. Dependabot doesn't read a workflow's command lines, so nothing proposes a new one: it moves by hand, in a pull request of its own like a runner image bump, which `image.yml` builds and smoke-tests on both platforms.

### 13.7 Changes that touch several places

Each list is one change, unless a step says it lands later (§13.7.6, step 3): leave out a step and something breaks later, often far from the edit.

#### 13.7.1 An error or warning code

A code isn't done until a person can read it in their own language (§8.4). Three steps, in the same change:

1. Add an entry to `ErrorCode` or `WarningCode` in `crates/api/src/codes.rs`, beside codes in the same context. Declare the variant and its message arguments together (`&[]` for none); the declaration generates the enum and its `args()`. rustfmt doesn't lay out the entries inside the macro, so a new one follows its neighbors' layout by hand. Mark an argument `optional` when the sender may leave it out. It must be text, and every text of the message, in every locale, reads it only through a select that has a `[none]` arm. Never put a secret in them (I4).
2. Add one line to that enum's list in `crates/l10n/src/code.rs`. The lookup is a `match` without a wildcard, so a variant with no line doesn't compile.
3. Write the message in the matching family file in `crates/l10n/locales/en-US/`, named `error-<code>` or `warning-<code>` after the code's name on the wire (`InvalidJobSpec` is `error-invalid-job-spec`). It reads the variables `args()` lists and no others, with a translator comment above it when it reads any, and may have a `.with-detail` attribute that shows `{ $detail }`, the sender's own text. Voice follows PRODUCT.md: say what happened and what to do next.

`just test` fails for a code with no message, a message with no code, a message that reads a variable its code doesn't declare, and a catalog message that no product code names.

A warning the operation log keeps is a domain `WarningKind` too: its code goes in `WarningKind::code`, its row in the store's `WARNING_KINDS` (`crates/adapters/store/src/codec.rs`, §9) and its literal code in the codec's test match, which doesn't compile until it has one.

#### 13.7.2 A port

A port is four pieces:

1. The trait in `crates/app/src/ports/`, in the ubiquitous language, returning typed errors.
2. The in-memory fake in `crates/app/src/fakes/`, behind the `fakes` feature.
3. The contract suite in `crates/app/src/contract/`, run against the fake from `crates/app/tests/contracts.rs` and against the real adapter from that adapter's tests (`crates/adapters/store/tests/contract.rs` is one).
4. The real adapter in its own crate under `crates/adapters/`, depending on no other adapter, and its wiring in the composition root (`src/main.rs` and its `composition` module).

The tray's ports, `DaemonFeed` and `DataFolderHolder`, land in two steps: the trait, the fake and the contract suite with the use case that calls them (#1352), and each real adapter, its run of the suite and its wiring in `crates/tray` with the slice that builds that adapter (decision 242, "Where the code goes").

A hub port's real adapter, its run of the contract suite and the migration its tables need ship in every build, as the rest of the hub does from the MVP's release (§16, decision 122 as amended). Its wiring in the composition root lands with the first use case that calls it, as `Signing`'s and `Identity`'s do in #567's later slices.

#### 13.7.3 A gated crate

Add it to `mutants_packages` in the Justfile and to the list in §13.1, in the change that creates the crate. For a crate added later, its whole code must be mutated before the change merges: start a manual run of CI on `main` with the crate's name in `packages`, fix the mutants that survive it in a pull request of their own, merged first, until a run is green, and link that run in the pull request (§13.1, [decision 235](decisions/235-pull-request-mutation-shards-sized-by-mutant-count.md)). The pull request's own shards mutate only its diff. Until `1.0.0`, a gated crate that enforces an invariant also joins `mutants_pr_packages` and the design README's §0, so pull requests mutate it ([decision 180](decisions/180-pull-request-ci-until-1-0.md)).

#### 13.7.4 A package's first `wasm_bindgen_test`

Add `wasm-bindgen-test` to the package's dev-dependencies (`wasm-bindgen-test.workspace = true`). `just test-wasm` and `just red-first` both find the package by that dependency, from `cargo metadata` (`scripts/wasm-test-packages.ts`), so there is no list to edit.

#### 13.7.5 A shared UI component

A shared component is four pieces:

1. The component in a file of its own, `crates/web/src/components/<component>.rs`, re-exported from `components.rs`, with any decision it makes in a child module, `components/<component>/rules.rs`, tested on the host.
   - It is built from native elements first (§4.5), takes its tone, size and placement from the shared vocabulary (`crates/web/src/variants.rs`), its sizes drawn at the shared scale's lengths (`--size`).
   - It has its row in §4.5's table naming any tone it leaves out, its default tone where it isn't `Primary`, and any size it draws at other lengths, with the reason.
   - Its accessibility contract is a file of its own, `docs/design/components/accessibility/<component>.md`, named as its `.rs` file and opening with its heading (`# The tooltip`); `just component-index` writes its row in §4.5's index of contracts (`just lint` fails when the index doesn't match the files).
2. Its entry in the gallery, with every state it can show: a demo module of its own named as its `.rs` file, `crates/web/src/gallery/<component>.rs`, declared in `crates/web/src/gallery.rs`, whose page draws the module's demo component in the demo's place. The demo is a `<section>` whose `id` is its anchor, the demo's English heading in lower case with hyphens for spaces, then `-demo` (`text-field-demo`), and whose heading is a `DemoHeading`, so that the address `/_gallery#<id>` puts focus on it. The demo's text goes in `crates/l10n/locales/en-US/ui-gallery.ftl`, and what the component itself says in `ui-components.ftl` (§8.4).
3. A row in each Scenario Outline of `features/ui/components/gallery.feature`: "The address of the "<demo>" demo puts focus on its heading", for its anchor; no axe-core violations in its demo states; and its structure pinned by an ARIA snapshot, whose literal goes in `ui-tests/steps/gallery.ts`.
4. Contract scenarios for its behavior in a feature file of its own, `features/ui/components/<component>.feature`, with steps that find it by role and name and drive it by keyboard alone. Its steps go in a file of their own named as its `.rs` file, `ui-tests/steps/<component>.ts`; what several components' steps share, such as a demo's section, goes in `ui-tests/support/gallery.ts`. Each scenario starts at its own demo, `When I open the "<demo>" demo`, rather than walking from the top of the gallery, so a demo added above it never lengthens its walk. The one exception is a pointer's own behavior, such as a tooltip's hover (1.4.13): its steps move the pointer through `ui-tests/support/pointer.ts`, which the maintainer approved and which never presses.

#### 13.7.6 A workspace crate

A new workspace crate takes these steps, the third once a release holds it:

1. Its path in `members` and `default-members` in the root `Cargo.toml` (`default-members` leaves out `crates/web`, which builds for wasm32).
2. A `[[package]]` entry in `release-plz.toml` whose `git_tag_name` no tag matches, in the change that creates the crate. release-plz reads each package from the tree of its last `vX.Y.Z` tag, so a crate missing there stops the release PR with `cannot find package "<name>" in workspace` (§12.1).
3. Once a release's tag holds the crate, a pull request after it removes that entry: with it, the crate would look unreleased, and its own `feat` commits would bump only the patch version.
4. Its row in the crate graph in `scripts/check-crate-graph.ts` (an adapter takes the adapters' row) and its edges in §3.2, which change together; `just architecture` fails for a workspace crate with no row. If it owns a foreign model, its entry in that file's `OWNERS` too.
5. If its code is gated, §13.7.3.

#### 13.7.7 A store migration

A new migration, `migrations/NNNN_<slug>.sql` (data-model.md, "The operation log"), takes these steps:

1. Its number is the next after the highest on `main` when its branch rebases or merges `main` before it merges, as a decision's is (§16). Branches open at the same time can't see each other's migrations, and two migration files with the same number but different names never conflict in git, so a clash can reach `main` unseen unless the `PINNED` lines happen to conflict. The branch that merges second renumbers: the file (`git mv`; its checksum stays, since its contents don't change), its line in `PINNED` in `crates/adapters/store/tests/migrations_pinned.rs`, the version lists in `crates/adapters/store/tests/durability.rs`, and its name in data-model.md.
2. Its line in `PINNED` in the same change: once merged, a migration is never edited, renamed, removed or folded, and a fix is a new migration (data-model.md, "Merged migrations are append-only", which gives the reason). Renumbering under step 1 is allowed only before it merges.
3. What it adds, in data-model.md.
4. If it rebuilds a table (a new `kind`, `trigger` or `status` widens a `CHECK`), a store test that migrates a log holding rows of that table through it and reads them back unchanged.

#### 13.7.8 A GET+PUT pair

A route that reads a resource and puts it back accepts the read's answer under its `PUT`, with any write-only field such as the current admin password optional when nothing changes, so fields the daemon computes are accepted and ignored, never refused and never stored (§4.2). The pair adds a round-trip contract test in `crates/adapters/http`: `GET`, then `PUT` the answer unchanged, accepted with nothing changed, on a fixture holding every read-only field (#1868). Adding a read-only field to the `GET` answer without handling it on the `PUT` fails that test.

### 13.8 Pull requests and merging

[Pull requests and merging (§13.8)](development/pull-requests.md#138-pull-requests-and-merging) has the full rules.

### 13.9 Dependencies, license and fixtures

What may come into the repository, under which license, and what test data may hold:

- **Dependencies:** ask the maintainer before adding an external dependency (a crates.io crate, an npm package, a GitHub Action). Its license must be compatible with MIT OR Apache-2.0. A new workspace crate is not a dependency in this sense.
- **Versions:** a crate is added or updated at its latest stable release whenever possible: the newest version on crates.io that isn't a pre-release. Anything else (an older version, a pre-release, a git revision) needs a reason, in a comment beside it in `Cargo.toml` and in the pull request. Reasons that hold: an unreleased fix only a git revision has (as `rustic_core` and `rustic_backend` were pinned to one commit until 0.14.0 had `Progress::error`, decision 7); the version another dependency uses, so the build has one copy (`tokio-tungstenite` at the version `axum`'s `ws` uses); a newer release that breaks the build, a test or a supported platform, named with its issue. When the reason goes, the crate moves to the latest release in a commit of its own.
- **License:** MIT OR Apache-2.0 ([LICENSE-MIT](../../LICENSE-MIT), [LICENSE-APACHE](../../LICENSE-APACHE)). Ladderback is inspired by Backrest and never derived from it: Backrest is GPL-3.0, so never copy, port or paraphrase its code ([design](README.md)).
- **Screenshots and fixtures:** use neutral demo data and scratch repositories, never real backups, hostnames or paths. A secret in a test is a canary value, never a real repository password or key.
- **History fixtures:** a scenario, screenshot or demo that needs a repository's history starts from a declaration in `tests/fixtures/history/`: TOML naming the host, then snapshots and series of runs, each with its plan, time, procedural file count and size, and the runs that failed. The builder, `engine::history_fixture` behind the engine's dev-only feature `history-fixture` (which `just architecture` keeps out of every build of the daemon), writes it into a real repository through `rustic_core`, tagged as one agent's backups at the declared times. A failed run leaves its data and no snapshot: a gap in the history, which no operation log records. The engine's example `history-fixture` runs the builder alone. `small.toml` builds in under a second, for `@e2e` and `@ui` scenarios; `rich.toml`, four months of nightly runs of one plan and six of weekly runs of another, is what `just try --demo` serves. Declarations are checked in, never built repositories.

### 13.10 Keeping AGENTS.md useful

`AGENTS.md` is loaded whole into every agent and reviewer before any work, so every line costs tokens on every task.

What only some tasks need goes in the design, behind a one-line pointer that says when to read it (§13.7 to §13.9 are such sections), and a fact stays in one place. Keep the file under 32 KiB, the size past which some agents silently cut project instructions.

`just lint` runs `scripts/check-doc-paths.sh`, which fails when a path the file names doesn't exist or the file is over that size. The rules for what a line must earn, and for adding and removing lines, are at the end of `AGENTS.md`.

### 13.11 Build profiles

Build settings live in the root `Cargo.toml`'s profiles, so a local build, CI and every recipe build the same way. The release builds' `dist` profile is in §16, decision 54.

- **`dev`**, which `cargo build`, `cargo test`, nextest and the development and test recipes use, gives Ladderback's crates line tables only (`debug = "line-tables-only"`) and dependencies no debug info (`[profile.dev.package."*"]`).
  - A backtrace still names the file and line of each Ladderback frame, and a dependency's frames keep their function names; full debug info would only make the target folder bigger and every link slower.
  - Build scripts get none either (`[profile.dev.build-override]`). So debug info never makes a crate built for a build script or proc macro differ from the same crate built for the code, nor change between commands that ask for different sets of units, which would rebuild it.
- **The crates that dominate test time** (scrypt, the ciphers, `zstd-sys`) are built with `opt-level = 3` in `dev` too: every test that opens a repository derives a key and encrypts and compresses every blob.
- **`debugging`** is `dev` with full debug info for Ladderback's crates and every dependency, for a debugger: `cargo build --profile debugging` puts the binary in `target/debugging/`, and `cargo nextest run --cargo-profile debugging` runs tests from it. Its own folder means switching to it and back rebuilds neither.
- **`wasm-release`** is `release` optimized for size (`opt-level = "z"`, fat LTO, one codegen unit), for the web UI's wasm only: `just web-release` passes it to trunk with `--cargo-profile`, so every release build of the UI uses it, and nothing builds the daemon with it. `just web` and `just web-test` keep `release`, whose rebuild after an edit to the UI takes about half as long. Sizes and timings are in §8.1, the reasons in §16, decision 146.
- **CI** sets `CARGO_INCREMENTAL=0`: its builds are cached and thrown away, so rustc's incremental session files would only grow every cache entry. The mutants recipes turn it back on for cargo-mutants' copies of the tree, which no cache saves (§13.1, "Each mutant builds incrementally").
  - **The build dir's layout.** CI also sets `__CARGO_TEMPORARY_BUILD_DIR_NEW_LAYOUT_OPT_OUT=1`, which keeps Cargo 1.100's build dir in the old layout (`target/<profile>/.fingerprint` and `deps`) that the mbx build cache can save. Cargo means to remove the variable, and then the `Build cache` step of `Check (ubuntu-latest)` warns on every push to `main` until the cache is moved to an action that knows the new layout (#598).
  - **The build cache.** The cache's keys, what saves each entry and when it goes, and the 10 GB budget it keeps to are in `ci.yml`'s header comment (#727).
  - **The cache's mode.** The Rust builds' entries are mbx's `target` payload, the warm Cargo target tree. mbx's `objects` payload (compiler outputs under a hash of their own inputs) replaced it in #1078 and went back, as #1076 said to do if it was slower. On `main`'s push runs of `Check (ubuntu-latest)` the job's median went from 9.8 minutes (18 runs, `target`) to 12.4 (4 runs, `objects`), then 15.1 (5 runs). `just lint` took 3.8 to 5.2 minutes against 1.2, before Biome and shellcheck joined it, so the restored outputs weren't serving its clippy and `cargo doc` builds; the restore step's 0.7 minute went away, and `just test` didn't gain. #1076 stays open for another measurement of `objects` that compares the lint builds.
  - **One setup path.** Every job in `ci.yml` that runs Rust, and the red-first check, sets up through `.github/actions/setup-rust`: the pinned toolchain, the build cache (whose steps may fail, so an outage only makes the build slower) and the tools the job names. Both UI jobs install npm's packages through `.github/actions/npm-ci` and restore trunk's tools the same way, and only a push to `main` saves a cache. A change to the setup is made once there (#996).
  - **The red-first job** also sets `CARGO_PROFILE_DEV_DEBUG=line-tables-only`: it builds the pull request's first commit and its merge base, whose `Cargo.toml` can predate these profiles and would otherwise build everything with full debug info. On a tree that has them, the variable changes nothing.

### 13.12 The Rust toolchain

`rust-toolchain.toml` pins an exact Rust version, with rustfmt, Clippy and the `wasm32-unknown-unknown` target (§16, decision 78). rustup installs it on the first build in the checkout, and every CI job, the release builds and the release workflow use the version that file names, so a contributor's build, CI and a release use the same compiler. The workspace's `rust-version`, the MSRV, is the same version, so every CI run proves the floor.

**Bumping it.** A new Rust stable release, a point release included, is adopted by its own pull request, titled `chore: update the Rust toolchain to 1.x.y`, within about two weeks of the release.

- **The bump commit.** One commit changes the `channel` line in `rust-toolchain.toml` and `rust-version` in the root `Cargo.toml` to the new version, and nothing else.
- **Fixes.** Each fix the new compiler needs (a test that depends on the standard library's output, a new Clippy lint or one the raised MSRV switches on, a change in rustfmt's output) is a commit of its own that says why.
- **What it fixes.** That pull request's CI shows what the release breaks, and only it has to fix it: new Clippy lints arrive through it, never through a pull request about something else.
- **A fix a user would notice** is the exception, because the pull request is squash-merged under its `chore:` title and the changelog leaves `chore:` out. When the fix builds with both compilers, it lands first, in a `fix:` pull request of its own with its failing test (§13.1), as #407 did for 1.100.0; when it needs the new one, the bump pull request takes the `fix:` title.
- **No `cargo update`.** The bump doesn't run `cargo update`: refreshing the dependencies is a change of its own.
- **What follows stable.** Only the tools installed with `cargo +stable install` (trunk and just, in the [install guide](../guide/other-ways-to-install.md#by-hand)) follow stable.

### 13.13 Formatting

rustfmt formats the Rust code and leaves a macro's body alone, so [leptosfmt](https://github.com/bram209/leptosfmt) formats the inside of every `view!` block in `crates/web` (§16, decision 84).

`just fmt` runs leptosfmt, then `cargo fmt`, then Biome on the TypeScript tooling: rustfmt settles the code around a view leptosfmt has laid out, and the two then agree. `just fmt-check`, and so `just verify` and CI, checks both Rust formatters; the TypeScript format is checked by `just lint` (`biome ci`). `leptosfmt.toml` holds rustfmt's settings (width 100, four spaces); the workspace has no `rustfmt.toml`, so rustfmt runs with its edition 2024 defaults, and a change to one file is made to the other.

- **One version.** The Justfile's `leptosfmt_version` pins the release. `just setup` installs it with cargo-binstall, CI's `Check` job installs the same on Linux through install-action, and `just fmt` and `just fmt-check` stop when another version is installed, since each release lays out views differently. A bump is its own pull request, whose reformat is a commit of its own.
- **Comments go between nodes.** leptosfmt formats the Rust code inside a view (an attribute's closure such as `on:click=move |_| { … }`, a `{…}` child) with a fork of prettyplease, which keeps no non-doc comments: a comment there is dropped or moved to another statement.
  - A comment between a view's nodes is kept where it is, except one just after a one-line text or `{…}` child: one run joins it to that child's line and the next puts it above the child, on the wrong node.
  - So a comment about a handler, or a block, goes directly above the element or block it explains, at node level, and above the parent element when it would follow such a child.
  - `scripts/leptosfmt-comments.ts` runs before `just fmt` writes anything, and in `just fmt-check`: it fails on any file in which a leptosfmt run would leave fewer `//` than there are, or whose layout a second run changes.
- **What it changes.** Besides whitespace and line breaks, leptosfmt puts braces around a closure or match-arm body it breaks over several lines, with the commas that go with them, and a trailing comma after the last argument of a call it splits. String literals, attributes and their order are left as they are.

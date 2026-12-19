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
2. **Mutation testing.** CI writes the pull request's diff against the base to a file and runs `cargo mutants --in-diff <file>` on the gated crates; until `1.0.0`, on the invariant crates among them alone (below). A mutant that survives in changed code means behavior no test asserts, and blocks the merge.
   - **Found before CI where it can be.** A survivor is most often a branch the scenarios don't tell apart: a guard that could be `true`, a match arm that could go, a comparison that could flip. On 2026-11-27, three pull requests were reported done with every local check green, then failed this check for exactly those, each costing about an hour of CI and another agent's run. Running every changed mutant locally is no answer: a large feature has hundreds, about an hour of a shared machine. So two steps move the finding earlier (AGENTS.md): the adversarial review lists every new branch, guard, match arm and comparison in the gated crates with the test that fails without it, and the pull request opens as a draft once `just quick-ci` passes, so this check runs alongside the rest of the local lane. CI's run stays the gate.
   - **The gated crates.** The Justfile's `mutants_packages` lists them:
     - `domain`;
     - `app`;
     - `api` (the wire contract, including each code's arguments);
     - `l10n` (the code-to-message mapping and the formatters);
     - `web` (the announcer's timing and the page titles; its DOM glue runs only in a browser and is excluded, covered by the `@ui` scenarios);
     - `adapters/config`;
     - `adapters/hooks`;
     - `adapters/interop`;
     - `adapters/secrets` (where I4 is kept, so a surviving mutant there is a security gap);
     - `adapters/notify` (what a notification sends, and that nothing it reports holds a secret, I4);
     - `adapters/mcp` (what each MCP tool answers, and the protocol around it);
     - `adapters/releases` (what the release check sends, and how it reads an answer it can't trust, §10.7);
     - `adapters/signing` (Ed25519 for the hub and its agents: what it signs and what it accepts, §16, decision 120);
     - `adapters/tls` (the hub's built-in TLS and the agent's pinned client: which certificate an agent accepts, and the session's binding, §16, decision 120);
     - `spawn-gate` (one child starts at a time, decision 58);
     - `lifeline` (a guard stops a child's group once its starter is gone, decision 221).
   - **A crate that joins the gate is tested whole once, before it joins.** A crate whose code merged before it joined has no diff to mutate (as `hooks` had), and a whole crate can hold far more mutants than a pull request's shards take (`store` about 880, `engine` about 1,500). So the pull request that adds it to `mutants_packages` mutates only its own diff, and the crate is mutated whole by a manual run of CI on `main` given its name in `packages` (Actions, "Run workflow"; several are separated by spaces).
     - **The joining run.** That run's full run mutates those crates alone (`just mutants-joining`), `Mutation testing (joining, shard k of 64)`, after `Check the crates to mutate whole` accepts the names: workspace packages only, on `main` only. The run tests `main`'s code, so its surviving mutants are fixed in pull requests merged before the next run, and the joining pull request links the green one. Such a run files no report and never gives the daily run's base ([decision 235](decisions/235-pull-request-mutation-shards-sized-by-mutant-count.md)).
   - **Exceptions** are marked `#[mutants::skip]` (from the `mutants` crate) or listed in `.cargo/mutants.toml` `exclude_re` or `exclude_globs`, each with a reason. Three kinds may be excluded: an equivalent mutant, code that never runs on the host, and a mutant that makes synchronous code loop forever (cargo-mutants reports a timeout: a test reaches the code and doesn't pass), which is excluded alone, by an `exclude_re` entry that names that one mutant, never by skipping its whole function, with its reason beside it and named in the pull request.
     - **Named by function, not line.** cargo-mutants matches `exclude_re` against the name `--list` prints, line and column included. An entry that names one mutant leaves the line open: its file, mutation and function (`file\.rs:\d+:\d+: replace > with >= in f$`), so an edit above it doesn't move it (#2036). Where one function holds identical mutations and only one is excluded, a column picks it (`:\d+:65:`). `just lint` holds a change until each entry is updated or removed (`scripts/check-mutants-exclusions.ts`). It fails when an entry that names one mutant matches none (its function or file was renamed, or its code is gone) or more than one (a new mutant like it, not yet judged), a family entry (a trait's impls, `file\.rs.*: …`) matches none, an `exclude_globs` entry matches no source file, or an entry names a line.
   - **A time limit on each unit test of `app` with a fake clock.** cargo-mutants runs the tests with `cargo test`, which puts no limit on one test, so a mutant that makes a test wait forever, or a loop in it turn without waiting, held the whole test binary until the mutant's timeout, and a timeout failed the run (#2044). In `app`'s own unit tests, making a `FakeClock` begins a limit of 5 s on its test (`testkit::test_limit`), which ends as the clock is dropped. Once a limit runs out, a thread of the test binary's own names the test and the line that made the clock, and exits with status 1, so the mutant is caught in seconds. A `tokio::time::timeout` can't do this: a loop that never waits never gives its timer a turn. A mutant such a test reaches is therefore not excluded as a loop.
     - **Turning it off.** A test stopped at a debugger's breakpoint goes on counting its time, so `LADDERBACK_TEST_LIMIT=off` turns the limit off for a run.
     - **Known limits.** The limit starts as the clock is made, before a test's own bound on a wait starts, so it usually fires before a 5 s bound in the test does, and names the clock's line rather than the wait that hung. Under `cargo test` the exit ends the whole binary before libtest prints its failures, so another test's failure message from the same run can be lost; under nextest each test is its own process and keeps its own.
   - **Shards sized to the change, two mutants at a time.** The pull request's mutants are split round-robin over one to four jobs, `Mutation testing (shard k of n)`, each running `just mutants` with `--jobs 2 --shard k/n` on its four-core runner within a 60-minute limit; one runner outran that limit on a large change (#443, 371 mutants), and so did one shard of 158 (#2444), which tested 54. Each prints every outcome as it comes (`--caught --unviable`) and uploads its `mutants.out` on a failure or a timeout.
   - **Each mutant builds incrementally.** A mutant's time is nearly all its build, and a mutant changes one function, so the mutants recipes run cargo-mutants with rustc's incremental mode on (`CARGO_INCREMENTAL=1` in the Justfile's `mutants_env`). CI turns it off for its cached builds (§13.11), which cargo-mutants' copies of the tree aren't. On a Mac (`cargo test --no-run --package app --profile mutants` after a one-function edit, median of 3), `app` rebuilt in 7.7 s incrementally and in 37.9 s without it. On CI an `app` mutant took 105 to 147 s to build without it and 3 to 6 s to test (#2444's run 50193139876); what it takes with it, and the shards' size after that, are #2476.
   - **And without mbx.** Where a developer's cargo runs through mbx (`mbx setup`), mbx turns incremental mode off and gives the `acceptance` runner (`harness = false`) no state of its own, so it rebuilt in 30 s of a 33 s rebuild of `app`; `mutants_env` sets `MBX_DISABLE=1`, which does nothing where mbx isn't set up, CI included (jdx/mr-boxington#1225; dropping it is #2475). Without mbx each `--jobs` copy builds every dependency cold, about 50 s on a Mac, once a run, and with no shared store or scheduling beside the other agents' builds: a short run may take longer than through mbx.
   - **A build that failed for the runner's sake fails the shard.** cargo-mutants counts every mutant whose build failed as unviable, which passes, and one whose cargo a signal killed it only warns of, so a full disk, a process killed for memory, or a compiler or linker crash (incremental mode has crashes of its own) would pass mutants never tested. After the mutants step each shard runs `scripts/check-mutant-builds.sh`, which fails closed: an unviable mutant passes only when its output shows the compiler refusing the source and nothing that says the runner ended the build, and any other outcome, or outcomes it can't read, fails the shard, naming each mutant.
     - **Then.** A scheduled shard it fails didn't test every mutant (decision 208): a daily shard's range is tested again by the next daily run, a full shard's unchanged code by the next Saturday's. A mutant that crashes the compiler on every build fails on every run; that is a compiler bug, to report upstream and bring to the maintainer, since no exclusion covers it.
     - **Known limit.** A mutant that built isn't read, since its tests may print anything: a test the runner ended counts as caught.
   - **How many shards.** A runner's wait to start a job is often longer than testing a small change's mutants takes, so the shards are few. `Mutation testing (plan)` counts the mutants the shards will test: `just mutants --list` over the same base and `--file`s, which reads the source and builds nothing, then `scripts/plan-mutant-shards.sh`, one shard per 50 mutants, rounded up, at least one ([decision 235](decisions/235-pull-request-mutation-shards-sized-by-mutant-count.md)). The count is exact: what cargo-mutants skips is left out, and a change to the gate or its exclusions is counted as it mutates. A change of more than 200 mutants, more than four shards, fails the plan with an error that names its count, says to split the pull request, and lists the mutants of each file and the `just mutants` command that lists them; no shard runs, and the required check fails.
     - **Its own limits.** A list whose lines are none of them mutants in the format the pinned cargo-mutants prints fails the plan too, rather than plan one shard. The plan is a job of its own, with the toolchain and cargo-mutants to install: its time on a runner isn't measured yet, and a change with no mutant runs it, then one shard that tests nothing.
   - **Where 50 comes from.** Since #2474's incremental builds, #2444's three shards (2026-12-18) each built and tested their baseline in about three minutes, then tested 19 or 20 mutants (three quarters `app`, the rest `domain`) in 5½ to 8½ minutes, two at a time: 17 to 25 seconds of a shard's time each. 50 at 25 seconds take about 21 of a shard's 60 minutes after the baseline. `app` is the slowest gated crate to build: the full run before #2474 built its mutants in 117 seconds each, `web`'s in 68, `mcp`'s in 35, `config`'s in 24 and `domain`'s in 20; `web` isn't measured since #2474. The size is measured again when `engine` or `store` joins the gate. A change of more than 200 mutants is a large one to review in one piece too.
   - **At most four, at once.** Four shards of 50 is the same 200 mutants, and four is also how many of a pull request's shards start at a time (`max-parallel`), so every shard runs in one wave. Decision 208 leaves 12 of GitHub Free's 20 runners to pull requests and `main` while the full run holds 8: those 12 hold three large pull requests' shards at once ([decision 235](decisions/235-pull-request-mutation-shards-sized-by-mutant-count.md)).
   - **The required check.** The check the ruleset requires, `Mutation testing (changed code)`, is a job in `ci.yml` that passes only when `Changed paths`, `Mutation testing (plan)` and every shard passed, whether there is one or four; the plan and shards run in the called workflow `mutants.yml`, so it also requires the plan's shard count and a shard's word that it ran, since a skipped plan or shard leaves the called workflow passing. A failed `Changed paths` or plan runs no shard and fails it.
   - **When a pull request skips them.** A docs-only pull request (the user guide included, §13.8) and one labeled `no-behavior-change` skip the shards and the required check, which reports as skipped; GitHub counts that as passing ([decision 171](decisions/171-guide-only-and-no-behavior-change-lanes.md)). The label is for a change that can't change behavior, a rename or a spelling change, whose mutants would otherwise run for hours on lines the daily run tests anyway; every test still runs. `Changed paths` reads the labels from the pull request when it runs. Beside `behaviour` the label is a contradiction: `Changed paths` fails with a message that says so, which fails the required check until one label goes and CI runs again.
   - **Only the invariant crates until 1.0.** A pull request's shards mutate changed code alone in the gated crates that enforce an invariant in the design README's §0, the Justfile's `mutants_pr_packages` (`domain`, `app`, `secrets`, `hooks`, `config-adapter`, `interop`, `spawn-gate`, `lifeline`, `web`; §0's "Enforced by" column names them), passed to cargo-mutants as `--file`, and a pull request that changes none of their source skips the shards and the required check, as above. A change to CI itself (a workflow, an action, the `Justfile`, `scripts/changed-paths.sh`, a script with no row in its table) or to `scripts/plan-mutant-shards.sh` mutates every gated crate's changed code ([decision 232](decisions/232-a-script-change-runs-only-the-lanes-it-feeds.md)). The daily run below mutates every gated crate's changed code, and finds a survivor elsewhere the day after the merge, when the run before it completed ([decision 180](decisions/180-pull-request-ci-until-1-0.md)).
   - **When the scheduled runs happen.** A pull request's mutation gate comes first, then `main`'s CI, then the scheduled runs, a safety net; GitHub has no job priorities, so the runs are capped and scheduled to leave runners to the first two ([decision 208](decisions/208-when-mutation-testing-runs.md)). The full run happens on Saturdays at 03:17 UTC, and by hand on `main` (`workflow_dispatch`; a manual run of another branch skips it); the daily run on the other days at 03:17 UTC. Scheduled runs share a concurrency group that never cancels a run in progress, so a run that starts late waits for the one before it rather than overlapping it. A failed shard of either, or a failed plan, makes `mutants-report` open an issue titled "Scheduled mutation run failed", or comment on the open one.
   - **The weekly full run.** Every mutant, round-robin over 64 shards, `Mutation testing (full, shard k of 64)`, at most 8 at once, about eleven and a half hours, each with `--jobs 2` on its own runner: on one runner the 8,551 mutants of 2026-11-21 outran its 180 minutes every night, and over 32 shards a 32nd of the 12,062 of 2026-12-04, about 377, took a median of 140 minutes and seven shards outran the step's limit. Over 48 shards, about 283 each took a median of 130 minutes on 2026-12-12 and eight shards outran the limit (#2257); a 64th, about 212, takes about 100. The step's limit (165 minutes) is under the job's, so a shard that runs out of time fails rather than ends as canceled, and is reported. As the mutants grow, add shards rather than raise the limit, which would only hide the growth.
   - **The daily run.** `Plan the daily mutation run` finds the commit of `main`'s last completed full or daily run (`scripts/last-completed-mutation-run.sh`, with the run's read-only token): one whose every shard tested all its mutants, passing or failing only on what it found, which the step `Tested every mutant, some not caught` records. The shards, `Mutation testing (daily, shard k of n)`, run `just mutants-since` on every gated crate's code changed since, sized by `scripts/estimate-mutant-shards.sh`, one shard per 590 changed lines (below), with the full run's limits. A range that needs more than eight shards fails the plan, naming it, and waits for Saturday's full run. A shard that ran out of time holds its run back. When `main` is still at that commit, the run passes. With no completed run among the newest 30, it mutates `HEAD~1` alone; the plan warns of both on the run's summary ([decision 208](decisions/208-when-mutation-testing-runs.md)).
   - **Where the daily run's 590 lines come from.** Of 460 merged pull requests (those with fewer than 1,000 mutants), 186 changed gated source. Their mutants per changed line had a median of 0.05 and a 90th percentile of 0.12, and 97 in 100 were at most 0.17: a shard of 100 mutants is 590 lines. The estimate leaves out what cargo-mutants skips (test modules, the `exclude_globs` of `.cargo/mutants.toml`), and gives the most shards to a change of `mutants_packages`, of the mutants recipes, or one that removes or edits a line of `.cargo/mutants.toml`. Recompute the ratio when the gate or its exclusions change a lot.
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
   - **In CI.** CI runs `just test` with `NEXTEST_PROFILE=ci`, so skips show in its log.
   - **`testkit`** is a dev-dependency only (`just architecture` checks it).
4. **Parallel agents.** Each agent works in its own git worktree under `.worktrees/<slug>`, which git, cargo-mutants and Docker builds ignore, with its own `CARGO_TARGET_DIR`, its own ports (never `just serve`'s 9898) and its own scratch folder.
   - **Shared paths.** It never runs `rm -rf` on a shared path, deletes its target directory when done, and keeps every `Cargo.toml` valid at all times: one broken manifest breaks every build in the workspace.
   - **Creating one.** `git worktree add --no-track -b <branch> .worktrees/<slug> origin/main` from the main checkout: `--no-track`, so a `git pull` in it can't try to merge `main` into the branch. The agent edits and runs commands only there. When a tool resolves relative paths against the main checkout, it passes absolute paths or the `.worktrees/<slug>/` prefix; a container that runs tests mounts the worktree, not the main checkout, which holds every other worktree.
   - **No `git stash`.** One stash serves every worktree, so a `pop` can take another agent's entry. For a clean tree, commit to the branch (a `wip:` commit, reset later) or check out a detached copy with `git worktree add --detach`.
   - **Nested agents.** An agent may delegate to agents of its own, ones that edit code too. A nested agent starts without these rules, and one once edited the main checkout, so each task it is given names the worktree, branch and `CARGO_TARGET_DIR` it works in (its own, as above), the files it owns, and these rules (`AGENTS.md`). Agents that edit never share a worktree. The starter integrates their work, runs the checks that prove it (a subagent's report is a claim, not evidence), and gets the change its one adversarial review. Nested agents count toward item 5's limits.
   - **rustic's cache.** The `rustic` CLI run by hand (a fixture repository, a measurement) gets `--no-cache` or a `--cache-dir` inside the scratch folder: otherwise it writes to the developer's real cache folder, which `just try` and the tests keep out of (§16, decision 59).
   - **cargo-mutants.** The mutants recipes unset `CARGO_TARGET_DIR` and `CARGO_BUILD_TARGET_DIR` for cargo-mutants (the Justfile's `mutants_env`, which also sets what §13.1 says builds each mutant incrementally), so each of its jobs builds in its own copy of the tree. The config-file keys `build.target-dir` and `build.build-dir` are out of scope, because the repo sets neither.
   - **Why mutants need their own folder.** Cargo judges a crate up to date by file times and by paths relative to the workspace, not by where the copy is. In one shared target directory, a job can find the crate another job just built up to date and test that job's mutant instead of its own, so a mutant is counted caught, missed or timed out wrongly. Even with one job, the last mutant's build stays in that folder, and the worktree's next `cargo test` finds it up to date and tests the mutant.
   - **The daemons the tests start.** The same goes for them: a test that starts `ladderback serve` gives it a data and a config folder of its own with `testkit::daemon::isolate` (`LADDERBACK_DATA_DIR`, `LADDERBACK_CONFIG_DIR`), never the platform's, which a developer's own daemon uses. A shared operation log means racing migrations, `NewerSchema` on a branch older than the real database, and test writes in the real log.
   - **A scratch home for every test binary.** `just test`, `just test-release`, `just test-acceptance` and `just test-e2e` run through `scripts/with-test-home.sh`, which has Cargo and nextest start every test binary (the cucumber runners and the doc tests too) through a target runner, `scripts/test-home-runner.sh`. The runner points `HOME` and the XDG data, config, cache and state folders into one scratch home and removes the `LADDERBACK_*_DIR` overrides.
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

### 13.8 Pull requests and merging

`AGENTS.md` carries the short form of the rules every pull request follows. This section is the full text for a pull request's scope, stacking, titles, hotfixes, break-glass, the required check names, the rerun of jobs GitHub never started, what a docs-only or guide-only pull request runs, what a pull request runs until `1.0.0`, the `Check` jobs' test step limit, CI's pinned Node and runner images, the `release` label, the jobs on the real service managers, the docs site's workflow, the Firefox and WebKit journeys, and screenshots in pull requests.

**One behavior per pull request.** A pull request carries one behavior: what a person can now do, or what no longer goes wrong, said in one sentence, its title. Big pull requests get weaker reviews, since a reviewer, human or model, runs out of attention before it runs out of diff; they cost an agent its budget partway; and they hold the merge train longer (2026-12-06: #2034 grew an `unsafe` signal read it later dropped, #2046's first slice split in two after two agents ran out, and #2064's 24 files took a reviewer three runs to report).

- **A title with "and" is two pull requests**, unless the two can't be told apart by a person: a refusal and the message that names it are one behavior.
- **What the behavior needs comes first, on its own.** A refactor, a rename or a dependency bump it needs is its own pull request before it, as it is its own commit (AGENTS.md, "Commits").
- **The size signal.** About 600 changed lines of production code, not counting tests, scenarios, docs, catalogs and fixtures, calls for a split check before the pull request opens. Over it, the body says why the change can't be split; under it, nothing is said. `just pr-size [base]` gives the count.
- **Each slice is safe to ship alone.** `main` stays releasable after each merge: nothing half-wired that a person can reach, no code waiting for a later slice to be used. A slice may leave a known limit that names the issue taking it.
- **Scope found mid-work becomes an issue.** A related gap found while building is filed, not added, unless the pull request's own tests need it.
- **Slices are planned before code.** A feature too big for one pull request is sliced in its plan, along a stable seam (machine and hub, store and use case, domain and UI), each slice with its title, and the maintainer agrees the slices before the first is built.

**Stacking.** A pull request may stack on another that is still open when it builds on that work (a component that needs another component, the next slice of a feature) and waiting for the merge would hold it up. Pieces that can land independently still go off `main` separately.

Keep the chain short: at most three pull requests, and two where possible. Every merge underneath means a rebase above, and a squash merge rewrites the base's commits, so a long chain turns each merge into rebases of everything above it. Don't start another layer on a chain that is already three deep: wait for the bottom one to merge.

- **Naming:** say "stacked on #N" in the first line of the description of each pull request above the bottom one, never in its title: the title becomes the squash commit's subject and the changelog line, and `just check-pr-title` refuses it there (#2123 and #2124 reached `main` with it). When its base merges and it targets `main`, take the line out of the description.
- **Bases:** open each layer against the branch below it (GitHub's stacked pull requests, `gh stack`, or a plain base branch), so its diff shows only its own commits.
- **Checks:** each layer passes every check on its own. A layer that changes behavior starts with its own failing `test:` commit (`just red-first <branch below>`).
- **Merging:** bottom-up. GitHub refuses auto-merge and the usual merge for every pull request in a stack, the bottom one included, so each merges through `gh api -X PUT repos/<owner>/<repo>/pulls/<n>/merge-async` with its head commit pinned (`-f sha=…`), once its required checks pass on that head; merging one also merges every open pull request below it whose checks pass, so merge the bottom first to land a stack slice by slice. After a squash merge below, rebase the next layer onto `main` with `git rebase --onto origin/main <old base branch>`, which drops the base's original commits, then retarget it to `main`.

**Title and squash commit.** The squash commit's subject is the pull request title, and the changelog is built from it, so the title is a Conventional Commit written for users: a type release-plz knows, no trailing full stop and no `(#N)`. Mark a change that breaks the public contract in §12.1 with `!` (`feat!: …`) and say in the body how to upgrade. `just check-pr-title "<title>"` runs CI's check.

**Hotfixes go through pull requests too.** Nobody pushes to `main` directly; the ruleset allows no direct push. A bad merge is first undone with a revert pull request, then fixed properly. A hotfix is an ordinary pull request with every required check. Its `hotfix` label puts it at the front of the merge train, and other trains wait until it has merged; what counts as one, and where it's released from, is [decision 229](decisions/229-hotfixes-ship-the-same-day-from-the-last-tag-when-main-isnt-soaked.md).

**Up to date only where it matters.** The ruleset requires a pull request's required checks to have passed on its head, but no longer requires its branch to contain `main` (maintainer, 2026-11-18): a run waited longer for runners than it ran, and updating every branch after each merge ran CI again for nothing. Two pull requests that each pass alone can still break `main` together, as #905 with #909 and #914 with #922 did, and both pairs changed a file in common. So before merging a branch behind `main`, compare the files it changes with those `main` has changed since their merge base. When they share one, or the comparison fails, update the branch (`gh pr update-branch <n>` or a rebase) and let its checks run again; when they share none, merge it as it stands. `main`'s own run after each merge is the safety net.

A branch that adds a file under `docs/design/decisions/` counts as sharing a file with `main` whenever `main` has added one there since their merge base, though the two paths differ: two decisions can take one number (rule 8 of §13.5), and only a tree that holds both shows the clash to `just lint` ([decision 162](decisions/162-the-decision-files-are-the-index.md)). Update it and let its checks run again.

**Break-glass.** Only the maintainer may merge a pull request whose required checks fail, through the ruleset's pull-request-only bypass, and only when a check can't pass for a reason outside the change: a GitHub Actions outage, a broken action or toolchain release, or a yanked crate. Each use gets an issue that says why, and fixing that check comes next. Agents never use the bypass.

**CodeRabbit.** Until 2026-12-03, a trial: the maintainer asks CodeRabbit to review a pull request that touches an invariant, security-sensitive code or concurrency and maintenance logic (`@coderabbitai review`), as a second reviewer beside the independent review AGENTS.md asks for. Its review is advisory: its `CodeRabbit` check is not required, it writes no commits, and each finding is checked at the head like any other reviewer's. `.coderabbit.yaml` holds its settings, and [decision 125](decisions/125-coderabbit-reviews-on-request.md) says why.

**A local CodeRabbit review.** On a branch that touches an invariant, security-sensitive code or the web UI, the maintainer runs CodeRabbit's CLI review, before the adversarial review and before the pull request is marked ready, beside that review, never in its place. When the maintainer has asked CodeRabbit to review a pull request, the agent reads its findings with the CLI. [Decision 190](decisions/190-a-local-coderabbit-review-beside-the-adversarial-review.md) gives the commands, the budget and how findings are answered.

**A second adversarial review.** On a branch that touches an invariant, security-sensitive code or concurrency and maintenance logic, the maintainer has a model of a different family from the change's author review the diff beside the first adversarial review, read-only and on a budget of tool calls. Its findings are checked like any reviewer's, and its verdict never decides a merge alone ([decision 211](decisions/211-a-second-adversarial-review-from-another-model-family.md)).

**Contributors and review tools.** The first adversarial review AGENTS.md asks for and both reviews above are welcome from a contributor and asked for politely, never required: a pull request without them is reviewed and merged on the same terms, and the maintainer runs what's missing before merging (decision 211).

**Required check names.** The "Protect main" ruleset requires checks by job name:

- `Check (ubuntu-latest)`
- `Check (macos-latest)`
- `UI journeys (Chromium, axe-core, keyboard)`
- `Release-build tests (no default features)`
- `Mutation testing (changed code)`
- `Red-first check`
- `Pull request title`

Renaming one of those jobs blocks every merge, so don't, unless the maintainer updates the ruleset at the same time.

The mutation plans, shards and reports live in `.github/workflows/mutants.yml`, called by `ci.yml`. Their names in a run begin `Mutation jobs /`; the required `Mutation testing (changed code)` gate stays in `ci.yml` so its required name is unchanged.

**Jobs GitHub never started are rerun.** GitHub sometimes cancels a queued job it found no runner for, 15 to 25 minutes after creating it: the job has no runner name, no steps, and the annotation "The job was not acquired by Runner". When a CI run from this repository (`main`, scheduled or manual, or a same-repository pull request) fails that way, `.github/workflows/rerun-never-started.yml` reruns its failed jobs, as `gh run rerun --failed` would, up to three times, or once if GitHub doesn't start the workflow again for a rerun it made.

The workflow leaves a run alone, saying why in its log, when a newer push canceled the run, a newer run of the branch exists, another job failed for real (a required aggregate only when none of its own shards was dropped, nor, for the mutation check, its plan), or the run reached attempt 4 ([decision 216](decisions/216-rerun-jobs-github-never-started.md); `scripts/rerun-never-started.ts` decides). The workflow runs from `main`'s copy, so a change to it takes effect once merged. Its job is not a check on any pull request.

**Docs-only and guide-only pull requests.** ci.yml's `Changed paths` job sorts a pull request's paths (`scripts/changed-paths.sh`, tested by `node --test` in `just lint`), and the jobs skip what the paths can't reach. Every required check still reports: a job its own `if` skips counts as passing, and `Check`, a matrix, keeps both legs and skips their steps instead.

- **Docs-only.** Every path is under `docs/`, a license, an issue template or a Markdown file outside `crates/`. `Check (ubuntu-latest)` runs the docs checks (the doc paths, paragraph length, American spelling, the decision and component indexes) and the docs site's build and link check; every other job skips, the mutation testing too (§13.1).
- **Guide-only.** A docs-only pull request with a path under `docs/guide/`. Two test targets named `guide` read the guide: `crates/adapters/config/tests/guide.rs` tests its `config.toml` and keyring examples, and `crates/adapters/mcp/tests/guide.rs` its list of MCP tools against the server's own list (§4.6). So `Check (ubuntu-latest)` also sets Rust up and runs those test targets alone (`cargo nextest run --workspace --test guide`); the `Docs site` workflow runs its axe-core check, as on any change to the site. Everything else skips as for docs-only ([decision 171](decisions/171-guide-only-and-no-behavior-change-lanes.md)). A guide page the web UI's source or a UI scenario names is code, since a UI journey checks the heading its link leads to, and so are the site's theme scripts, which Biome checks.
- **Anything else is code.** A path the script doesn't know runs the code suites, and the lanes below only when they name it; a failure of the job runs every job and fails the mutation check (§13.1).

**Until 1.0, less on a pull request.** Pushes to `main` and manual runs skip `Changed paths` and run every job; the scheduled runs skip it too but run only their own jobs (the mutation runs and the dependency check, §13.1), never the checks, the suites or the browser journeys. A pull request runs the Firefox and WebKit journeys, the steps of `Check (macos-latest)`, the service managers and the mutation shards only when its paths name what they check (below and §13.1), and every job when it changes CI itself: `.github/workflows/`, `.github/actions/` or the `Justfile`. A script under `scripts/` runs the lanes whose jobs run it, as its row in `scripts/changed-paths.sh`'s table says, and every job when it is that script or has no row; a test fails while a script has no row ([decision 232](decisions/232-a-script-change-runs-only-the-lanes-it-feeds.md)). Every required check still reports ([decision 180](decisions/180-pull-request-ci-until-1-0.md); [#1744](https://github.com/nledford/Ladderback/issues/1744) restores full CI before `1.0.0`).

- **`Check (macos-latest)`.** Its steps run for `crates/adapters/platform/`, `crates/adapters/secrets/`, `crates/adapters/hooks/`, `crates/lifeline/`, the engine's guarded rclone and retention files and their tests, the rclone end-to-end test helper, `src/service.rs`, `src/main.rs`, `src/composition.rs` and `src/composition/`, a `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.config/nextest.toml`, `clippy.toml`, `.cargo/` (but `.cargo/mutants.toml`, which only the Linux mutation shards read), a script the leg runs, in `just test` or before it (decision 232), and a changed Rust file that names an operating system (`target_os` or `macos`, in any case), and whenever the service managers run, since the leg runs launchd's checks (below). Otherwise the leg moves to a Linux runner with every step off and reports as passing in seconds (the `macos` and `service` outputs; `skip` and `os` in the matrix), as decision 124's MVP mode did.
- **What surfaces on `main` only.** Firefox- and WebKit-only breakage from the text, the server or a scenario; macOS-only breakage that no changed file names (a macOS-only caller in an unchanged file, `cfg(unix)` code); and a surviving mutant in a gated crate that enforces no invariant. Decision 180 lists them.

**Labels count as of the latest run.** ci.yml doesn't run on a label change. `Changed paths` reads the pull request's labels when it runs, so adding or removing `no-behavior-change` or `browsers` takes effect at the next push, or at a re-run of the whole latest run (`gh run rerun <run-id>`, not `--failed`, which keeps `Changed paths`' old answer). Every check on a commit then comes from one run and one set of labels. Red-first, whose workflow does run on a label change, is apart (§13.1).

**The required Chromium check is an aggregate.** `UI journeys (Chromium, axe-core, keyboard)` is a job (`ui` in `.github/workflows/ci.yml`) that needs `UI build` (below) and the three Chromium shards, `UI journeys (Chromium 1/3, axe-core, keyboard)` to `UI journeys (Chromium 3/3, axe-core, keyboard)`, and fails unless all succeeded, as `Mutation testing (changed code)` does over its shards. A failed build skips the shards, and the aggregate names the build. The shards' names are not required ones, so none can stand in for it. A job that a matrix expands can't be skipped under its own name, so the aggregate carries the shards' `if` and is skipped with them, which GitHub counts as passing: a docs-only pull request still shows it.

**The UI is built once per run** (#994). `UI build (web UI with the gallery, debug binary)` (`ui-build`) runs `just web-test` and `cargo build` once, and every UI shard of every engine runs `just test-ui-built` on that build, with no Rust toolchain of its own. Each shard built both for itself before: 3.3 to 5 minutes of each of nine shards (2026-11-28). It is not a required check.

- **Never another commit's build.** The version scenarios compare the binary's commit with the checkout's. `scripts/ui-build.sh` packs the build only when the binary's `--version` ends in the checkout's commit, a build of an unchanged tree, and records the commit; a shard downloads the artifact named after the run's commit and unpacks it only when that commit and the binary's `--version` match its own checkout.
- **A warm wasm build.** `.github/actions/web-build-cache` restores trunk's wasm32 release build, the release profile's host build beside it and trunk's tools, keyed on the manifests and `crates/web/`; `UI build` saves them on `main` (ci.yml's header comment counts them), and red-first.yml restores them into the target dir its trees start from.
- **Reruns.** The artifact is kept 3 days. `gh run rerun --failed` within them reruns a shard on the same build; after them the download fails, and a rerun of the whole run builds again.

**The `Check` jobs' test steps.** `just test-build` builds every test binary, then `just test` runs the suites, which compiles only the doc tests (rustdoc builds each as it runs it). Each step has a `timeout-minutes` of its own, set in the job's `env` (`TEST_BUILD_LIMIT_MINUTES`, `TEST_LIMIT_MINUTES`), so a hang fails its step, whose log survives, where GitHub discards the log of a job it cancels at its limit (#638). How the log names a hang is in §13.2.

- **The rule.** A step's limit is about twice its slowest recent time on a normal runner of the slower leg, macOS; Linux shares it. A run on a runner far slower than the rest is left out: a limit sized to fit it would catch a hang later. One step did both until #2383, and a cold build (after a change to a manifest, the lockfile or the toolchain: 4 of 10 macOS runs on `main`) ate the tests' margin. Splitting them takes the compiler's minutes out of the tests' limit; it gives the tests no more time. From mbx 1.10 (#2428) until #2477, builds were cold for a second cause that no manifest change explains: `cache-prune` deleted each Rust build on every second push to `main`, and pull requests started cold after it.
- **28 for the build.** On `main` from 2026-12-13 to 15, macOS built in 7.2 to 10.4 minutes warm and 8.7 to 13.9 cold; Linux in 3.8 to 5.6.
- **30 for the tests.** In the last three runs of 2026-12-15, macOS ran them in 14.0, 15.0 and over 20.0 minutes; Linux in 8.0 to 8.8. The third, run 49640121549, is left out: its runner was the slow one #2383 blames, and the old 30-minute limit of build and tests together cut it off near its end. Over the three days, nextest took 4.9 to 7.2 minutes on macOS, acceptance about 1 and `@e2e` 4.3 to 10.7.
- **The job's 75.** The test build starts about 4.4 minutes into the macOS job (6 on a runner a third slower) and at most 7.6 into the Linux one, so both limits end by minute 66, leaving about 9 minutes for the uploads and the cache's save. The macOS job has 91: launchd's two steps run after the tests there, with limits of 10 and 6 minutes (below; `job-minutes` in the matrix).

**Seeing a step near its limit.** Two checks replace retuning "when the suite grows", which nothing triggered.

- **On each push to `main`.** The `Test step margins` step after the tests warns, naming the leg, the step, its minutes and its limit, when either step took more than 60% of its limit, passed or failed.
- **Weekly.** `step-margins.yml` reads both steps on both legs over the last 7 days of CI runs of pushes to `main`, every attempt of a rerun run included (`scripts/step-margins.ts`). When a step's slowest run took over 60% of its limit, it comments on the open issue labeled `slow-ci-step`, or opens one, with each step's runs, median, slowest run and limit; it skips a comment the same as its last.
- **Why 60%.** The UI shards warn at 75% of their limit, of a shard already close to it. With limits at about twice the slowest normal time, 60% means a step grew by a fifth: the warning comes weeks before a slow runner can cut it off.
- **Then.** Shorten or split the step's work, as #2383 weighs for macOS. A limit changes only by the rule above from a new measurement, never to fit one slow run (AGENTS.md, "Checks and evidence").

**The Wasm, systemd and release-build test steps.** Each has its own limit for the same reason (#2494), about twice the slowest of seven recent `main` push runs on 2026-12-18: Wasm 5 minutes (slowest 2.4), the systemd contract 13 (6.2) and install 3 (1.4), and release-build tests 13 (6.3). Their jobs' limits leave room for setup and, for systemd, both test steps, though unusually slow setup can still exhaust that room. The weekly `step-margins` report tracks only the two `Check` legs.

**The UI jobs' test step.** The `just test-ui-built` step of each Chromium, Firefox and WebKit shard has a `timeout-minutes` of 35, ten below the job's 45: a hang fails the step, and the steps that run after a failure still run, where GitHub cancels a job at its limit and skips them (#1016). The step starts about a minute into the job, after the browsers and the build's download, so 35 leaves about 9 minutes for the steps after it.

- **Why three shards per engine.** Before the split, one step ran all 900 scenarios, with 3 workers on a 4-core runner, and took 16 to 26 minutes in Chromium, 28 to 33 in Firefox and 24 to 35 in WebKit on 2026-11-22; one WebKit run on a slow runner hit the limit. Two shards then took 13 to 22 minutes in Chromium, 18 to 29 in Firefox and 17 to 20 in WebKit on the full pull request runs of #1647 and #1657, and set those runs' 26 to 30 minutes. Each of three shards runs about a third of the work under the same limit ([decision 172](decisions/172-three-ui-shards-per-browser.md)), split by each feature file's measured time since #994 (§13.2).
- **The slow-step warning.** Each shard's step is wrapped to time `just test-ui-built`. If it ends after more than 26 minutes 15 seconds, 75% of its limit, whether it passed or failed, the run shows a `::warning::` annotation with the time it took. A step that reaches 35 minutes is cut off and reports no annotation, as the timeout is the report. A shard that warns is the signal to split further or trim scenarios.

**Pinned Node and runner images.** CI doesn't take whatever `lts/*`, `ubuntu-latest` and `macos-latest` point at on the day it runs.

- **Node.** Node's major version is in `ui-tests/.nvmrc`, which every `setup-node` step reads.
- **Runner images.** Every job names its runner image: `ubuntu-26.04` and `macos-26`, for the Linux release builds `ubuntu-22.04` and `ubuntu-22.04-arm`, chosen for their glibc (§12.1), and for the Docker image's arm64 build `ubuntu-26.04-arm`, where that platform's image is built and tested without emulation.
- **Bumps.** Each is bumped by a pull request of its own, as the Rust toolchain is (decision 78), so what a new Node or image breaks shows up there and is fixed there, not in an unrelated change. Dependabot bumps neither.
- **Check names stay.** The `Check` jobs keep their required names, `Check (ubuntu-latest)` and `Check (macos-latest)`: the matrix gives each leg a `name`, which the ruleset requires, apart from its `os`, the pinned image, so bumping an image renames no check.

**The `release` label and release builds.** The `Release builds` workflow (`.github/workflows/release-builds.yml`, §12.1, §16 decision 54) builds the release archives with cargo-dist, and the Linux `.deb` and `.rpm` packages from their binaries with nfpm (§16 decision 123), and smoke-tests them every night and on demand. The Release workflow calls it for each release, whose Linux archives and packages it publishes (§12.1).

- **On labeled pull requests.** It also runs on each push to a pull request labeled `release`. release-plz puts the label on every release PR (`release-plz.toml`), so a release's binaries are built before it is tagged.
- **Where the label belongs.** On any pull request that could break a release build but not a development one: a dependency with C code or a system library, the release profile, `release_flags` or `dist-workspace.toml`, the embedded web UI's build, or the workflow itself.
- **Not required.** It is not a required check, and its job names (`Release archive (<target>)`, `Report a failed nightly release build`) match none of the required ones above; a job added to it keeps to that.
- **Nightly failures.** A failed nightly run opens an issue titled "Nightly release build failed", or comments on the open one.

**The real service managers.** `install-service` runs against the real managers on pull requests whose paths can change what it does (below), on pushes to `main` and on manual runs: against launchd as the last steps of `Check (macos-latest)`, after `just test` and on its build, and against systemd in the `Service managers (systemd)` job (`.github/workflows/ci.yml`).

- **When a pull request runs them.** Until `1.0.0`, the `changes` job's `service` output is true for `crates/adapters/platform/`, `scripts/service-contract.sh` and `src/service.rs`, and for a change to CI itself; every other path leaves it false (decisions 180 and 232). Before, `src/main.rs`, the manifests, the lockfile and any path the script didn't know ran them too. A failure of the job leaves the output empty, so they run. This saves a macOS runner on a pull request that can't reach them (#995).
- **One macOS runner.** launchd had a job of its own, `Service managers (launchd)`, until [decision 236](decisions/236-launchd-runs-in-the-macos-check.md). It compiled the workspace's tests again on a second macOS runner per push, and GitHub never gave 38 of its jobs a runner in two weeks of December 2026. In the macOS leg its steps reuse the test build, and run only after passing tests: a failed test step already fails the check.
- **Why.** The tests use stand-ins for `launchctl` and `systemctl` (decision 64), which take the commands at their word, so #542's race (`bootout` returns before the program has ended) showed only on a real Mac.
- **`contract`.** Each OS runs `scripts/service-contract.sh` twice. `contract` runs the adapter's contract against the real manager (`the_real_manager_meets_the_contract`, with `LADDERBACK_TEST_REAL_SERVICE_MANAGER=1`), on a service of a name of its own.
- **`install`.** `install` runs the real binary: `install-service`, which says how to linger only when the real `loginctl` doesn't say the user lingers (#546), the daemon answering on `127.0.0.1:9898`, `install-service` again over the running daemon, which must have ended by the time it returns while a new one answers, then `remove-service`, after which nothing of it runs.
- **The session.** On macOS the runner user's GUI session serves the agent; on Linux the job turns on lingering for the runner user (`loginctl enable-linger`), which starts its systemd user manager.
- **Their limits.** In the launchd job, `contract` took 3.2 to 17.6 minutes, nearly all of it compiling, and `install` 1.1 to 2.9 (239 passing runs, 2026-12-02 to 16). In the macOS leg neither compiles, so `contract` has 10 minutes and `install` 6.
- **No skips.** Both steps fail, never skip, when no manager answers: a skip would hide what they exist to catch.
- **`install` needs a throwaway machine.** `install` installs the real service under its real name, and the daemon keeps its data in the user's real folders. So it also needs `LADDERBACK_TEST_INSTALL_SERVICE=1`, which says the machine is a throwaway one such as a CI runner, and it refuses to start where a Ladderback service is installed or anything listens on its port; `contract` may run anywhere.
- **Required on macOS alone.** launchd's steps are part of `Check (macos-latest)`, a required check, so a launchd failure blocks the merge. `Service managers (systemd)` is not a required check; the maintainer may add it to the ruleset once it has a clean record.

**The docs site.** The `Docs site` workflow (`.github/workflows/docs-site.yml`) builds the user docs site and publishes it to GitHub Pages at `https://nledford.github.io/Ladderback/` (§16, decision 128).

- **When it runs.** On every manual run, and on a pull request or a push to `main` that touches `docs/guide/`, the `Justfile`, the link check, the axe-core script (`ui-tests/scripts/docs-site-a11y.ts`), the UI tooling's `package.json`, lockfile or Node version, the browser and npm actions, `scripts/install-browser.sh`, or the workflow itself.
- **What it checks.** `Docs site (build, links, axe-core)` runs `just docs-site-a11y`: the build with the pinned mdBook, the link check, then axe-core (WCAG 2.2 A and AA) over every page in Chromium, in each of mdBook's five themes at 1280 and 400 px wide. It also scans the landing page with the theme list open and with search results showing, and the page a result opens, with its matches marked. A violation fails the job, on a pull request and on `main` alike, and a site that fails isn't published.
- **How it publishes.** On `main` alone, `Docs site (deploy to Pages)` deploys the checked build with GitHub's own Pages actions (`configure-pages`, `upload-pages-artifact`, `deploy-pages`), into the `github-pages` environment. It is the workflow's only job with write access (`pages: write`, `id-token: write`), and a concurrency group lets one deploy run at a time without canceling one in progress.
- **The maintainer's one-time step.** Settings, Pages, "Build and deployment", source "GitHub Actions", then a manual run of the workflow from `main` for the first deploy; check that the `github-pages` environment it deploys to allows `main` alone. Until the source is set, the deploy job fails and nothing is published; the check job is unaffected.
- **Not required.** Neither job is a required check, and neither name matches one above. The workflow saves no cache: it restores the npm and Chromium caches `ci.yml` saves on `main`.

**The mirror on Tangled.** The `Mirror` workflow (`.github/workflows/mirror.yml`) pushes `main` and the `v*` tags to the backup copy at `tangled.org/nateledford.com/ladderback` on a push to `main`, a `v*` tag that starts the workflow, or a manual run, fast-forward only, with the `TANGLED_MIRROR_KEY` secret (§16, decision 205). Release-plz currently creates tags with `GITHUB_TOKEN`, which starts no workflow: those tags wait for the next push to `main` or a manual mirror run (#2492). Decision 247's app token, to be implemented in #2499, lets tag pushes start the mirror. GitHub stays the primary repository. `Mirror to Tangled` is not a required check: a failure there leaves the mirror behind and blocks nothing.

**The Firefox and WebKit journeys.** The six `UI journeys (Firefox 1/3, axe-core, keyboard)` through `UI journeys (WebKit 3/3, axe-core, keyboard)` jobs (`ui-engines` in `.github/workflows/ci.yml`, one per engine and shard) run on every push to `main`, every manual run and the pull requests below, and the required Chromium check runs on every pull request that touches code. They are not required checks, and the scheduled runs don't start them, as they don't start Chromium's.

- **When a pull request runs them.** Until `1.0.0`, the `changes` job's `ui` output is true for `crates/web/` (its components, `style.css`, `index.html`, the Tailwind input), `ui-tests/` (the steps, the support code, the package files that pin Playwright), a change to CI itself (which covers `.github/actions/browser/` and `.github/actions/npm-ci/`), a script the engines' jobs or the page's build run (`scripts/install-browser.sh`, `scripts/web-packages.sh` and the others `scripts/changed-paths.sh`'s table names, decision 232), and a pull request labeled `browsers`, which counts from the next push or re-run, as `no-behavior-change` does. Every other path leaves it false, `crates/l10n/`, the page-serving files of `crates/adapters/http`, `features/ui/` and `rust-toolchain.toml` included, which ran them before decision 180. A failure of the `changes` job leaves the output empty, so the jobs run.
- **What a skipped pull request shows.** The matrix can't expand when its job's condition is false, so the checks list has one skipped `UI journeys (${{ matrix.name }} ${{ matrix.shard }}/3, axe-core, keyboard)` and no result per engine or shard. Neither is a required check.

**Screenshots in pull requests.** A pull request that changes what the web UI shows includes before and after screenshots, so a reviewer sees the change without building it.

- **Taking them.** Run `just screenshot <path> [name]` (`--hub` serves as a hub, `--demo` on the demo history) on the branch for "after", and for "before" in a worktree of `origin/main`, `git worktree add --detach <dir> origin/main`, with that worktree's own `CARGO_TARGET_DIR`. Each run writes the page at 1280 and 390 px wide, light and dark, into `screenshots/` under the target directory. The `Justfile`'s comment says how it keeps a binary from showing another checkout's UI.
- **Publishing them.** Add them in one new folder on the `pr-assets` branch, as its README says, and link them by raw URL in a before and after table in the description.
- **Checking them first.** Before publishing, look at each image for a real name, path, host name or key: screenshots show only neutral demo data (§13.9).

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

`just lint` runs `scripts/check-doc-paths.sh`, which fails when a path the file names doesn't exist. The rules for what a line must earn, and for adding and removing lines, are at the end of `AGENTS.md`.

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

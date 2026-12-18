# Decision 232: Which jobs does a pull request that changes a script run?

**Until `1.0.0`, a pull request that changes a script under `scripts/` runs the lanes whose jobs run that script, as the script's row in `scripts/changed-paths.sh`'s table says, and every job only when the script is `changed-paths.sh` itself or has no row. A test fails while a script has no row. A change to `.github/workflows/`, `.github/actions/` or the `Justfile` still runs every job** (recorded 2026-12-16, §13.8; the maintainer's decision). It amends [decision 180](180-pull-request-ci-until-1-0.md), item 5, which ran every job for any change under `scripts/`, Markdown aside.

## Why

A script reaches few jobs, and most of the jobs a pull request can skip run none of them. Decision 180 counted every script as a change to CI, so a change to a lint-only script such as `scripts/check-crate-graph.ts` paid for `Check (macos-latest)`, the Firefox and WebKit journeys, the service managers and the mutation shards. #2402 changed four scripts: three of them feed the UI, service and mutation lanes, which would still run under this table, but none feeds the macOS leg, which would have been skipped.

## Decided

1. **The lanes.** A script's row names the lanes, of the four a pull request can skip, whose jobs run it, directly, through a `just` recipe, a test or an import; it may name none:
   - `macos`: `Check (macos-latest)` runs it, in `just test` or before it (the test wrappers, rustic's install, the scripts the acceptance and `@e2e` scenarios run, Trunk's pre-build hook that `crates/web/tests/trunk_hook.rs` runs). macOS's BSD tools and bash differ from Linux's, so such a script always counts.
   - `ui`: the Firefox and WebKit journeys run it, or the build of the page every engine tests does (the engines' install, the build's pack, the shards' split, Trunk's hooks).
   - `service`: the service-manager jobs run it (`scripts/service-contract.sh`).
   - `mutants`: it sizes the mutation shards (`scripts/plan-mutant-shards.sh` since [decision 235](235-pull-request-mutation-shards-sized-by-mutant-count.md), `scripts/estimate-mutant-shards.sh` before it) or checks what they did (`scripts/check-mutant-builds.sh`), so they run over every gated crate's changed code, as for a change to CI.
2. **Every job** runs for `scripts/changed-paths.sh`, which decides the pull request's own lanes, and for a script with no row, which `Changed paths` names in its log. A script's tests (`scripts/*.test.ts`) run in `just lint` alone and turn on no lane; Markdown stays docs.
3. **The table is enforced.** `scripts/changed-paths.test.ts`, which `just lint` runs, fails while a file under `scripts/` other than a test or Markdown has no row, so a new script is classified in the pull request that adds it.
4. **Unchanged:** a script is never docs, so it runs the jobs any code change runs; workflows, actions and the `Justfile` run every job; pushes to `main`, the nightly runs and manual runs run everything.

## The residual risk

A script that gains a caller in a skippable lane, through a new step, recipe, test or import, while its row still names the old lanes runs unchecked in that lane on the pull request that changes it, until `main`'s full run. The pull request that adds the caller changes a workflow, the `Justfile` or the caller, and is the place to update the row; nothing checks that it does.

## Considered and rejected

- **Keeping item 5 as it was.** The cost above, on every script change.
- **Reading each script's callers from the workflows and the `Justfile` at run time.** A script reaches jobs through recipes, tests, imports and Trunk's hooks, which no simple reading follows; a wrong reading would skip a lane silently, where a missing row runs everything.

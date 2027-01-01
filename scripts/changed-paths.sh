#!/usr/bin/env bash
# Sorts a pull request's changed paths into the lanes CI runs (development.md
# §13.8), with plain git, so the jobs that read the answer can skip work.
# `ci.yml`'s `changes` job runs this with the pull request's labels and
# appends the output to `$GITHUB_OUTPUT`.
#
#   scripts/changed-paths.sh BASE HEAD [LABEL…]
#
# BASE and HEAD are commits; the paths are the pull request's (`BASE...HEAD`).
# Output on stdout, one line per lane for `$GITHUB_OUTPUT`:
#
#   docs-only=true|false   every path is docs, which skip the code suites
#   guide=true|false       a path is in the user guide, docs/guide/
#   service=true|false     a path can change what the service managers' checks
#                          check: the `service` job and the launchd steps of
#                          `Check (macos-latest)`, which then runs (decision 236)
#   ui=true|false          Firefox and WebKit run
#   macos=true|false       `Check (macos-latest)` runs its steps
#   mutants=true|false     the pull request's mutation testing runs
#   mutants-crates=DIR…    the crates it mutates; empty is every gated crate
#
# Until 1.0 a pull request runs less than `main` does (decision 180): the
# `service`, `ui`, `macos` and `mutants` lanes are false unless a path names
# what they check. A change to CI itself (a workflow, an action, the
# Justfile) and a change with no files run every job. A script under
# scripts/ turns on the lanes whose jobs run it, as its row in the table
# below says (decision 232); a script with no row runs every job and says so
# on stderr. A Rust file is read as it is in the checked-out tree, which is
# what the jobs run on, and as it was at the merge base.
#
# Anything that isn't clearly docs counts as code. The jobs run unless this
# says "true" (`docs-only`) or "false" (the others). The user guide is docs,
# but its config.toml and keyring examples, and its list of MCP tools, are
# tested (the `guide` test targets, crates/adapters/config/tests/guide.rs and
# crates/adapters/mcp/tests/guide.rs): a docs-only change that touches it
# runs those tests, and a change to code runs them with the rest. A guide page
# the web UI links to counts as code, since a UI journey checks the heading
# the link leads to (features/ui/pairing_dialog.feature), and so do the
# site's theme scripts, which Biome checks in `just lint`; the web UI's links
# are read from the checked-out tree. A failure prints nothing, and the jobs
# then run as for code.
#
# The labels (decisions 171 and 180): `no-behavior-change` turns the pull
# request's mutation testing off, as a docs-only change does. Beside
# `behaviour` it is a contradiction: the script prints nothing, says so on
# stderr and fails, and so does the `changes` job, which fails the required
# mutation check. `browsers` turns on Firefox and WebKit whatever the paths.
set -euo pipefail

cd "$(dirname "$0")/.."

if (($# < 2)); then
  echo "usage: $0 BASE HEAD [LABEL…]" >&2
  exit 2
fi
base=$1
head=$2
shift 2

no_behavior_change=false
red_first=false
browsers=false
# Case-insensitive, as red-first.yml's `contains()` is.
for label in "$@"; do
  case "$(printf '%s' "$label" | tr '[:upper:]' '[:lower:]')" in
    no-behavior-change) no_behavior_change=true ;;
    'behaviour') red_first=true ;;
    browsers) browsers=true ;;
  esac
done
if [[ $no_behavior_change == true && $red_first == true ]]; then
  echo "The labels 'no-behavior-change' and 'behaviour' contradict each other: a pull request that changes behavior has its mutants tested. Remove one of them." >&2
  exit 1
fi

changed=$(mktemp)
trap 'rm -f "$changed"' EXIT
git diff -z --name-only --no-renames "$base...$head" > "$changed"
merge_base=$(git merge-base "$base" "$head")

# The crates a pull request mutates until 1.0 (decision 180): the Justfile's
# `mutants_pr_packages`, the gated crates that enforce an invariant, as
# the folders whose manifests name them. A list that can't be read, or a name
# that is no crate under crates/, leaves none, and every gated crate is
# mutated, as before decision 180.
pr_packages=" $(sed -n 's/^mutants_pr_packages := "\(.*\)"$/\1/p' Justfile 2> /dev/null | sed 's/--package//g' | xargs || true) "
read -ra pr_names <<< "$pr_packages"
invariant_crates=()
while IFS= read -r manifest; do
  name=$(sed -n 's/^name = "\(.*\)"$/\1/p' "$manifest" 2> /dev/null | head -n 1)
  case "$pr_packages" in
    *" $name "*) invariant_crates+=("$(dirname "$manifest")") ;;
  esac
done < <(git ls-files -- crates | grep '/Cargo\.toml$' || true)
pr_list_read=true
if ((${#invariant_crates[@]} == 0 || ${#invariant_crates[@]} != ${#pr_names[@]})); then pr_list_read=false; fi

# The lanes a script under scripts/ feeds (decision 232): the skippable jobs
# that run it, directly, through a `just` recipe, a test or an import. A
# script no skippable job runs feeds none: the jobs that run it (`lint` on
# Linux, the release and scheduled workflows) run on every pull request or
# never on one. Sets `feeds`, or fails for a script with no row.
#
#   all      every job, as a change to CI does: this script, which decides
#            the pull request's own lanes
#   macos    `Check (macos-latest)` runs it, in `just test` or before it;
#            macOS's BSD tools and its bash differ from Linux's
#   ui       the Firefox and WebKit journeys run it, or the build of the page
#            they all test does
#   service  the service managers' checks run it: the `service` job and the
#            launchd steps of `Check (macos-latest)` (decision 236)
#   mutants  it sizes the mutation shards or checks what they did, so they
#            run, over every gated crate's changed code, as for a change to CI
#
# A new script needs a row: changed-paths.test.ts fails while one has none.
script_lanes() {
  case "$1" in
    changed-paths.sh) feeds=all ;;
    plan-mutant-shards.sh | check-mutant-builds.sh | mutants-diff.sh) feeds=mutants ;;
    service-contract.sh) feeds=service ;;
    # Trunk's pre-build hook, which crates/web/tests/trunk_hook.rs runs in
    # `just test`; the page's identity, which install-restart.ts and a UI step
    # read.
    web-packages.sh | build-identity.ts) feeds='macos ui' ;;
    # The engines' install, the build every shard unpacks, the shards'
    # split by each engine's times, and Trunk's post-build hooks.
    install-browser.sh | ui-build.sh | ui-shards.ts | ui-artifact.ts | precompress.ts) feeds=ui ;;
    # `just test` and what it runs: the wrappers, and the scripts the
    # acceptance and @e2e scenarios run (install.sh, install-restart.ts with
    # its imports, translations.ts with its own, release-schedule.ts); and
    # rustic's install.
    with-skip-log.sh | with-test-home.sh | test-home-runner.sh | install-rustic.sh) feeds=macos ;;
    install.sh | install-restart.ts | install-signing.ts | translations.ts | git-env.ts) feeds=macos ;;
    release-schedule.ts) feeds=macos ;;
    # `just lint`, `just architecture`, `just fmt-check`, `just test-contrast`,
    # `just test-release` and `just test-wasm` on Linux, and the docs checks.
    check-american-spelling.ts | check-architecture.sh | check-contrast.ts | check-crate-graph.ts) feeds='' ;;
    check-doc-paths.sh | check-mutants-exclusions.ts | check-paragraph-length.ts) feeds='' ;;
    check-site-links.ts | check-theme-override.ts | component-index.ts | decision-index.ts) feeds='' ;;
    leptosfmt-comments.ts | test-scripts.sh | install-shellcheck.sh | install-actionlint.sh) feeds='' ;;
    # `just lint-workflows`, in the workflow lint job on Linux.
    check-mbx-pin.ts) feeds='' ;;
    # The weekly step-margins.yml run, which no pull request lane starts.
    step-margins.ts) feeds='' ;;
    release-test-packages.ts | wasm-test-packages.ts) feeds='' ;;
    # Workflows of their own (the title check, red-first, the re-run of jobs
    # that never started), the releases, pushes to main and scheduled runs.
    check-pr-title.ts | red-first.ts | red-first-ui.ts | failure-reason.ts | rerun-never-started.ts) feeds='' ;;
    scheduled-release-pr.ts) feeds='' ;;
    # release-branch.ts by the Release workflow too, and by the release,
    # hotfix and soak recipes; its tests run in the scripts' own tests, in `lint`.
    install-dist.sh | install-nfpm.sh | release-branch.ts | release-credits.ts | release-notes.ts | release-packages.ts) feeds='' ;;
    smoke-image.ts | smoke-release.ts | smoke-report.ts | prune-cache.sh | last-completed-mutation-run.sh) feeds='' ;;
    # The daily mutation run's plan alone, since pull requests' shards are
    # sized by their mutant count; and the check of a manual full run's
    # joining crates (decision 235).
    estimate-mutant-shards.sh | mutant-packages.sh) feeds='' ;;
    # Run by hand alone.
    gen-go-print-table.py | migrate-hub-consent.py | pr-size.ts | ui-timings.ts) feeds='' ;;
    *) return 1 ;;
  esac
}

# Whether a Rust file names an operating system (`cfg(target_os = …)`, a
# comment on macOS) as it is in the checked-out tree or as it was at the
# merge base, so a change that takes a `cfg(target_os = …)` out counts too.
names_an_os() {
  grep -qiE 'target_os|macos' < <(
    cat -- "$1" 2> /dev/null || true
    git show "$merge_base:$1" 2> /dev/null || true
  )
}

docs_only=true
guide=false
service=false
ui=false
macos=false
invariant=false
every_crate=false
ci=false
count=0
while IFS= read -r -d '' file; do
  count=$((count + 1))
  case "$file" in
    # Markdown under crates/ can be include_str!'d or doc-tested.
    crates/*) docs_only=false ;;
    docs/guide/theme/*.js) docs_only=false ;;
    docs/guide/*)
      guide=true
      if grep -rqF -- "$file" crates/web/src features/ui 2> /dev/null; then docs_only=false; fi
      ;;
    docs/* | LICENSE* | .github/ISSUE_TEMPLATE/* | *.md) ;;
    *) docs_only=false ;;
  esac
  # A change to CI itself: what the jobs run and how. It runs every job, so
  # the jobs it may alter run before the merge (decision 124's item 7, #1295).
  # It covers the actions the lanes below would name too
  # (.github/actions/browser/, .github/actions/npm-ci/). A script runs the
  # lanes its row names, and every job when it has none (decision 232); the
  # tests of the scripts run in `just lint` alone.
  case "$file" in
    *.md | scripts/*.test.ts) ;;
    .github/workflows/* | .github/actions/* | Justfile) ci=true ;;
    scripts/*)
      if script_lanes "${file#scripts/}"; then
        for lane in $feeds; do
          case "$lane" in
            all) ci=true ;;
            macos) macos=true ;;
            ui) ui=true ;;
            service) service=true ;;
            mutants) every_crate=true ;;
          esac
        done
      else
        echo "$file has no row in scripts/changed-paths.sh's table of scripts, so every job runs (decision 232)." >&2
        ci=true
      fi
      ;;
  esac
  # What the service managers' checks run (#995): `install-service` against
  # the real service managers, through the platform adapter.
  case "$file" in
    crates/adapters/platform/* | src/service.rs) service=true ;;
  esac
  # What the Firefox and WebKit journeys (`ui-engines`) can see that
  # Chromium's can't: what the page is made of and styled with, and the
  # journeys' own code and Playwright. The text, the server and the scenarios
  # are left to main's run, where all three engines run.
  case "$file" in
    crates/web/* | ui-tests/*) ui=true ;;
  esac
  # What macOS builds differently: platform and secrets, the lifeline guard,
  # hooks and engine's guarded rclone starter and tests (process groups and
  # parents differ by kernel), install-service, the composition root, the
  # dependencies and toolchain, Cargo and test settings, and Rust files
  # that name an operating system.
  case "$file" in
    crates/adapters/platform/* | crates/adapters/secrets/* | crates/adapters/hooks/* | crates/lifeline/* | src/service.rs | src/main.rs | src/composition.rs | src/composition/*) macos=true ;;
    crates/adapters/engine/src/rclone.rs | crates/adapters/engine/src/retention.rs | crates/adapters/engine/tests/retention.rs | crates/adapters/engine/tests/retention_shutdown.rs | tests/steps/rclone_stand_in.rs) macos=true ;;
    .config/nextest.toml | clippy.toml) macos=true ;;
    # What cargo-mutants skips, not what Cargo builds: the mutation shards
    # run on Linux alone, so it changes nothing macOS builds.
    .cargo/mutants.toml) ;;
    Cargo.toml | */Cargo.toml | Cargo.lock | rust-toolchain.toml | .cargo/*) macos=true ;;
    *.rs) if [[ $macos == false ]] && names_an_os "$file"; then macos=true; fi ;;
  esac
  # Source an invariant crate's mutants come from: its `src/`.
  for crate in "${invariant_crates[@]}"; do
    if [[ $file == "$crate"/src/*.rs ]]; then invariant=true; fi
  done
done < "$changed"

mutants=$invariant
mutants_crates="${invariant_crates[*]}"
# A change with no files isn't a docs change, and runs every job, as a change
# to CI does.
if ((count == 0)); then docs_only=false ci=true; fi
if [[ $every_crate == true ]]; then mutants=true mutants_crates=''; fi
if [[ $ci == true ]]; then
  service=true ui=true macos=true mutants=true mutants_crates=''
fi
if [[ $browsers == true ]]; then ui=true; fi
if [[ $pr_list_read == false ]]; then mutants=true mutants_crates=''; fi
if [[ $docs_only == true || $no_behavior_change == true ]]; then mutants=false; fi

echo "docs-only=$docs_only"
echo "guide=$guide"
echo "service=$service"
echo "ui=$ui"
echo "macos=$macos"
echo "mutants=$mutants"
echo "mutants-crates=$mutants_crates"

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
#   service=true|false     a path can change what the `service` jobs check
#   ui=true|false          Firefox and WebKit run
#   macos=true|false       `Check (macos-latest)` runs its steps
#   mutants=true|false     the pull request's mutation testing runs
#   mutants-crates=DIR…    the crates it mutates; empty is every gated crate
#
# Until 1.0 a pull request runs less than `main` does (decision 180): the
# `service`, `ui`, `macos` and `mutants` lanes are false unless a path names
# what they check. A change to CI itself (a workflow, an action, the
# Justfile, a script) and a change with no files run every job. A Rust file
# is read as it is in the checked-out tree, which is what the jobs run on,
# and as it was at the merge base.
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
  # It covers the scripts and actions the lanes below would name too
  # (scripts/service-contract.sh, scripts/install-browser.sh,
  # scripts/web-packages.sh, .github/actions/browser/, .github/actions/npm-ci/).
  case "$file" in
    *.md) ;;
    .github/workflows/* | .github/actions/* | Justfile | scripts/*) ci=true ;;
  esac
  # What the `service` jobs run (#995): `install-service` against the real
  # service managers, through the platform adapter.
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
  # What macOS builds differently from Linux: the platform and secrets
  # adapters (launchd, the keychain), the lifeline guard (process groups and
  # parents behave as each system's kernel has them), the install-service
  # code and the
  # composition root, the dependencies and the toolchain, Cargo's settings,
  # and any Rust file that names an operating system.
  case "$file" in
    crates/adapters/platform/* | crates/adapters/secrets/* | crates/lifeline/* | src/service.rs | src/main.rs) macos=true ;;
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

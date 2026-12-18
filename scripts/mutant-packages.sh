#!/usr/bin/env bash
# Checks the crates a manual full mutation run is given to mutate whole, ci.yml's
# `workflow_dispatch` input `packages`, which `just mutants-joining` runs this
# on (technical design §13.1, decision 235), and prints them as cargo-mutants'
# flags:
#
#   scripts/mutant-packages.sh 'store engine'
#   --package store --package engine
#
# The input is whoever started the run's text: each word must be the name of
# a package of this workspace (`cargo metadata --no-deps`), once. Anything
# else, an empty input too, fails with a line on stderr that names it, and
# prints nothing, so no other word ever reaches cargo-mutants' command line.
set -euo pipefail

if (($# != 1)); then
  echo "usage: $0 'PACKAGE…'" >&2
  exit 2
fi

cd "$(dirname "$0")/.."

known=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[].name')

# The words alone, never a file name a pattern in them matches.
set -f
flags='' seen=' '
# shellcheck disable=SC2086 # split into words on purpose
for name in $1; do
  if ! grep -qxF -- "$name" <<< "$known"; then
    echo "'$name' is not a package of this workspace; give the names of the crates to mutate whole, separated by spaces" >&2
    exit 1
  fi
  if [[ $seen == *" $name "* ]]; then
    echo "'$name' is named twice" >&2
    exit 1
  fi
  seen="$seen$name "
  flags="$flags --package $name"
done

if [[ -z $flags ]]; then
  echo "no package named; give the names of the crates to mutate whole, separated by spaces" >&2
  exit 1
fi
echo "${flags# }"

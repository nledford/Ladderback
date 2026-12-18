#!/usr/bin/env bash
# Prints the diff `just mutants` hands cargo-mutants' `--in-diff`: the
# branch's changes since its merge base with BASE.
#
#   scripts/mutants-diff.sh BASE
#
# `--in-diff` mutates added lines alone, so a file the branch moves must show
# as added in full: with git's rename detection it has none, and a file moved
# into a gated crate, or out of an excluded path, got no mutants (#2478).
set -euo pipefail

if (($# != 1)); then
  echo "usage: $0 BASE" >&2
  exit 2
fi

git diff --no-renames "$1...HEAD"

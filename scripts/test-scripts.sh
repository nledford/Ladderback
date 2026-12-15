#!/usr/bin/env bash
# Runs the tooling's own tests (`scripts/*.test.ts`) with GIT_DIR and
# GIT_WORK_TREE pointing at a throwaway repository, as `git rebase -x` or a git
# hook would point them at the real one, and fails if any test changed that
# repository. A test that runs git without `gitEnv()` (scripts/git-env.ts) then
# fails here, rather than rewriting the shared repository when someone runs
# the tests under a rebase (#1851, and again after it),
# setting core.bare for every worktree.
set -euo pipefail
shopt -s failglob

trap_dir="$(mktemp -d)"
trap 'rm -rf "$trap_dir"' EXIT
git init --quiet "$trap_dir"

fingerprint() {
    git -C "$trap_dir" config --local --list | sort
    git -C "$trap_dir" for-each-ref
    git -C "$trap_dir" symbolic-ref HEAD
    find "$trap_dir/.git/objects" -type f | sort
}
before="$(fingerprint)"

GIT_DIR="$trap_dir/.git" GIT_WORK_TREE="$trap_dir" node --test scripts/*.test.ts

if [ "$(fingerprint)" != "$before" ]; then
    echo "test-scripts: a test ran git on the repository GIT_DIR names; run git through gitEnv() (scripts/git-env.ts)" >&2
    exit 1
fi

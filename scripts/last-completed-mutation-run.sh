#!/usr/bin/env bash
# Prints the commit of main's last completed scheduled mutation run, the full
# run or the daily one, which the daily run mutates `main`'s changes since
# (development.md §13.1, decision 208). mutants.yml's `mutants-daily-plan` job runs
# it with the workflow's read-only token; locally it reads the repository
# `gh` is pointed at.
#
#   scripts/last-completed-mutation-run.sh
#
# Output on stdout: the commit and the ID of the run it came from, or `none`
# for the fallback below, which the plan warns of; and one line on stderr
# that says why. A run counts when it ran on main from the schedule or by hand,
# has finished, and every job named `Mutation testing (…` in its latest
# attempt that ran completed, at least one of them. Skipped ones don't count:
# every scheduled or manual run lists the pull request's mutation jobs, and
# the other schedule's shards, as skipped. A manual run given crates to mutate
# whole, whose shards are named `Mutation testing (joining, …`, tested no
# other crate and never counts (decision 235). A run whose shards were all
# skipped (nothing had changed) is at the commit of the run before it, and a
# dependency check that failed beside them doesn't hold the base back.
#
# A shard completed when it succeeded, or failed after cargo-mutants tested
# every mutant (its exit code 2, a mutant missed, or 3, a mutant that hung the
# tests, and scripts/check-mutant-builds.sh found no mutant set aside for the
# runner's sake): then the shard's step "Tested every mutant, some not caught"
# ran, which mutants.yml names for this script. A run with such a shard counts
# only once its job "Report a failed scheduled mutation run" (`mutants-report`,
# which runs for scheduled and manual runs alike) succeeded: then what it found is
# filed, and moving past its code loses nothing; a report that failed holds
# the run back, so the next run tests that code again. A shard that ran out of
# time, failed to set up or was canceled didn't test all its mutants, and its
# run doesn't count. The run's commit must be an ancestor of HEAD.
#
# With no such run among the newest 30 of each event, it prints HEAD~1, the
# last merge alone: the full run instead would spend about 70 runner-hours on
# every day without a completed run, the load decision 208 takes off the
# maintainer's day, and Saturday's full run tests what HEAD~1 leaves out
# within a week, the trade-off the decision accepts. A `gh` that fails fails
# the script, so an outage is a failed run, never a smaller one.
set -euo pipefail

cd "$(dirname "$0")/.."

limit=30

runs=$(
  for event in schedule workflow_dispatch; do
    # A loop's status is its last command's, so without the exit a failed
    # listing of the scheduled runs would pass for an empty one.
    gh run list --workflow ci.yml --branch main --event "$event" --status completed \
      --limit "$limit" --json databaseId,headSha,createdAt || exit 1
  done | jq -rs 'add | sort_by(.createdAt) | reverse | .[] | "\(.databaseId) \(.headSha)"'
)

while read -r id sha; do
  [[ -n $id ]] || continue
  completed=$(gh run view "$id" --json jobs < /dev/null --jq '
    . as $run
    | [$run.jobs[] | select(.name | ltrimstr("Mutation jobs / ") | startswith("Mutation testing (") and (startswith("Mutation testing (joining,") | not))
        | select(.conclusion != "skipped")] as $shards
    | ($shards | length > 0)
      and ($shards | all(.conclusion == "success" or (.conclusion == "failure"
        and any(.steps[]?; .name == "Tested every mutant, some not caught" and .conclusion == "success"))))
      and (($shards | all(.conclusion == "success"))
        or any($run.jobs[]; (.name | ltrimstr("Mutation jobs / ")) == "Report a failed scheduled mutation run" and .conclusion == "success"))')
  if [[ $completed == true ]] && git merge-base --is-ancestor "$sha" HEAD 2> /dev/null; then
    echo "run $id, at $sha, is the last completed mutation run" >&2
    echo "$sha $id"
    exit 0
  fi
done <<< "$runs"

echo "no completed mutation run among the newest $limit of each event, so only the last commit, HEAD~1" >&2
echo "$(git rev-parse HEAD~1) none"

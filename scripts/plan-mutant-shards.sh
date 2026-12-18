#!/usr/bin/env bash
# Plans a pull request's mutation shards (technical design §13.1, decision
# 235) from the mutants they will test: ci.yml's `mutants-plan` job pipes in
# what `just mutants … --list` prints over the same base and `--file`s as the
# shards' own run, and appends the output to `$GITHUB_OUTPUT`.
#
#   just mutants origin/main --list --file 'crates/app/**' | scripts/plan-mutant-shards.sh
#
# Output on stdout, two lines for `$GITHUB_OUTPUT`, and one line on stderr
# that says why:
#
#   mutant-shards=[0,1]
#   mutant-shard-count=2
#
# One shard per 25 mutants, rounded up, at least one, at most eight. An `app`
# mutant takes about 115 seconds on a shard's runner, two at a time, so 25
# take about 25 of the 60 minutes after the shard's build, leaving room for
# slower mutants. A list that needs more than eight shards plans none and
# fails, naming the count: the pull request is to be split, rather than its
# shards run out of time (#2444: 158 mutants in one shard, 54 tested).
#
# A mutant is a line `--list` prints as `path.rs:line:column: …`; the other
# lines `just mutants` prints (the crates that join the gate) aren't counted.
# A crate that joins the gate is a second `cargo mutants` run, sharded on its
# own, so a shard's share of the two can be one more than 25.
set -euo pipefail

if (($# != 0)); then
  echo "usage: just mutants BASE --list [ARGS…] | $0" >&2
  exit 2
fi

per_shard=25
max_shards=8

# grep -c prints 0 and exits 1 when nothing matches.
count=$(grep -c -E '^[^[:space:]]+\.rs:[0-9]+:[0-9]+: ' || true)
shards=$(((count + per_shard - 1) / per_shard))
((shards < 1)) && shards=1

if ((shards > max_shards)); then
  echo "$count mutants need $shards shards of $per_shard, more than a pull request's $max_shards, which would run out of time: split the pull request into smaller ones." >&2
  exit 1
fi

list=0
for ((k = 1; k < shards; k++)); do list="$list,$k"; done
echo "$count mutants, so $shards shard(s) of up to $per_shard each" >&2
echo "mutant-shards=[$list]"
echo "mutant-shard-count=$shards"

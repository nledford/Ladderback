#!/usr/bin/env bash
# Plans a pull request's mutation shards (technical design §13.1, decision
# 235) from the mutants they will test: ci.yml's `mutants-plan` job pipes in
# what `just mutants BASE --list` prints over the same base and `--file`s as
# the shards' own run, and appends the output to `$GITHUB_OUTPUT`. BASE, by
# default `origin/main`, only names the command in the refusal below.
#
#   just mutants origin/main --list --file 'crates/app/**' | scripts/plan-mutant-shards.sh origin/main
#
# Output on stdout, two lines for `$GITHUB_OUTPUT`, and one line on stderr
# that says why:
#
#   mutant-shards=[0,1]
#   mutant-shard-count=2
#
# One shard per 25 mutants, rounded up, at least one, at most eight. 25 `app`
# mutants, about 115 seconds each on a shard's runner, two at a time, take
# about 24 of the shard's 60 minutes after its build, which leaves room for
# a slower runner or slower mutants (#2444: 158 mutants in one shard, 54
# tested). A list that needs more than eight shards plans none and fails:
# its first line on stderr names the count and says to split the pull
# request, then come the mutants of each file and the command that lists
# them.
#
# A mutant is a line `--list` prints as `path.rs:line:column: …`, as
# cargo-mutants at the Justfile's `cargo_mutants_version` does. A list whose
# lines are none of them fails rather than plan one shard for what may be
# many mutants in another format. A `Joining the gate` line, which `just
# mutants` printed before decision 235 when it mutated a joining crate whole,
# isn't counted, and in a refused list names the route that crate takes.
set -euo pipefail

if (($# > 1)); then
  echo "usage: just mutants BASE --list [ARGS…] | $0 [BASE]" >&2
  exit 2
fi
base=${1:-origin/main}

per_shard=25
max_shards=8
mutant='^[^[:space:]]+\.rs:[0-9]+:[0-9]+: '
joining='^Joining the gate'

input=$(cat)
# grep -c prints 0 and exits 1 when nothing matches.
count=$(grep -c -E "$mutant" <<< "$input" || true)
others=$(grep -v -E "$mutant|$joining|^[[:space:]]*$" <<< "$input" | grep -c '' || true)

if ((count == 0 && others > 0)); then
  version=$(sed -n 's/^cargo_mutants_version := "\(.*\)"$/\1/p' "$(dirname "$0")/../Justfile")
  echo "none of the $others lines listed is a mutant as cargo-mutants $version prints them (\`path.rs:line:column: …\`): if the Justfile's \`cargo_mutants_version\` changed, check what \`--list\` prints now." >&2
  exit 1
fi

shards=$(((count + per_shard - 1) / per_shard))
((shards < 1)) && shards=1

if ((shards > max_shards)); then
  if grep -q -E "$joining" <<< "$input"; then
    echo "$count mutants need $shards shards of $per_shard, more than a pull request's $max_shards, and the list mutates a crate joining the gate whole: a joining crate is mutated whole by a manual run of CI on main given its name in \`packages\`, whose green run the pull request links (decision 235), not by the pull request's shards." >&2
  else
    echo "$count mutants need $shards shards of $per_shard, more than a pull request's $max_shards, which would run out of time: split the pull request into smaller ones." >&2
  fi
  echo "The mutants of each file:" >&2
  grep -E "$mutant" <<< "$input" | cut -d: -f1 | sort | uniq -c | sort -rn >&2
  echo "\`just mutants $base --list\` lists them." >&2
  exit 1
fi

list=0
for ((k = 1; k < shards; k++)); do list="$list,$k"; done
echo "$count mutants, so $shards shard(s) of up to $per_shard each" >&2
echo "mutant-shards=[$list]"
echo "mutant-shard-count=$shards"

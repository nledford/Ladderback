#!/usr/bin/env bash
# Fails when a mutant cargo-mutants didn't test was set aside for the runner's
# sake rather than its own code (technical design §13.1). mutants.yml's mutation
# shards run it on `mutants.out` after `just mutants`:
#
#   scripts/check-mutant-builds.sh [mutants.out]
#
# cargo-mutants counts every mutant whose build fails as unviable, and an
# unviable mutant passes; one whose cargo was killed by a signal it only
# warns of. A build that failed for want of disk or memory, or on a compiler
# or linker crash, tested nothing, so the shard must fail and its mutants be
# tested again. It fails closed:
#
# - An unviable mutant passes only when its build output shows the compiler
#   refusing the code (an `error` with its `-->` place in the source) and
#   nothing that says the runner ended the build: a full disk, a signal, a
#   compiler panic, LLVM or an allocation failing. Its log is read after its
#   diff, without colors, and without the lines the compiler quotes from the
#   source (`326 | …`, `20 + …`), so the same words in code don't count.
# - A mutant with any other outcome than caught, missed, timed out or
#   unviable fails.
# - outcomes.json that can't be read, a count of unviable mutants that
#   doesn't match the file's own, or a log that can't be read fails.
#
# A mutant that built isn't read: its tests may print anything, ENOSPC
# included, and a test the runner ended counts as caught (a known limit).
#
# On stderr: the count of unviable mutants, or each mutant that failed with
# why. Exit 1 then, 0 otherwise. A folder with no outcomes.json (the run
# stopped before its first mutant, which fails the mutants step) has nothing
# to check.
set -euo pipefail

if (($# > 1)); then
  echo "usage: $0 [mutants.out]" >&2
  exit 2
fi
out=${1:-mutants.out}
outcomes=$out/outcomes.json

if [[ ! -f $outcomes ]]; then
  echo "no outcomes.json in $out: cargo-mutants tested no mutant here" >&2
  exit 0
fi

# What cargo, rustc, the linker, LLVM and the operating system print when the
# runner, not the mutant, ended a build.
runner='No space left on device|Disk quota exceeded|internal compiler error:|the compiler unexpectedly panicked|\(signal: [0-9]+, SIG|terminated with signal [0-9]+|LLVM ERROR:|memory allocation of [0-9]+ bytes failed'

# One row a mutant: its outcome, log and name. A plain assignment, so that
# `set -e` sees jq fail on a file cut short or of another shape.
if ! rows=$(jq -r -e '
    (.unviable | numbers) as $count
    | [.outcomes[] | select(.scenario != "Baseline")] as $mutants
    | "count\t\($count)\t",
      ($mutants[] | [.summary, .log_path, .scenario.Mutant.name] | @tsv)' "$outcomes"); then
  echo "can't read the outcomes in $outcomes, so its mutants can't be checked" >&2
  exit 1
fi

failed=()
expected=
unviable=0
while IFS=$'\t' read -r summary log name; do
  case $summary in
    count) expected=$log ;;
    CaughtMutant | MissedMutant | Timeout) ;;
    Unviable)
      unviable=$((unviable + 1))
      if [[ ! -r $out/$log ]]; then
        failed+=("$name" "  its log, $out/$log, can't be read")
        continue
      fi
      # Its output after the diff, without colors (CI's CARGO_TERM_COLOR) or
      # the compiler's quotes of the source.
      output=$(sed -E $'s/\x1b\\[[0-9;]*m//g' "$out/$log" |
        awk '/^\*\*\* mutation diff:$/ { diff = 1; next } diff && /^\*\*\* / { diff = 0 } !diff' |
        grep -v -E '^[[:space:]]*[0-9]*[[:space:]]+[|+~-]( |$)' || true)
      why=$(grep -m 1 -o -E ".{0,60}($runner).{0,60}" <<< "$output" || true)
      if [[ -n $why ]]; then
        failed+=("$name" "  $why")
      elif ! awk 'prev ~ /^error(\[E[0-9]+\])?: / && prev !~ /^error: (could not compile|aborting due)/ && /^ *--> / { found = 1 }
          NF { prev = $0 } END { exit !found }' <<< "$output"; then
        failed+=("$name" "  its build failed with no compiler error in the source")
      fi
      ;;
    *) failed+=("$name" "  its outcome is $summary, which isn't caught, missed, timed out or unviable") ;;
  esac
done <<< "$rows"

if [[ $expected != "$unviable" ]]; then
  echo "$outcomes counts $expected unviable mutant(s), and $unviable were read, so its mutants can't be checked" >&2
  exit 1
fi
if ((${#failed[@]} > 0)); then
  echo "$((${#failed[@]} / 2)) mutant(s) weren't tested for the runner's sake, not their own code:" >&2
  printf '%s\n' "${failed[@]}" >&2
  exit 1
fi
echo "$unviable unviable mutant(s), each refused by the compiler for its own code" >&2

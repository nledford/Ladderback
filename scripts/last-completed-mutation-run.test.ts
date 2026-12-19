// Tests for scripts/last-completed-mutation-run.sh, which mutants.yml's
// `mutants-daily-plan` job runs. A stand-in `gh` serves the runs of each event
// and each run's jobs with their steps, applying the script's `--jq` with the
// real `jq`, over a scratch git repository whose commits the runs name. `just
// lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { git as gitIn, gitEnv } from "./git-env.ts";

const script = join(import.meta.dirname, "last-completed-mutation-run.sh");

// The step a mutation shard runs when cargo-mutants tested every mutant and
// failed only on what it found (mutants.yml's `mutants-full` and `mutants-daily`).
const tested = "Tested every mutant, some not caught";

type Run = {
  id: number;
  event: "schedule" | "workflow_dispatch";
  commit: string;
  createdAt: string;
  // A job's name and conclusion. A shard's conclusion may also be "missed":
  // it failed after testing every mutant, so its `tested` step ran; a plain
  // "failure" is a shard that ran out of time or failed to set up.
  jobs: [string, string][];
};

const full = (conclusion: string): [string, string][] =>
  [0, 1, 2].map((k) => [`Mutation testing (full, shard ${k} of 48)`, conclusion]);
const daily = (...conclusions: string[]): [string, string][] => [
  ["Plan the daily mutation run", "success"],
  ...conclusions.map((c, k): [string, string] => [`Mutation testing (daily, shard ${k} of ${conclusions.length})`, c]),
];
// A run's jobs with `mutants-report`'s job beside them, as a run with a
// failed shard lists it: "success" once it filed what the shards found.
const reported = (jobs: [string, string][], report: string): [string, string][] => [
  ...jobs,
  ["Report a failed scheduled mutation run", report],
];

// The jobs of scheduled run 45999292635 (2026-11-27), as `gh run view --json
// jobs` lists them: every full shard passed, and the pull request's
// mutation jobs, which a scheduled run skips, are listed as skipped. A
// skipped matrix job's name keeps its `${{ … }}` expression.
const run45999292635: [string, string][] = [
  ["Mutation testing (full, shard 10 of 32)", "success"],
  ["Mutation testing (full, shard 17 of 32)", "success"],
  ["Mutation testing (full, shard 1 of 32)", "success"],
  ["Mutation testing (full, shard 18 of 32)", "success"],
  ["Mutation testing (full, shard 20 of 32)", "success"],
  ["Mutation testing (full, shard 4 of 32)", "success"],
  ["Mutation testing (full, shard 16 of 32)", "success"],
  ["Mutation testing (full, shard 0 of 32)", "success"],
  ["Mutation testing (full, shard 14 of 32)", "success"],
  ["Mutation testing (full, shard 9 of 32)", "success"],
  ["Mutation testing (full, shard 8 of 32)", "success"],
  ["Dependencies (cargo-deny)", "success"],
  ["Mutation testing (full, shard 6 of 32)", "success"],
  ["Mutation testing (full, shard 19 of 32)", "success"],
  ["Mutation testing (full, shard 7 of 32)", "success"],
  ["Mutation testing (full, shard 11 of 32)", "success"],
  ["Mutation testing (full, shard 2 of 32)", "success"],
  ["Mutation testing (full, shard 13 of 32)", "success"],
  ["Mutation testing (full, shard 3 of 32)", "success"],
  ["Mutation testing (full, shard 5 of 32)", "success"],
  ["Mutation testing (full, shard 12 of 32)", "success"],
  ["Mutation testing (full, shard 15 of 32)", "success"],
  ["Mutation testing (full, shard 21 of 32)", "success"],
  ["Browser cache for the red-first check", "skipped"],
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  ["Check (${{ matrix.name }})", "skipped"],
  ["Release-build tests (no default features)", "skipped"],
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  ["UI journeys (Chromium ${{ matrix.shard }}/3, axe-core, keyboard)", "skipped"],
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  ["Service managers (${{ matrix.name }})", "skipped"],
  ["Mutation testing (full, shard 22 of 32)", "success"],
  ["Prune superseded caches", "skipped"],
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  ["Mutation testing (shard ${{ matrix.shard }} of ${{ (needs.changes.outputs.mutant-shard-count || '4') }})", "skipped"],
  ["Mutation testing (full, shard 23 of 32)", "success"],
  ["Mutation testing (full, shard 27 of 32)", "success"],
  ["Mutation testing (full, shard 26 of 32)", "success"],
  ["Wasm tests (Node)", "skipped"],
  ["Mutation testing (full, shard 25 of 32)", "success"],
  ["Mutation testing (full, shard 24 of 32)", "success"],
  ["Mutation testing (full, shard 28 of 32)", "success"],
  ["Mutation testing (full, shard 29 of 32)", "success"],
  ["Mutation testing (full, shard 30 of 32)", "success"],
  ["Workflow lint (actionlint, zizmor)", "skipped"],
  ["Mutation testing (full, shard 31 of 32)", "success"],
  ["Mutation testing (changed code)", "skipped"],
  ["UI journeys (Chromium, axe-core, keyboard)", "skipped"],
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  ["UI journeys (${{ matrix.name }} ${{ matrix.shard }}/3, axe-core, keyboard)", "skipped"],
  ["Changed paths", "skipped"],
  ["Report a failed nightly dependency check", "skipped"],
  ["Report the nightly mutation run", "skipped"],
];

// A repository whose `main` has commits c1 to c4 (HEAD), and `side`, one
// commit off c2 that main doesn't hold. The runs name commits by those labels.
// `failing` makes the stand-in `gh` fail like an outage: "all" on every call,
// an event's name on that event's listing alone.
function lookup(runs: Run[], failing: "" | "all" | "schedule" = "") {
  const dir = mkdtempSync(join(tmpdir(), "last-completed-"));
  try {
    const repo = join(dir, "repo");
    mkdirSync(join(repo, "scripts"), { recursive: true });
    copyFileSync(script, join(repo, "scripts", "last-completed-mutation-run.sh"));
    // `gitIn` drops the caller's GIT_DIR and friends: under a git hook or
    // `git rebase -x`, `git -C repo` would act on the real repository.
    const git = (...args: string[]) => {
      const result = gitIn(repo, args);
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.trim();
    };
    git("init", "-q", "-b", "main");
    const commits: Record<string, string> = {};
    const commit = (label: string) => {
      git("-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--allow-empty", "-m", label);
      commits[label] = git("rev-parse", "HEAD");
    };
    commit("c1");
    commit("c2");
    git("checkout", "-q", "-b", "side");
    commit("side");
    git("checkout", "-q", "main");
    commit("c3");
    commit("c4");

    const data = join(dir, "data");
    mkdirSync(data);
    for (const event of ["schedule", "workflow_dispatch"]) {
      const list = runs
        .filter((r) => r.event === event)
        .map((r) => ({ databaseId: r.id, headSha: commits[r.commit], createdAt: r.createdAt }));
      writeFileSync(join(data, `runs-${event}.json`), JSON.stringify(list));
    }
    for (const run of runs) {
      const jobs = run.jobs.map(([name, outcome]) => ({
        name,
        conclusion: outcome === "missed" ? "failure" : outcome,
        steps: [{ name: tested, conclusion: outcome === "missed" ? "success" : "skipped" }],
      }));
      writeFileSync(join(data, `jobs-${run.id}.json`), JSON.stringify({ jobs }));
    }
    const bin = join(dir, "bin");
    mkdirSync(bin);
    const gh = join(bin, "gh");
    writeFileSync(
      gh,
      `#!/usr/bin/env bash
${failing === "all" ? 'echo "HTTP 502" >&2; exit 1' : ""}
if [ "$1 $2" = "run list" ]; then
  while [ $# -gt 0 ]; do [ "$1" = --event ] && event=$2; shift; done
  [ "$event" = "${failing}" ] && { echo "HTTP 502" >&2; exit 1; }
  cat "${data}/runs-$event.json"
elif [ "$1 $2" = "run view" ]; then
  id=$3
  while [ $# -gt 0 ]; do [ "$1" = --jq ] && query=$2; shift; done
  jq -r "$query" "${data}/jobs-$id.json"
else
  echo "unexpected gh call: $*" >&2
  exit 3
fi
`,
    );
    chmodSync(gh, 0o755);
    const result = spawnSync("bash", [join(repo, "scripts", "last-completed-mutation-run.sh")], {
      encoding: "utf8",
      env: gitEnv({ ...process.env, PATH: `${bin}:${process.env.PATH}` }),
    });
    const [sha, run] = result.stdout.trim().split(" ");
    const label = Object.entries(commits).find(([, c]) => c === sha)?.[0];
    return { status: result.status, label, run, stderr: result.stderr };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("called workflow shards count only when every mutant was tested and misses were reported", () => {
  const prefixed = (jobs: [string, string][]): [string, string][] =>
    jobs.map(([name, outcome]) => [`Mutation jobs / ${name}`, outcome]);
  const result = lookup([
    { id: 1, event: "schedule", commit: "c1", createdAt: "2026-12-04T03:17:00Z", jobs: full("success") },
    {
      id: 2,
      event: "schedule",
      commit: "c2",
      createdAt: "2026-12-05T03:17:00Z",
      jobs: prefixed(reported(daily("missed"), "success")),
    },
    { id: 3, event: "schedule", commit: "c3", createdAt: "2026-12-06T03:17:00Z", jobs: prefixed(reported(full("missed"), "failure")) },
    {
      id: 4,
      event: "workflow_dispatch",
      commit: "c4",
      createdAt: "2026-12-07T03:17:00Z",
      jobs: prefixed([["Mutation testing (joining, shard 0 of 64)", "success"]]),
    },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c2");
});

test("the newest completed run gives the commit, whichever event ran it", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: full("success") },
    { id: 2, event: "workflow_dispatch", commit: "c3", createdAt: "2026-12-06T10:00:00Z", jobs: full("success") },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c3");
  assert.equal(result.run, "2", "the run it came from, beside the commit");
});

test("a real scheduled run, its skipped pull request jobs listed beside its shards, counts as completed", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-11-26T03:17:00Z", jobs: full("success") },
    { id: 45999292635, event: "schedule", commit: "c3", createdAt: "2026-11-27T03:17:00Z", jobs: run45999292635 },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c3");
});

test("a run whose shards tested every mutant counts once its report filed what they found", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: daily("success") },
    {
      id: 2,
      event: "schedule",
      commit: "c3",
      createdAt: "2026-12-06T03:17:00Z",
      jobs: reported(daily("success", "missed"), "success"),
    },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c3");
});

test("a run whose missed mutants weren't filed, its report failed or never ran, doesn't count", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c1", createdAt: "2026-12-04T03:17:00Z", jobs: daily("success") },
    { id: 2, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: daily("success", "missed") },
    {
      id: 3,
      event: "workflow_dispatch",
      commit: "c3",
      createdAt: "2026-12-06T10:00:00Z",
      jobs: reported(full("missed"), "failure"),
    },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c1");
});

test("a run with a shard that ran out of time gives way to the newest completed run before it, not only to a green one", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c1", createdAt: "2026-11-28T03:17:00Z", jobs: full("success") },
    { id: 2, event: "schedule", commit: "c3", createdAt: "2026-12-05T03:17:00Z", jobs: reported(full("missed"), "success") },
    {
      id: 3,
      event: "schedule",
      commit: "c4",
      createdAt: "2026-12-06T03:17:00Z",
      jobs: reported(daily("missed", "failure"), "success"),
    },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c3");
});

test("a run with a shard that ran out of time, failed to set up or was canceled doesn't count", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: daily("success") },
    { id: 2, event: "schedule", commit: "c3", createdAt: "2026-12-06T03:17:00Z", jobs: daily("success", "failure") },
    { id: 3, event: "schedule", commit: "c4", createdAt: "2026-12-07T03:17:00Z", jobs: daily("cancelled") },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c2");
});

test("a run whose shards were all skipped, or that ran none, doesn't count", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: daily("success") },
    { id: 2, event: "schedule", commit: "c3", createdAt: "2026-12-06T03:17:00Z", jobs: daily("skipped") },
    { id: 3, event: "schedule", commit: "c4", createdAt: "2026-12-07T03:17:00Z", jobs: [["Plan the daily mutation run", "failure"]] },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c2");
});

test("a manual run that mutated only crates joining the gate never counts, though every shard passed", () => {
  const joining: [string, string][] = [
    ["Check the crates to mutate whole", "success"],
    ...[0, 1, 2].map((k): [string, string] => [`Mutation testing (joining, shard ${k} of 64)`, "success"]),
  ];
  const result = lookup([
    { id: 1, event: "schedule", commit: "c2", createdAt: "2026-12-05T03:17:00Z", jobs: full("success") },
    { id: 2, event: "workflow_dispatch", commit: "c3", createdAt: "2026-12-06T10:00:00Z", jobs: joining },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c2");
  assert.equal(result.run, "1");
});

test("a completed run at a commit main doesn't hold is passed over", () => {
  const result = lookup([
    { id: 1, event: "schedule", commit: "c1", createdAt: "2026-12-05T03:17:00Z", jobs: full("success") },
    { id: 2, event: "workflow_dispatch", commit: "side", createdAt: "2026-12-06T10:00:00Z", jobs: full("success") },
  ]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c1");
});

test("with no completed run it falls back to the last commit alone, HEAD~1", () => {
  const result = lookup([{ id: 1, event: "schedule", commit: "c4", createdAt: "2026-12-05T03:17:00Z", jobs: full("failure") }]);
  assert.equal(result.status, 0);
  assert.equal(result.label, "c3");
  assert.equal(result.run, "none", "the plan warns of the fallback by this word");
  assert.match(result.stderr, /HEAD~1/);
});

test("a gh that fails fails the lookup rather than shrinking the run", () => {
  const result = lookup([], "all");
  assert.notEqual(result.status, 0);
  assert.equal(result.label, undefined);
});

test("a failed listing of the scheduled runs fails the lookup, though the manual runs' listing came after it", () => {
  const result = lookup(
    [
      { id: 1, event: "schedule", commit: "c3", createdAt: "2026-12-05T03:17:00Z", jobs: full("success") },
      { id: 2, event: "workflow_dispatch", commit: "c2", createdAt: "2026-12-04T10:00:00Z", jobs: full("success") },
    ],
    "schedule",
  );
  assert.notEqual(result.status, 0);
  assert.equal(result.label, undefined);
});

// Tests for scripts/rerun-never-started.ts, which rerun-never-started.yml runs
// when a CI run fails (decision 216, #2114). The fixtures are modeled on real
// runs, trimmed to the fields the script reads: 48334151668 on main and
// 48374611728 on #2136, in which GitHub canceled a macOS job it never gave a
// runner, and 48317963814, which a newer push to its pull request canceled.
// Their dropped jobs, runs and annotations are the real ones; the ids of the
// jobs that passed, and every job marked "constructed", are made up to test a
// case no real run showed. The decision is tested over that data, then the
// command over a stand-in `gh` that serves it, applying the script's `--jq`
// with the real `jq`. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { decide, type Facts, type Job, neverStarted, type Run } from "./rerun-never-started.ts";

const script = join(import.meta.dirname, "rerun-never-started.ts");

// The two annotations GitHub put on each job it never started, as the check
// runs API lists them (job 148410408631, among others).
const notAcquired = [
  "The job was not acquired by Runner of type hosted even after multiple attempts",
  "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.",
];
// The annotations of the job a newer push canceled in run 48317963814
// (job 148352541904): GitHub canceled the whole run for the newer one.
const superseded = ["Canceling since a higher priority waiting request for ci-CI-2132-serial exists", "The operation was canceled."];

const steps = (count: number) => Array.from({ length: count }, (_, k) => ({ number: k + 1 }));

// A job that got a runner and ran its steps, as the jobs API lists one.
function ran(id: number, name: string, conclusion: string, stepCount = 10): Job {
  return { id, name, conclusion, runner_name: `GitHub Actions ${1000037540 + (id % 100)}`, steps: steps(stepCount) };
}

// A job its `if` skipped: no runner, and a null name rather than "".
function skipped(id: number, name: string): Job {
  return { id, name, conclusion: "skipped", runner_name: null, steps: [] };
}

// A job GitHub canceled before any runner took it: an empty runner name (and
// runner 0), no steps. Job 148410408631 was created at 15:16:13 and canceled
// at 15:31:16.
function dropped(id: number, name: string): Job {
  return { id, name, conclusion: "cancelled", runner_name: "", steps: [] };
}

// Attempt 1 of main's run 48334151668 (2026-12-09), trimmed: both macOS jobs
// were dropped, every other job that ran passed, and the scheduled and pull
// request jobs were skipped.
const main48334151668: Job[] = [
  dropped(148410408631, "Check (macos-latest)"),
  dropped(148410408818, "Service managers (launchd)"),
  ran(148410408700, "Check (ubuntu-latest)", "success", 32),
  ran(148410408701, "Service managers (systemd)", "success", 12),
  ran(148410408702, "UI build (web UI with the gallery, debug binary)", "success", 16),
  ran(148410408703, "UI journeys (Chromium 1/3, axe-core, keyboard)", "success", 14),
  ran(148410408704, "UI journeys (Chromium, axe-core, keyboard)", "success", 1),
  ran(148410408705, "Wasm tests (Node)", "success", 11),
  ran(148410408706, "Dependencies (cargo-deny)", "success", 10),
  // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
  skipped(148410411130, "Mutation testing (full, shard ${{ matrix.shard }} of 48)"),
  skipped(148410413617, "Mutation testing (changed code)"),
  skipped(148410512180, "Changed paths"),
  skipped(148410910552, "Report a failed nightly dependency check"),
];

function run(overrides: Partial<Run> = {}): Run {
  return {
    id: 48334151668,
    run_attempt: 1,
    conclusion: "failure",
    event: "push",
    head_branch: "main",
    workflow_id: 411263871,
    ...overrides,
  };
}

function facts(overrides: Partial<Facts> = {}): Facts {
  const jobs = overrides.jobs ?? main48334151668;
  return {
    attempt: 1,
    run: run(),
    jobs,
    newestRunId: 48334151668,
    annotations: new Map(jobs.filter(neverStarted).map((job) => [job.id, notAcquired])),
    ...overrides,
  };
}

test("a job GitHub never gave a runner is told from a skipped job and from one that ran", () => {
  assert.equal(neverStarted(dropped(1, "Check (macos-latest)")), true);
  assert.equal(neverStarted(skipped(2, "Changed paths")), false, "a skipped job has no runner either");
  assert.equal(neverStarted(ran(3, "Mutation testing (shard 0 of 1)", "cancelled")), false, "it had a runner");
  assert.equal(
    neverStarted({ ...dropped(4, "Check (macos-latest)"), steps: steps(1) }),
    false,
    "a job with a step started, whatever its runner fields say",
  );
  assert.equal(
    neverStarted({ ...dropped(5, "Check (macos-latest)"), runner_name: "GitHub Actions 1000037547" }),
    false,
    "a runner took it, though it was canceled before its first step",
  );
});

test("main's run whose two macOS jobs GitHub dropped reruns its failed jobs, naming both", () => {
  const decision = decide(facts());
  assert.equal(decision.rerun, true, decision.reason);
  assert.deepEqual(decision.jobs, ["Check (macos-latest)", "Service managers (launchd)"]);
});

test("a pull request's run whose macOS check GitHub dropped is rerun", () => {
  // Attempt 1 of run 48374611728 (#2136): `Check (macos-latest)`, created at
  // 18:30:35 and canceled at 18:50:16, beside jobs that passed or skipped.
  const jobs = [
    ran(148555841100, "Changed paths", "success", 5),
    dropped(148556014041, "Check (macos-latest)"),
    ran(148556014042, "Check (ubuntu-latest)", "success", 32),
    // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub keeps a skipped matrix job's expression in its name.
    skipped(148556017444, "Service managers (${{ matrix.name }})"),
    ran(148556014043, "Mutation testing (shard 0 of 1)", "success", 10),
    ran(148556014044, "Mutation testing (changed code)", "success", 1),
  ];
  const decision = decide(
    facts({
      jobs,
      run: run({ id: 48374611728, event: "pull_request", head_branch: "feat/2046-1b-show" }),
      newestRunId: 48374611728,
    }),
  );
  assert.equal(decision.rerun, true, decision.reason);
  assert.deepEqual(decision.jobs, ["Check (macos-latest)"]);
});

test("a run a newer push canceled is never rerun, though its queued jobs have no runner", () => {
  // Run 48317963814: the newer push canceled the run, which ended `cancelled`;
  // its mutation shard had a runner. The Firefox job is constructed: a job
  // still queued then would show no runner and no steps, like a dropped one.
  const jobs = [
    ran(148352406434, "Changed paths", "success", 5),
    ran(148352541717, "Check (macos-latest)", "success", 31),
    ran(148352541904, "Mutation testing (shard 0 of 1)", "cancelled", 10),
    dropped(148352541905, "UI journeys (Firefox 1/3, axe-core, keyboard)"),
  ];
  const decision = decide(
    facts({
      jobs,
      run: run({ id: 48317963814, conclusion: "cancelled", event: "pull_request", head_branch: "feat/2046-1b-hub-refused-claims" }),
      newestRunId: 48317963815,
      annotations: new Map([
        [148352541904, superseded],
        [148352541905, superseded],
      ]),
    }),
  );
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /the run ended/);
});

test("a failed run that a newer run of its branch superseded is not rerun", () => {
  // Rerunning it would join its concurrency group and cancel the newer run on
  // a pull request, or on main save its caches after the newer run's.
  const decision = decide(facts({ newestRunId: 48334151700 }));
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /48334151700/);
});

test("a job canceled unstarted without GitHub's not-acquired annotation counts as a real failure", () => {
  // A job-level concurrency group cancels a pending job the same way, with
  // GitHub's "higher priority" annotation instead.
  const jobs = [...main48334151668, dropped(148410408900, "Dependencies (cargo-deny)")];
  const annotations = new Map([
    [148410408631, notAcquired],
    [148410408818, notAcquired],
    [148410408900, superseded],
  ]);
  const decision = decide(facts({ jobs, annotations }));
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /Dependencies \(cargo-deny\)/);
});

test("a run with only unannotated unstarted jobs is not rerun", () => {
  const decision = decide(facts({ annotations: new Map() }));
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /no job was dropped/);
});

test("a real failure beside a dropped job leaves the run to a person", () => {
  for (const conclusion of ["failure", "timed_out", "startup_failure"]) {
    const jobs = main48334151668.map((job) => (job.name === "Check (ubuntu-latest)" ? { ...job, conclusion } : job));
    const decision = decide(facts({ jobs }));
    assert.equal(decision.rerun, false, conclusion);
    assert.match(decision.reason, /Check \(ubuntu-latest\)/, conclusion);
  }
});

test("a job canceled after it got a runner, at its time limit or by a person, is a real failure", () => {
  const jobs = [...main48334151668, ran(148410408901, "UI journeys (WebKit 2/3, axe-core, keyboard)", "cancelled", 14)];
  const decision = decide(facts({ jobs }));
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /WebKit 2\/3/);
});

test("a required aggregate that failed only because a shard was dropped doesn't hold the rerun back", () => {
  for (const [shard, aggregate] of [
    ["UI journeys (Chromium 2/3, axe-core, keyboard)", "UI journeys (Chromium, axe-core, keyboard)"],
    ["Mutation testing (shard 1 of 2)", "Mutation testing (changed code)"],
    ["Mutation testing (plan)", "Mutation testing (changed code)"],
    ["Mutation jobs / Mutation testing (shard 1 of 2)", "Mutation testing (changed code)"],
    ["Mutation jobs / Mutation testing (plan)", "Mutation testing (changed code)"],
  ] as const) {
    const jobs = [ran(1, "Check (ubuntu-latest)", "success", 32), dropped(2, shard), ran(3, aggregate, "failure", 1)];
    const decision = decide(facts({ jobs, annotations: new Map([[2, notAcquired]]) }));
    assert.equal(decision.rerun, true, `${aggregate}: ${decision.reason}`);
    assert.deepEqual(decision.jobs, [shard]);
  }
});

test("a required aggregate that failed with none of its own shards dropped is a real failure", () => {
  // Constructed: the aggregate failed on its own, beside a dropped macOS
  // check, or beside a dropped shard of the other aggregate.
  for (const [other, aggregate] of [
    ["Check (macos-latest)", "UI journeys (Chromium, axe-core, keyboard)"],
    ["Check (macos-latest)", "Mutation testing (changed code)"],
    ["Mutation testing (shard 1 of 2)", "UI journeys (Chromium, axe-core, keyboard)"],
    ["UI journeys (Chromium 2/3, axe-core, keyboard)", "Mutation testing (changed code)"],
  ] as const) {
    const jobs = [ran(1, "Check (ubuntu-latest)", "success", 32), dropped(2, other), ran(3, aggregate, "failure", 1)];
    const decision = decide(facts({ jobs, annotations: new Map([[2, notAcquired]]) }));
    assert.equal(decision.rerun, false, `${aggregate} beside ${other}`);
    assert.match(decision.reason, new RegExp(aggregate.replace(/[()]/g, "\\$&")));
  }
});

test("three reruns at most: attempt 3 is rerun, attempt 4 isn't, and the reason says so", () => {
  const third = decide(facts({ attempt: 3, run: run({ run_attempt: 3 }) }));
  assert.equal(third.rerun, true, third.reason);
  const fourth = decide(facts({ attempt: 4, run: run({ run_attempt: 4 }) }));
  assert.equal(fourth.rerun, false);
  assert.match(fourth.reason, /attempt 4/);
});

test("an attempt a person already reran is left alone", () => {
  // The run is at attempt 2 by the time this workflow reads it.
  const decision = decide(facts({ run: run({ run_attempt: 2 }) }));
  assert.equal(decision.rerun, false);
  assert.match(decision.reason, /attempt 2 already/);
});

test("a failed run with nothing dropped, as a scheduled mutation run with a missed mutant, is not rerun", () => {
  const jobs = [
    ran(1, "Mutation testing (daily, shard 0 of 1)", "failure", 12),
    ran(2, "Report a failed scheduled mutation run", "success", 4),
  ];
  const decision = decide(facts({ jobs, run: run({ event: "schedule" }), annotations: new Map() }));
  assert.equal(decision.rerun, false);
});

// The command over a stand-in `gh` that serves the run, its jobs, the newest
// run of its branch and each job's annotations from files named after the API
// path, applies the script's `--jq` with the real `jq` as `gh` does, and logs
// every call. Like `gh`, it serves every page only under `--paginate`, and it
// refuses a call with fields but no `--method GET`, which `gh` would send as a
// POST. The jobs come in two pages of 6 and 7, the dropped ones on the second.
// `newest` lists what each newest-run call answers, in turn; `fail` makes the
// one call (and page) whose path ends with it fail, like an outage.
type Command = { attempt?: number; newest?: number[]; fail?: string };

function command({ attempt = 1, newest = [48334151668], fail = "" }: Command = {}) {
  const dir = mkdtempSync(join(tmpdir(), "rerun-never-started-"));
  try {
    const data = join(dir, "data");
    mkdirSync(data);
    const file = (path: string) => join(data, path.replaceAll("/", "_"));
    const serve = (path: string, body: unknown) => writeFileSync(file(path), JSON.stringify(body));
    const repo = "repos/nledford/Ladderback";
    serve(`${repo}/actions/runs/48334151668`, run({ run_attempt: attempt }));
    const jobs = `${repo}/actions/runs/48334151668/attempts/${attempt}/jobs`;
    const pages = [main48334151668.filter((job) => !neverStarted(job)), main48334151668.filter(neverStarted)];
    pages.forEach((page, k) => {
      writeFileSync(`${file(jobs)}#${k + 1}`, JSON.stringify({ total_count: main48334151668.length, jobs: page }));
    });
    newest.forEach((id, k) => {
      writeFileSync(
        `${file(`${repo}/actions/workflows/411263871/runs`)}@${k + 1}`,
        JSON.stringify({ total_count: 1, workflow_runs: [{ id }] }),
      );
    });
    for (const job of main48334151668) {
      serve(
        `${repo}/check-runs/${job.id}/annotations`,
        (neverStarted(job) ? notAcquired : []).map((message) => ({ annotation_level: "failure", message })),
      );
    }
    const calls = join(dir, "calls");
    const bin = join(dir, "bin");
    mkdirSync(bin);
    const gh = join(bin, "gh");
    writeFileSync(
      gh,
      `#!/usr/bin/env bash
echo "$*" >> "${calls}"
query=. paginate= method= fields=
while [ $# -gt 0 ]; do
  case "$1" in
    --jq) query=$2; shift ;;
    --paginate) paginate=1 ;;
    --method) method=$2; shift ;;
    -f | -F) fields=1; shift ;;
    repos/*) path=\${1%%\\?*} ;;
  esac
  shift
done
if [ -n "$fields" ] && [ "$method" != GET ]; then echo "gh would POST $path" >&2; exit 4; fi
fails() { [ -n "$GH_FAIL" ] && [[ "$1" == *"$GH_FAIL" ]] && { echo "HTTP 502" >&2; exit 1; }; return 0; }
file="${data}/\${path//\\//_}"
case "$path" in
  */rerun-failed-jobs) [ "$method" = POST ] || exit 5; fails "$path"; exit 0 ;;
esac
if [ -f "$file#1" ]; then
  page=1
  while [ -f "$file#$page" ]; do
    fails "$path#$page"
    jq -r "$query" "$file#$page"
    [ -n "$paginate" ] || break
    page=$((page + 1))
  done
  exit 0
fi
if [ -f "$file@1" ]; then
  n=$(( $(cat "$file.count" 2>/dev/null || echo 0) + 1 ))
  echo "$n" > "$file.count"
  [ -f "$file@$n" ] || { echo "unexpected call $n: $path" >&2; exit 3; }
  file="$file@$n"
fi
[ -f "$file" ] || { echo "unexpected gh call: $path" >&2; exit 3; }
fails "$path"
jq -r "$query" "$file"
`,
    );
    chmodSync(gh, 0o755);
    const result = spawnSync("node", [script, "nledford/Ladderback", "48334151668", String(attempt)], {
      encoding: "utf8",
      env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, GH_FAIL: fail },
    });
    let log = "";
    try {
      log = readFileSync(calls, "utf8");
    } catch {
      // No call was made.
    }
    return { status: result.status, stdout: result.stdout, stderr: result.stderr, calls: log.trim().split("\n") };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const post = "api --method POST repos/nledford/Ladderback/actions/runs/48334151668/rerun-failed-jobs";
const reran = (calls: string[]) => calls.some((call) => call.includes("rerun-failed-jobs"));

test("the command reads every page of the jobs and reruns the run's failed jobs when GitHub dropped a job", () => {
  const result = command({ newest: [48334151668, 48334151668] });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(
    result.calls.filter((call) => call.includes("rerun-failed-jobs")),
    [post],
  );
  assert.match(result.stdout, /Reran .*Check \(macos-latest\)/);
});

test("the command reads the jobs of the attempt that completed", () => {
  // Only attempt 2's jobs are served: reading attempt 1's fails the command.
  const result = command({ attempt: 2, newest: [48334151668, 48334151668] });
  assert.equal(result.status, 0, result.stderr);
  assert.ok(reran(result.calls), result.stdout);
});

test("the command asks only for the newest run of the run's branch and event", () => {
  const result = command({ newest: [48334151668, 48334151668] });
  const newest = result.calls.find((call) => call.includes("/workflows/411263871/runs"));
  assert.ok(newest, result.calls.join("\n"));
  assert.match(newest, /--method GET/);
  assert.match(newest, /-f branch=main/);
  assert.match(newest, /-f event=push/);
});

test("the command doesn't rerun a superseded run", () => {
  const result = command({ newest: [48334151700] });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(reran(result.calls), false);
});

test("the command asks for the newest run again right before the rerun, and doesn't rerun once a newer one exists", () => {
  const result = command({ newest: [48334151668, 48334151700] });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(reran(result.calls), false);
  assert.match(result.stdout, /Not rerun: run 48334151700 is newer/);
  assert.match(result.calls.at(-1) ?? "", /\/workflows\/411263871\/runs/, "the last call is the newest run's");
});

test("a refused rerun fails the command and doesn't say it reran", () => {
  const result = command({ newest: [48334151668, 48334151668], fail: "/rerun-failed-jobs" });
  assert.notEqual(result.status, 0);
  assert.deepEqual(
    result.calls.filter((call) => call.includes("rerun-failed-jobs")),
    [post],
  );
  assert.doesNotMatch(result.stdout, /Reran/);
});

test("a jobs page that fails fails the command, and nothing is rerun", () => {
  const result = command({ newest: [48334151668, 48334151668], fail: "/jobs#2" });
  assert.notEqual(result.status, 0);
  assert.equal(reran(result.calls), false);
});

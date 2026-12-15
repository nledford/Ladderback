// Tests for scripts/step-margins.ts, which step-margins.yml runs every week
// (#2383). The jobs are recorded from three CI runs of `main` on 2026-12-15,
// trimmed to the fields the script reads: 49613578385, 49626105267 and
// 49640121549, whose `Check (macos-latest)` hit its 30-minute limit. Those
// runs built and ran the tests in one step, `Run just test`; each is split
// here into the two steps ci.yml now has at the moment its log says the build
// finished (`Finished \`test\` profile`), to the second. Jobs marked
// "constructed" are made up to test a case no recorded run showed. The
// numbers are tested over that data, then the command over a stand-in `gh`
// that serves it, applying the script's `--jq` with the real `jq`. `just lint`
// runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { BOT, distinct, type Job, LABEL, limits, margins, near, report, type Step } from "./step-margins.ts";

const script = join(import.meta.dirname, "step-margins.ts");
const ciLimits = limits(readFileSync(join(import.meta.dirname, "..", ".github", "workflows", "ci.yml"), "utf8"));
// Limits by §13.8's rule from these runs, fixed here so the tests don't move
// when ci.yml's are retuned: twice the slowest cold macOS build (13.9) and
// twice the slowest macOS tests on a normal runner (15.0).
const rule = new Map([
  ["just test-build", 28],
  ["just test", 30],
]);

const step = (name: string, conclusion: string | null, started_at: string | null, completed_at: string | null): Step => ({
  name,
  conclusion,
  started_at,
  completed_at,
});

/** A recorded `Check` job, its `Run just test` split where the build finished. */
function check(run: number, leg: string, job: number, started: string, built: string, ended: string, conclusion = "success"): Job {
  return {
    name: `Check (${leg})`,
    html_url: `https://github.com/nledford/Ladderback/actions/runs/${run}/job/${job}`,
    started_at: started,
    steps: [
      step("Run just test-contrast", "skipped", started, started),
      step("just test-build", "success", started, built),
      step("just test", conclusion, built, ended),
      step("Build cache", conclusion === "success" ? "success" : "skipped", ended, ended),
    ],
  };
}

// Each run's jobs: both legs and one other job, whose steps aren't read.
const recorded: Record<number, Job[]> = {
  49613578385: [
    check(49613578385, "ubuntu-latest", 152789265136, "2026-12-15T18:26:53Z", "2026-12-15T18:31:46Z", "2026-12-15T18:39:44Z"),
    check(49613578385, "macos-latest", 152789265098, "2026-12-15T18:36:18Z", "2026-12-15T18:48:57Z", "2026-12-15T19:03:58Z"),
    {
      name: "Wasm tests (Node)",
      html_url: "https://github.com/nledford/Ladderback/actions/runs/49613578385/job/152789265200",
      steps: [],
    },
  ],
  49626105267: [
    check(49626105267, "ubuntu-latest", 152834213823, "2026-12-15T19:26:01Z", "2026-12-15T19:29:50Z", "2026-12-15T19:37:51Z"),
    check(49626105267, "macos-latest", 152834213930, "2026-12-15T19:34:03Z", "2026-12-15T19:43:29Z", "2026-12-15T19:57:27Z"),
  ],
  49640121549: [
    check(49640121549, "ubuntu-latest", 152884482562, "2026-12-15T20:35:29Z", "2026-12-15T20:39:58Z", "2026-12-15T20:48:46Z"),
    // Cut off at its 30-minute limit: the step failed.
    check(
      49640121549,
      "macos-latest",
      152884482748,
      "2026-12-15T20:34:20Z",
      "2026-12-15T20:44:31Z",
      "2026-12-15T21:04:33Z",
      "failure",
    ),
  ],
};
const allRecorded = Object.values(recorded).flat();
// The two runs on normal runners.
const normal = { 49613578385: recorded[49613578385] ?? [], 49626105267: recorded[49626105267] ?? [] };

// Constructed: a macOS test step of 25 minutes, over 60% of 30.
const slowMac = check(
  49700000000,
  "macos-latest",
  152900000000,
  "2026-12-16T10:00:00Z",
  "2026-12-16T10:09:00Z",
  "2026-12-16T10:34:00Z",
);

test("ci.yml gives both steps a limit", () => {
  assert.deepEqual([...ciLimits.keys()], ["just test-build", "just test"]);
});

test("a workflow without a step's limit fails, naming it", () => {
  assert.throws(() => limits("env:\n  TEST_LIMIT_MINUTES: 40\n"), /TEST_BUILD_LIMIT_MINUTES.*`just test-build`/);
});

test("each leg's step gets its runs, median and slowest run, a step cut off at its limit included", () => {
  const found = margins(allRecorded, ciLimits);
  const summary = found.map((m) => [m.leg, m.step, m.runs, m.medianMinutes.toFixed(2), m.slowest.minutes.toFixed(2)]);
  assert.deepEqual(summary, [
    ["Check (ubuntu-latest)", "just test-build", 3, "4.48", "4.88"],
    ["Check (ubuntu-latest)", "just test", 3, "8.02", "8.80"],
    ["Check (macos-latest)", "just test-build", 3, "10.18", "12.65"],
    ["Check (macos-latest)", "just test", 3, "15.02", "20.03"],
  ]);
  assert.equal(found[3]?.slowest.url, "https://github.com/nledford/Ladderback/actions/runs/49640121549/job/152884482748");
});

test("under limits by the rule, the slow runner's tests are reported and the normal runs aren't", () => {
  assert.equal(margins(Object.values(normal).flat(), rule).some(near), false);
  assert.deepEqual(
    margins(allRecorded, rule)
      .filter(near)
      .map((m) => `${m.leg} ${m.step} ${m.slowest.url.split("/").at(-1)}`),
    ["Check (macos-latest) just test 152884482748"],
  );
});

test("a job a rerun listed again is counted once", () => {
  const ubuntu = recorded[49640121549]?.[0] as Job;
  const rerunMac = check(
    49640121549,
    "macos-latest",
    152900000001,
    "2026-12-15T21:30:00Z",
    "2026-12-15T21:40:00Z",
    "2026-12-15T21:55:00Z",
  );
  const jobs = distinct([ubuntu, recorded[49640121549]?.[1] as Job, { ...ubuntu }, ubuntu, rerunMac]);
  assert.deepEqual(
    jobs.map((job) => job.html_url.split("/").at(-1)),
    ["152884482562", "152884482748", "152900000001"],
  );
});

test("a step just over 60% of its limit is near it, and one at 60% is not", () => {
  const at = (minutes: number) =>
    near({
      leg: "Check (macos-latest)",
      step: "just test",
      limitMinutes: 40,
      runs: 1,
      medianMinutes: minutes,
      slowest: { minutes, url: "" },
    });
  assert.equal(at(24), false);
  assert.equal(at(24.02), true);
});

test("a canceled, skipped or unfinished step says nothing of its time", () => {
  // Constructed: a run canceled two hours into its tests, and steps without an end.
  const job: Job = {
    name: "Check (macos-latest)",
    html_url: "https://github.com/nledford/Ladderback/actions/runs/1/job/2",
    steps: [
      step("just test-build", "skipped", "2026-12-16T10:00:00Z", "2026-12-16T10:00:00Z"),
      step("just test", "cancelled", "2026-12-16T10:00:00Z", "2026-12-16T12:00:00Z"),
      step("just test", "success", "2026-12-16T10:00:00Z", null),
    ],
  };
  assert.deepEqual(margins([job], ciLimits), []);
});

test("the report has a row for each leg's step and marks the ones over 60%", () => {
  const body = report(margins([...Object.values(normal).flat(), slowMac], rule), 3);
  assert.match(body, /the 3 CI runs of `main` completed in the last 7 days/);
  assert.match(
    body,
    /\| Check \(macos-latest\) \| `just test` \| 3 \| 15\.0 min \| \[25\.0 min\]\(https:\/\/github\.com\/nledford\/Ladderback\/actions\/runs\/49700000000\/job\/152900000000\) \| 30 min \| 83% \*\*over 60%\*\* \|/,
  );
  assert.match(body, /\| Check \(ubuntu-latest\) \| `just test` \| 2 \| 8\.0 min \| \[8\.0 min\]\([^)]+\) \| 30 min \| 27% \|/);
  assert.match(body, /development\.md §13\.8/);
});

type Served = {
  /** Each run's jobs as the API lists them by default: its latest attempt's. */
  jobs: Record<number, Job[]>;
  /** The jobs of a run's earlier attempts, listed only with `filter=all`. */
  earlier?: Record<number, Job[]>;
  openIssues?: number[];
  /** The open issue's comments, oldest first. */
  comments?: { user: { login: string }; body: string }[];
  label?: "exists" | "missing" | "error";
  /** The first jobs call answers HTTP 502. */
  jobsFailOnce?: boolean;
};

/** Runs the command against a stand-in `gh` serving `served`; returns its status, output and the calls it made. */
function command(served: Served): { status: number | null; stdout: string; stderr: string; calls: string[] } {
  const dir = mkdtempSync(join(tmpdir(), "step-margins-"));
  try {
    const data = join(dir, "data");
    mkdirSync(data);
    const runIds = Object.keys(served.jobs).map(Number);
    writeFileSync(join(data, "runs"), JSON.stringify({ workflow_runs: runIds.map((id) => ({ id })) }));
    for (const id of runIds) {
      writeFileSync(join(data, `jobs-${id}`), JSON.stringify({ jobs: served.jobs[id] }));
      writeFileSync(
        join(data, `jobs-${id}-all`),
        JSON.stringify({ jobs: [...(served.earlier?.[id] ?? []), ...(served.jobs[id] ?? [])] }),
      );
    }
    writeFileSync(join(data, "comments"), JSON.stringify(served.comments ?? []));
    writeFileSync(
      join(data, "issues"),
      JSON.stringify([
        { number: 9999, pull_request: { url: "a pull request carries the label too" } },
        ...(served.openIssues ?? []).map((number) => ({ number })),
      ]),
    );
    const calls = join(dir, "calls");
    const bin = join(dir, "bin");
    mkdirSync(bin);
    const gh = join(bin, "gh");
    // Each call is logged with its arguments one per line, so a body's
    // newlines stay apart from the next call's.
    writeFileSync(
      gh,
      `#!/usr/bin/env bash
printf '%s\\x1f' "$@" >> "${calls}"
printf '\\n' >> "${calls}"
query=. method=GET all=
while [ $# -gt 0 ]; do
  case "$1" in
    --jq) query=$2; shift ;;
    --method) method=$2; shift ;;
    -f | -F) shift ;;
    repos/*) path=\${1%%\\?*}; case "$1" in *filter=all*) all=-all ;; esac ;;
  esac
  shift
done
case "$method $path" in
  "GET repos/nledford/Ladderback/actions/workflows/ci.yml/runs") jq -r "$query" "${data}/runs" ;;
  "GET repos/nledford/Ladderback/actions/runs/"*/jobs)
    if [ -n "$JOBS_FAIL_ONCE" ] && [ ! -e "${data}/failed" ]; then
      touch "${data}/failed"; echo "gh: Server Error (HTTP 502)" >&2; exit 1
    fi
    id=\${path%/jobs}; jq -r "$query" "${data}/jobs-\${id##*/}$all" ;;
  "GET repos/nledford/Ladderback/issues") jq -r "$query" "${data}/issues" ;;
  "GET repos/nledford/Ladderback/issues/"*/comments) jq -r "$query" "${data}/comments" ;;
  "GET repos/nledford/Ladderback/labels/${LABEL}")
    case "$LABEL_STATE" in
      exists) echo "${LABEL}" ;;
      error) echo "gh: Server Error (HTTP 500)" >&2; exit 1 ;;
      *) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
    esac ;;
  "POST repos/nledford/Ladderback/labels") echo '{}' ;;
  "POST repos/nledford/Ladderback/issues") echo "https://github.com/nledford/Ladderback/issues/3000" ;;
  "POST repos/nledford/Ladderback/issues/"*/comments) echo "https://github.com/nledford/Ladderback/issues/\${path//[^0-9]/}#issuecomment-1" ;;
  *) echo "unexpected gh call: $method $path" >&2; exit 3 ;;
esac
`,
    );
    chmodSync(gh, 0o755);
    const result = spawnSync("node", [script, "nledford/Ladderback"], {
      encoding: "utf8",
      env: {
        ...process.env,
        PATH: `${bin}:${process.env.PATH}`,
        LABEL_STATE: served.label ?? "missing",
        JOBS_FAIL_ONCE: served.jobsFailOnce ? "1" : "",
      },
    });
    let log = "";
    try {
      log = readFileSync(calls, "utf8");
    } catch {
      // No call was made.
    }
    return {
      status: result.status,
      stdout: result.stdout,
      stderr: result.stderr,
      calls: log
        .split("\x1f\n")
        .filter((call) => call !== "")
        .map((call) => call.split("\x1f").join(" ")),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const posts = (calls: string[]) => calls.filter((call) => call.startsWith("api --method POST"));

test("the command reads every page of the completed pushes to main of the last 7 days", () => {
  const before = Date.now();
  const result = command({ jobs: normal });
  assert.equal(result.status, 0, result.stderr);
  const runs = result.calls.find((call) => call.includes("/workflows/ci.yml/runs"));
  assert.ok(runs, result.calls.join("\n"));
  // The day 7 days back, on either side of midnight should the test cross it.
  const days = [before, Date.now()].map((now) => new Date(now - 7 * 86_400_000).toISOString().slice(0, 10));
  assert.ok(
    days.some((day) => runs.includes(`-f created=>=${day}`)),
    `created=>=${days.join(" or ")} in ${runs}`,
  );
  for (const field of ["--paginate", "-f branch=main", "-f event=push", "-f status=completed", "-F per_page=100"]) {
    assert.ok(runs.includes(field), `${field} in ${runs}`);
  }
});

test("with every step within 60% of its limit, the command prints the numbers and touches no issue", () => {
  const result = command({ jobs: normal, openIssues: [2400] });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(posts(result.calls), []);
  assert.equal(
    result.calls.some((call) => call.includes("/issues")),
    false,
  );
  assert.match(result.stdout, /No test step's slowest run took more than 60%/);
  assert.match(result.stdout, /\| Check \(macos-latest\) \| `just test` \| 2 \|/);
});

test("a read the API answers with a 502 is tried again", () => {
  const result = command({ jobs: normal, jobsFailOnce: true });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.calls.filter((call) => call.includes("/runs/49613578385/jobs")).length, 2);
  assert.match(result.stdout, /\| Check \(macos-latest\) \| `just test` \| 2 \|/);
});

test("a run rerun after a slow attempt is read with every attempt, each job once", () => {
  // Run 49640121549 is on attempt 3: its macOS leg, cut off on attempt 1, was
  // rerun (constructed), and each attempt lists the Linux job it didn't rerun.
  const [ubuntu, cutOff] = recorded[49640121549] as [Job, Job];
  const rerun = check(
    49640121549,
    "macos-latest",
    152900000001,
    "2026-12-15T21:30:00Z",
    "2026-12-15T21:40:00Z",
    "2026-12-15T21:55:00Z",
  );
  const result = command({
    jobs: { 49640121549: [ubuntu, rerun] },
    earlier: { 49640121549: [ubuntu, cutOff, ubuntu] },
    openIssues: [2400],
  });
  assert.equal(result.status, 0, result.stderr);
  const jobs = result.calls.find((call) => call.includes("/runs/49640121549/jobs"));
  assert.match(jobs ?? "", /filter=all/);
  const [comment] = posts(result.calls);
  assert.match(comment ?? "", /\| Check \(ubuntu-latest\) \| `just test` \| 1 \|/);
  assert.match(comment ?? "", /\| Check \(macos-latest\) \| `just test` \| 2 \| [^|]+ \| \[20\.0 min\]\([^)]+152884482748\)/);
});

test("a step over 60% comments on the open issue with the label, not on a pull request", () => {
  const result = command({ jobs: { ...recorded, 49700000000: [slowMac] }, openIssues: [2400, 2401] });
  assert.equal(result.status, 0, result.stderr);
  const sent = posts(result.calls);
  assert.equal(sent.length, 1, sent.join("\n"));
  assert.match(sent[0] ?? "", /^api --method POST repos\/nledford\/Ladderback\/issues\/2400\/comments -f body=.*25\.0 min/s);
  assert.ok(result.calls.some((call) => call.includes(`-f labels=${LABEL}`) && call.includes("-f state=open")));
  assert.match(result.stdout, /::warning::.*issues\/2400/);
});

test("a report the same as the bot's last comment on the issue isn't posted again", () => {
  const jobs = { ...normal, 49700000000: [slowMac] };
  const body = report(margins(Object.values(jobs).flat(), ciLimits), 3);
  const result = command({
    jobs,
    openIssues: [2400],
    comments: [
      { user: { login: BOT }, body },
      { user: { login: "nledford" }, body: "Looking at it." },
    ],
  });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(posts(result.calls), []);
  assert.match(result.stdout, /::warning::.*#2400's last comment already says so/);
});

test("a failed label lookup fails the command and opens no issue", () => {
  const result = command({ jobs: { ...recorded, 49700000000: [slowMac] }, label: "error" });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /HTTP 500/);
  assert.deepEqual(posts(result.calls), []);
});

test("a step over 60% with no open issue opens one with the label, creating the label first when missing", () => {
  const result = command({ jobs: { ...recorded, 49700000000: [slowMac] } });
  assert.equal(result.status, 0, result.stderr);
  const sent = posts(result.calls);
  assert.equal(sent.length, 2, sent.join("\n"));
  assert.match(sent[0] ?? "", /^api --method POST repos\/nledford\/Ladderback\/labels -f name=slow-ci-step/);
  assert.match(
    sent[1] ?? "",
    /^api --method POST repos\/nledford\/Ladderback\/issues -f title=.* -f body=.*over 60%.* -f labels\[\]=slow-ci-step/s,
  );
  assert.match(result.stdout, /::warning::.*issues\/3000/);
});

test("an existing label isn't created again", () => {
  const result = command({ jobs: { ...recorded, 49700000000: [slowMac] }, label: "exists" });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(
    posts(result.calls).map((call) => call.split(" ")[3]),
    ["repos/nledford/Ladderback/issues"],
  );
});

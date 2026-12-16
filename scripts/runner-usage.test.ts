// Tests for scripts/runner-usage.ts, on jobs as the jobs API lists them.
// `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { test } from "node:test";
import { CAP, countingErrors, distinct, type Job, MAC_CAP, report, usage } from "./runner-usage.ts";

const at = (minute: number): string => new Date(Date.UTC(2026, 11, 14, 10, 0) + minute * 60_000).toISOString();

/** A job of run `run` that was queued at `queued`, ran from `start` to `end` (minutes), on Linux unless `macos`. */
function job(run: number, name: string, queued: number, start: number, end: number, macos = false): Job {
  return {
    run_id: run,
    name,
    labels: [macos ? "macos-latest" : "ubuntu-26.04"],
    runner_name: "GitHub Actions 1",
    created_at: at(queued),
    started_at: at(start),
    completed_at: at(end),
  };
}

test("a job a rerun lists again counts once, with its ID changed or not", () => {
  const first = job(1, "Check (ubuntu-latest)", 0, 0, 10);
  const carried = { ...first };
  const rerun = job(1, "Check (ubuntu-latest)", 12, 12, 20);
  const held = distinct([first, carried, rerun]);
  assert.equal(held.length, 2);
  assert.equal(usage(held).peak, 1, "the carried copy overlaps its original exactly");
});

test("jobs of other runs with the same name and times are other jobs", () => {
  assert.equal(distinct([job(1, "PR title", 0, 0, 1), job(2, "PR title", 0, 0, 1)]).length, 2);
});

test("a job that never got a runner takes no place in the pool", () => {
  const skipped = { ...job(1, "Release archive", 0, 0, 0), runner_name: null };
  const queuedOnly = { ...job(1, "UI shard", 0, 0, 0), started_at: null, completed_at: null };
  assert.deepEqual(distinct([skipped, queuedOnly]), []);
});

test("the peak counts jobs running at the same moment, and a job ending as another starts has left", () => {
  const found = usage(distinct([job(1, "a", 0, 0, 10), job(1, "b", 0, 5, 15), job(1, "c", 0, 10, 20), job(2, "m", 0, 6, 9, true)]));
  assert.equal(found.peak, 3, "a, b and m run from 6 to 9; c starts as a ends");
  assert.equal(found.macPeak, 1);
});

test("the hours at the cap are the time CAP or more jobs ran", () => {
  const jobs = Array.from({ length: CAP }, (_, i) => job(i, "j", 0, 0, i === 0 ? 30 : 90));
  const found = usage(distinct(jobs));
  assert.equal(found.peak, CAP);
  assert.equal(found.hoursAtCap, 0.5, "all twenty run for the first 30 minutes");
  assert.equal(usage(distinct(jobs.slice(1))).hoursAtCap, 0);
});

test("Linux waits fall in the band of the jobs running when each was queued; macOS waits are left out", () => {
  const busy = Array.from({ length: 16 }, (_, i) => job(100 + i, "busy", 0, 0, 60));
  const quiet = [job(1, "q1", 70, 71, 75), job(2, "q2", 80, 82, 85)];
  const crowded = [job(3, "c1", 10, 20, 25), job(4, "c2", 10, 14, 25), job(5, "mac", 10, 40, 50, true)];
  const found = usage(distinct([...busy, ...quiet, ...crowded]));
  const band = (from: number) => found.queue.find((row) => row.from === from);
  // The sixteen busy jobs were queued as they started, into an empty pool.
  assert.equal(band(0)?.jobs, 18);
  assert.deepEqual(band(15), { from: 15, jobs: 2, p50: 4, p90: 10 });
  assert.equal(band(5)?.jobs, 0);
  assert.equal(band(20)?.jobs, 0);
  assert.equal(found.jobs, 21);
});

test("the 90th percentile is the nearest rank", () => {
  const waits = Array.from({ length: 10 }, (_, i) => job(i, "w", 0, i + 1, 100));
  // Jobs queued at 0 see 0 running: waits 1..10 minutes.
  const row = usage(distinct(waits)).queue[0];
  assert.equal(row?.p50, 5);
  assert.equal(row?.p90, 9);
});

test("counts over GitHub Free's caps are counting errors, in the report too", () => {
  const over = Array.from({ length: CAP + 1 }, (_, i) => job(i, "j", 0, 0, 10, i <= MAC_CAP));
  const found = usage(distinct(over));
  const errors = countingErrors(found);
  assert.equal(errors.length, 2, errors.join("\n"));
  assert.match(report(found, 1), /Counting error/);
  const atCaps = Array.from({ length: CAP }, (_, i) => job(i, "j", 0, 0, 10, i < MAC_CAP));
  assert.deepEqual(countingErrors(usage(distinct(atCaps))), [], "the caps themselves can be reached");
  assert.doesNotMatch(report(usage(distinct(atCaps)), 1), /Counting error/);
});

test("the report gives the peaks against their caps, the hours and every band", () => {
  const text = report(usage(distinct([job(1, "a", 0, 1, 10)])), 7);
  assert.match(text, /read the 7 completed workflow runs/);
  assert.match(text, /\| Most jobs at once \| 1 of 20 \|/);
  assert.match(text, /\| Most macOS jobs at once \| 0 of 5 \|/);
  assert.match(text, /\| 0 to 4 \| 1 \| 1\.0 min \| 1\.0 min \|/);
  assert.match(text, /\| 20 or more \| 0 \|/);
});

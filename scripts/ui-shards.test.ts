// Tests for scripts/ui-shards.ts, which splits the @ui feature files into CI's
// shards by their measured time. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { assign, defaultSeconds, hasUiTag, parseShard, readTimings, shardFiles, TIMINGS_FILE, uiFeatures } from "./ui-shards.ts";

const root = path.resolve(import.meta.dirname, "..");

/** A scratch repository holding `files` (path from its root to text). */
function scratch(files: Record<string, string>, run: (dir: string) => void): void {
  const dir = mkdtempSync(path.join(tmpdir(), "ui-shards-"));
  try {
    for (const [file, text] of Object.entries(files)) {
      mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
      writeFileSync(path.join(dir, file), text);
    }
    run(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("a shard is k/n with k from 1 to n", () => {
  assert.deepEqual(parseShard("2/3"), { index: 2, count: 3 });
  assert.deepEqual(parseShard("1/1"), { index: 1, count: 1 });
  for (const spec of ["0/3", "4/3", "3", "a/b", "1/0", " 1/3", "1/3 ", "-1/3", "1.5/3"]) {
    assert.throws(() => parseShard(spec), /LADDERBACK_UI_SHARD/, spec);
  }
});

test("a file without a time counts as the median file", () => {
  assert.equal(defaultSeconds({ a: 10, b: 300, c: 20 }), 20);
  assert.equal(defaultSeconds({ a: 10, b: 30, c: 20, d: 400 }), 25);
  assert.equal(defaultSeconds({}), 60);
});

test("the longest files go first, each to the shard with the least time", () => {
  const timings = { a: 100, b: 90, c: 50, d: 40, e: 30, f: 10 };
  // a→1, b→2, c→2 (90<100), d→1 (100<140), e→1 (140=140, the lower), f→2.
  assert.deepEqual(assign(Object.keys(timings), timings, 2), [
    ["a", "d", "e"],
    ["b", "c", "f"],
  ]);
});

test("the split balances where a split by count doesn't", () => {
  const timings: Record<string, number> = {
    long: 600,
    ...Object.fromEntries(Array.from({ length: 6 }, (_, i) => [`short${i}`, 100])),
  };
  const shards = assign(Object.keys(timings), timings, 2);
  const totals = shards.map((files) => files.reduce((sum, file) => sum + (timings[file] ?? 0), 0));
  assert.deepEqual(totals, [600, 600]);
  assert.deepEqual(shards[0], ["long"]);
});

test("every file lands in exactly one shard, whatever the order it comes in", () => {
  const files = Array.from({ length: 23 }, (_, i) => `features/f${i}.feature`);
  const timings = Object.fromEntries(files.slice(0, 15).map((file, i) => [file, (i * 37) % 200]));
  const forward = assign(files, timings, 3);
  assert.deepEqual(assign([...files].reverse(), timings, 3), forward);
  assert.deepEqual(forward.flat().sort(), [...files].sort());
  assert.deepEqual(assign([...files, "features/f0.feature"], timings, 3), forward, "a file named twice runs once");
});

test("a file the table doesn't name weighs the median, not nothing", () => {
  const timings = { a: 100, b: 100, c: 100, d: 10 };
  // `new` counts 100 and goes before `d`: a→1, b→2, c→1, new→2, d→1. At
  // nothing it would go last, after `d` had joined shard 2.
  assert.deepEqual(assign(["a", "b", "c", "d", "new"], timings, 2), [
    ["a", "c", "d"],
    ["b", "new"],
  ]);
});

test("a split needs at least one shard", () => {
  assert.throws(() => assign(["a"], {}, 0), /at least one shard/);
});

test("a feature file is a UI one when a tag line names @ui", () => {
  assert.ok(hasUiTag("@ui\nFeature: x\n"));
  assert.ok(hasUiTag("Feature: x\n\n  @e2e @ui\n  Scenario: y\n"));
  assert.ok(hasUiTag("Feature: x\n  @ui @slow\n  Scenario Outline: y\n"));
  assert.ok(!hasUiTag("Feature: x\n  @e2e\n  Scenario: y\n"));
  assert.ok(!hasUiTag("Feature: x\n  @uix\n  Scenario: y\n"));
  assert.ok(!hasUiTag("Feature: x\n  # @ui comes later\n  Scenario: the @ui runner\n"));
});

test("the shards hold the feature files with @ui scenarios and no other", () => {
  scratch(
    {
      "features/a/one.feature": "@ui\nFeature: one\n",
      "features/a/two.feature": "Feature: two\n  @ui\n  Scenario: s\n",
      "features/b/three.feature": "Feature: three\n  @e2e\n  Scenario: s\n",
      "features/b/deep/four.feature": "Feature: four\n  @ui\n  Scenario: s\n",
      [TIMINGS_FILE]: JSON.stringify({
        chromium: { "features/a/one.feature": 500, "features/a/two.feature": 10, "features/b/deep/four.feature": 10 },
      }),
    },
    (dir) => {
      assert.deepEqual(uiFeatures(dir), ["features/a/one.feature", "features/a/two.feature", "features/b/deep/four.feature"]);
      assert.deepEqual(shardFiles(dir, "chromium", "1/2"), ["features/a/one.feature"]);
      assert.deepEqual(shardFiles(dir, "chromium", "2/2"), ["features/a/two.feature", "features/b/deep/four.feature"]);
      // An engine the table doesn't name splits with every file at the fallback.
      assert.deepEqual(shardFiles(dir, "webkit", "1/2").length + shardFiles(dir, "webkit", "2/2").length, 3);
      assert.throws(() => shardFiles(dir, "chromium", "4/4"), /holds no feature file/);
    },
  );
});

test("a time that isn't a number of seconds fails the read", () => {
  for (const value of ['"60"', "-1", "null"]) {
    scratch({ [TIMINGS_FILE]: `{"chromium": {"features/a.feature": ${value}}}` }, (dir) => {
      assert.throws(() => readTimings(dir, "chromium"), /not a number of seconds/, value);
    });
  }
  scratch({ [TIMINGS_FILE]: "[]" }, (dir) => assert.throws(() => readTimings(dir, "chromium"), /object of engines/));
});

test("the checked-in table has times for every engine", () => {
  for (const engine of ["chromium", "firefox", "webkit"]) {
    assert.ok(Object.keys(readTimings(root, engine)).length > 0, `${TIMINGS_FILE} has no ${engine} times`);
  }
});

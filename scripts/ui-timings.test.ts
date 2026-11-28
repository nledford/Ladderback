// Tests for scripts/ui-timings.ts, which refreshes ui-tests/timings.json from
// the UI shards' JUnit reports. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { uiFeatures } from "./ui-shards.ts";
import { featureTitles, measure, parseJUnit, updated } from "./ui-timings.ts";

// What cucumber-js's JUnit formatter writes: a failed run hook as a testcase
// with no classname, then one testcase per scenario.
const REPORT = `<?xml version="1.0"?>
<testsuite name="cucumber-js" time="12.5" tests="3" skipped="0" failures="1" errors="0">
  <testcase name="BeforeAll hook" time="0.2"><failure/></testcase>
  <testcase classname="Sign in &amp; out" name="A person signs in" time="4.25">
  </testcase>
  <testcase classname="Sign in &amp; out" name="A person signs out" time="3.5"/>
  <testcase classname="The &quot;header&quot;" name="It shows" time="1"><system-out><![CDATA[<testcase classname="fake" time="99">]]></system-out></testcase>
</testsuite>`;

test("a report's scenarios are read with their feature's title and time, run hooks and captured output left out", () => {
  assert.deepEqual(parseJUnit(REPORT), [
    { feature: "Sign in & out", seconds: 4.25 },
    { feature: "Sign in & out", seconds: 3.5 },
    { feature: 'The "header"', seconds: 1 },
  ]);
});

test("a scenario with no time fails the read rather than counting nothing", () => {
  assert.throws(() => parseJUnit('<testcase classname="A" name="b">'), /has no time/);
  assert.throws(() => parseJUnit('<testcase classname="A" name="b" time="soon">'), /has no time/);
});

test("a `>` in a title, which the formatter leaves unescaped in an attribute, doesn't end the testcase", () => {
  assert.deepEqual(parseJUnit('<testcase classname="Width > 320 px" name="a > b" time="2.5"/>'), [
    { feature: "Width > 320 px", seconds: 2.5 },
  ]);
});

test("a file's time is the sum of its scenarios', whole seconds and at least one", () => {
  const titles = new Map([
    ["Sign in", "features/ui/sign_in.feature"],
    ["Header", "features/ui/header.feature"],
  ]);
  const { timings, unknown } = measure(
    [
      { feature: "Sign in", seconds: 4.25 },
      { feature: "Sign in", seconds: 3.5 },
      { feature: "Header", seconds: 0.1 },
      { feature: "Renamed since", seconds: 9 },
    ],
    titles,
  );
  assert.deepEqual(timings, { "features/ui/header.feature": 1, "features/ui/sign_in.feature": 8 });
  assert.deepEqual(unknown, ["Renamed since"]);
});

test("feature titles map to their files, and two files may not share one", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "ui-timings-"));
  try {
    mkdirSync(path.join(dir, "features"));
    writeFileSync(path.join(dir, "features/a.feature"), "# a comment\n@ui\nFeature: Sign in\n");
    writeFileSync(path.join(dir, "features/b.feature"), "Feature:   Header  \n");
    writeFileSync(path.join(dir, "features/c.feature"), "@ui\nFeature: Sign in\n");
    writeFileSync(path.join(dir, "features/d.feature"), "@ui\n");
    assert.deepEqual(
      featureTitles(dir, ["features/a.feature", "features/b.feature"]),
      new Map([
        ["Sign in", "features/a.feature"],
        ["Header", "features/b.feature"],
      ]),
    );
    assert.throws(() => featureTitles(dir, ["features/a.feature", "features/c.feature"]), /share the title "Sign in"/);
    assert.throws(() => featureTitles(dir, ["features/d.feature"]), /no Feature: line/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a refresh replaces one engine's table and keeps the others", () => {
  const before = JSON.stringify({ webkit: { "features/x.feature": 5 }, chromium: { "features/old.feature": 9 } });
  const after = updated(before, "chromium", { "features/new.feature": 3 });
  assert.deepEqual(JSON.parse(after), { chromium: { "features/new.feature": 3 }, webkit: { "features/x.feature": 5 } });
  assert.deepEqual(Object.keys(JSON.parse(after)), ["chromium", "webkit"]);
  assert.ok(after.endsWith("}\n"));
  assert.throws(() => updated("[]", "chromium", {}), /object of engines/);
});

test("every @ui feature file has a title of its own, so a report can time it", () => {
  const root = path.resolve(import.meta.dirname, "..");
  const files = uiFeatures(root);
  assert.equal(featureTitles(root, files).size, files.length);
});

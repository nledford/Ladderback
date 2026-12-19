import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "..", ".github", "actions", "report-nightly-failure", "should-report.sh");

function report(results: string[], includeCanceled: boolean) {
  return spawnSync("bash", [script, JSON.stringify(results), String(includeCanceled)], { encoding: "utf8" });
}

test("scheduled failures and cancellations need a report, not successes or intentional skips", () => {
  for (const results of [["failure"], ["cancelled"], ["success", "skipped", "cancelled"]]) {
    const result = report(results, true);
    assert.equal(result.status, 0);
    assert.equal(result.stdout.trim(), "true");
  }
  for (const results of [["success"], ["skipped"], ["success", "skipped"]]) {
    const result = report(results, true);
    assert.equal(result.status, 0);
    assert.equal(result.stdout.trim(), "false");
  }
});

test("manual mutation runs report failures but not cancellations", () => {
  assert.equal(report(["failure", "skipped"], false).stdout.trim(), "true");
  assert.equal(report(["cancelled", "skipped"], false).stdout.trim(), "false");
});

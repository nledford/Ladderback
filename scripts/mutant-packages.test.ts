// Tests for scripts/mutant-packages.sh, which checks the crates a manual full
// mutation run is given (ci.yml's `packages` input) against this workspace's
// packages. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "mutant-packages.sh");

function check(...args: string[]) {
  const result = spawnSync("bash", [script, ...args], { encoding: "utf8" });
  return { status: result.status, flags: result.stdout, why: result.stderr.trim() };
}

test("workspace packages become cargo-mutants' flags, whatever the spaces between them", () => {
  assert.deepEqual(check("store"), { status: 0, flags: "--package store\n", why: "" });
  assert.equal(check("  store \t engine\n").flags, "--package store --package engine\n");
});

test("a name that is no workspace package is refused, and nothing is printed", () => {
  for (const input of ["stor", "store;rm", "--all", "store --workspace", "*", "store$(id)", "Store"]) {
    const result = check(input);
    assert.equal(result.status, 1, input);
    assert.equal(result.flags, "", input);
    assert.match(result.why, /is not a package of this workspace/, input);
  }
  assert.equal(check("store engin").why.startsWith("'engin' is not a package"), true);
});

test("an empty input, or a name given twice, is refused", () => {
  for (const input of ["", "   "]) {
    const result = check(input);
    assert.equal(result.status, 1);
    assert.equal(result.flags, "");
    assert.match(result.why, /^no package named/);
  }
  assert.deepEqual(check("store store"), { status: 1, flags: "", why: "'store' is named twice" });
});

test("anything but one argument is refused", () => {
  assert.equal(check().status, 2);
  assert.equal(check("store", "engine").status, 2);
});

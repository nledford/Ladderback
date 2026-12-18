// Tests for scripts/plan-mutant-shards.sh, which ci.yml's `mutants-plan` job
// runs on what `just mutants … --list` prints to plan a pull request's
// mutation shards. `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "plan-mutant-shards.sh");

// `count` lines as `cargo mutants --list` prints them.
const list = (count: number) =>
  Array.from({ length: count }, (_, i) => `crates/app/src/leases.rs:${i + 1}:5: replace > with >= in report_plan\n`).join("");

function plan(input: string, ...args: string[]) {
  const result = spawnSync("bash", [script, ...args], { input, encoding: "utf8" });
  const count = /^mutant-shard-count=(\d+)$/m.exec(result.stdout)?.[1];
  return {
    status: result.status,
    count: count === undefined ? undefined : Number(count),
    shards: /^mutant-shards=(.*)$/m.exec(result.stdout)?.[1],
    why: result.stderr.trim(),
  };
}

test("one shard per 25 mutants, rounded up, and one when there are none", () => {
  for (const [mutants, shards] of [
    [0, 1],
    [1, 1],
    [25, 1],
    [26, 2],
    [200, 8],
  ] as const) {
    const result = plan(list(mutants));
    assert.equal(result.status, 0, result.why);
    assert.equal(result.count, shards, `${mutants} mutants`);
    assert.equal(result.why, `${mutants} mutants, so ${shards} shard(s) of up to 25 each`);
  }
});

test("the list of shards matches the count", () => {
  assert.equal(plan(list(0)).shards, "[0]");
  assert.equal(plan(list(51)).shards, "[0,1,2]");
  assert.equal(plan(list(200)).shards, "[0,1,2,3,4,5,6,7]");
});

test("more mutants than eight shards hold plans none and says to split the pull request", () => {
  const result = plan(list(201));
  assert.equal(result.status, 1);
  assert.equal(result.count, undefined);
  assert.equal(result.shards, undefined);
  assert.equal(
    result.why,
    "201 mutants need 9 shards of 25, more than a pull request's 8, which would run out of time: split the pull request into smaller ones.",
  );
});

test("only mutant lines count, not what else `just mutants` prints", () => {
  const input = `Joining the gate, so mutated whole: --package lifeline\n\n${list(26)}crates/app/src/x.rs: not a mutant\n`;
  assert.equal(plan(input).count, 2);
});

test("arguments are refused", () => {
  const result = plan(list(1), "origin/main");
  assert.equal(result.status, 2);
  assert.equal(result.count, undefined);
});

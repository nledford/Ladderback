// Tests for scripts/plan-mutant-shards.sh, which mutants.yml's `mutants-plan` job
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

test("one shard per 50 mutants, rounded up, and one when there are none", () => {
  for (const [mutants, shards] of [
    [0, 1],
    [1, 1],
    [50, 1],
    [51, 2],
    [200, 4],
  ] as const) {
    const result = plan(list(mutants));
    assert.equal(result.status, 0, result.why);
    assert.equal(result.count, shards, `${mutants} mutants`);
    assert.equal(result.why, `${mutants} mutants, so ${shards} shard(s) of up to 50 each`);
  }
});

test("the list of shards matches the count", () => {
  assert.equal(plan(list(0)).shards, "[0]");
  assert.equal(plan(list(101)).shards, "[0,1,2]");
  assert.equal(plan(list(200)).shards, "[0,1,2,3]");
});

test("more mutants than four shards hold plans none, says to split the pull request, and shows where they are", () => {
  const input = list(150) + list(51).replaceAll("app/src/leases.rs", "domain/src/plan.rs");
  const result = plan(input, "origin/release");
  assert.equal(result.status, 1);
  assert.equal(result.count, undefined);
  assert.equal(result.shards, undefined);
  assert.deepEqual(
    result.why.split("\n").map((line) => line.trim()),
    [
      "201 mutants need 5 shards of 50, more than a pull request's 4, too large a change to review in one piece: split the pull request into smaller ones.",
      "The mutants of each file:",
      "150 crates/app/src/leases.rs",
      "51 crates/domain/src/plan.rs",
      "`just mutants origin/release --list` lists them.",
    ],
  );
  assert.match(plan(list(201)).why, /`just mutants origin\/main --list` lists them\.$/, "origin/main by default");
});

test("a refused list that mutates a joining crate whole names that crate's route, not a split", () => {
  const result = plan(`Joining the gate, so mutated whole: --package store\n${list(201)}`);
  assert.equal(result.status, 1);
  assert.equal(result.count, undefined);
  assert.match(
    result.why.split("\n")[0] ?? "",
    /^201 mutants need 5 shards .* a manual run of CI on main given its name in `packages`/,
  );
  assert.doesNotMatch(result.why, /split/);
});

test("only mutant lines count, not what else `just mutants` prints", () => {
  const input = `Joining the gate, so mutated whole: --package lifeline\n\n${list(50)}crates/app/src/x.rs: not a mutant\n`;
  const result = plan(input);
  assert.equal(result.count, 1, result.why);
  assert.equal(result.why, "50 mutants, so 1 shard(s) of up to 50 each");
});

test("a list with lines but no mutant in the expected format fails, naming the cargo-mutants version", () => {
  const result = plan("crates/app/src/leases.rs line 3 col 5: replace > with >=\nanother line\n");
  assert.equal(result.status, 1);
  assert.equal(result.count, undefined);
  assert.match(result.why, /^none of the 2 lines listed is a mutant as cargo-mutants \d+\.\d+\.\d+ prints them/);
  assert.match(result.why, /`cargo_mutants_version`/);
  assert.equal(plan("\n  \n").count, 1, "blank lines are an empty list");
});

test("more than one argument is refused", () => {
  const result = plan(list(1), "origin/main", "extra");
  assert.equal(result.status, 2);
  assert.equal(result.count, undefined);
});

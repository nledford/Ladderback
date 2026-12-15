// Tests for the red-first check's plan (scripts/red-first.ts `--plan`), which
// tells red-first.yml whether the test: commit needs browsers. `just lint`
// runs them with `node --test`.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { gitEnv } from "./git-env.ts";
import { needsBrowsers, parseScenarios, runTests } from "./red-first.ts";

const plain = `Feature: Shifts

  Scenario: A shift starts
    Given a shift
    Then it starts
`;

const e2e = `@e2e
Feature: The binary

  Scenario: The daemon starts
    When the daemon starts
    Then it listens
`;

const ui = `@ui
Feature: The board

  Scenario: The board shows a shift
    Given a shift
    Then the board shows it
`;

/** Whether the change from the files in `before` to those in `after` needs browsers. */
const plan = (before: Record<string, string>, after: Record<string, string>): boolean =>
  needsBrowsers(parseScenarios(Object.entries(before)), parseScenarios(Object.entries(after)));

test("a commit that adds untagged or @e2e scenarios needs no browsers", () => {
  assert.equal(plan({}, { "features/shifts.feature": plain, "features/binary.feature": e2e }), false);
});

test("a commit that adds them beside an unchanged @ui scenario needs no browsers", () => {
  assert.equal(plan({ "features/board.feature": ui }, { "features/board.feature": ui, "features/shifts.feature": plain }), false);
});

test("a commit that adds an @ui scenario needs browsers", () => {
  assert.equal(plan({ "features/shifts.feature": plain }, { "features/shifts.feature": plain, "features/board.feature": ui }), true);
});

test("an @ui scenario inherits its tag from its rule", () => {
  const rule =
    "Feature: The board\n\n  @ui\n  Rule: It shows shifts\n\n    Scenario: The board shows a shift\n      Then the board shows it\n";
  assert.equal(plan({}, { "features/board.feature": rule }), true);
});

test("a commit that changes an @ui scenario's steps needs browsers", () => {
  const changed = ui.replace("Then the board shows it", "Then the board shows it first");
  assert.equal(plan({ "features/board.feature": ui }, { "features/board.feature": changed }), true);
});

test("a commit that tags a scenario @ui needs browsers", () => {
  assert.equal(plan({ "features/board.feature": ui.replace("@ui\n", "") }, { "features/board.feature": ui }), true);
});

test("a commit that changes only an untagged scenario, or removes an @ui one, needs no browsers", () => {
  const changed = plain.replace("Then it starts", "Then it starts on time");
  assert.equal(
    plan({ "features/shifts.feature": plain, "features/board.feature": ui }, { "features/shifts.feature": changed }),
    false,
  );
});

test("--plan prints whether the first commit after the base needs browsers", () => {
  const dir = mkdtempSync(join(tmpdir(), "red-first-plan-"));
  try {
    const git = (...args: string[]) =>
      execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args], {
        cwd: dir,
        env: gitEnv(),
        encoding: "utf8",
      });
    const commit = (file: string, content: string, message: string) => {
      writeFileSync(join(dir, file), content);
      git("add", ".");
      git("commit", "--quiet", "-m", message);
    };
    const planAt = () =>
      execFileSync(process.execPath, [join(import.meta.dirname, "red-first.ts"), "--plan", "base"], {
        cwd: dir,
        env: gitEnv(),
        encoding: "utf8",
      });
    git("init", "--quiet", "--initial-branch=main");
    mkdirSync(join(dir, "features"));
    commit("features/shifts.feature", plain, "chore: base");
    git("branch", "base");
    commit("features/binary.feature", e2e, "test: the daemon starts");
    commit("features/board.feature", ui, "feat: the board");
    assert.equal(planAt(), "browsers=false\n");
    git("reset", "--quiet", "--hard", "base");
    commit("features/board.feature", ui, "test: the board shows a shift");
    assert.equal(planAt(), "browsers=true\n");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("an ignored test is not one the check runs", () => {
  const listed = "tests::a_new_test: test\ntests::guard_entry: test\ntests::a_bench: benchmark\n\n2 tests, 1 benchmark\n";
  const ignored = "tests::guard_entry: test\n";
  assert.deepEqual(runTests(listed, ignored), ["tests::a_new_test"]);
  assert.deepEqual(runTests(listed, ""), ["tests::a_new_test", "tests::guard_entry"]);
});

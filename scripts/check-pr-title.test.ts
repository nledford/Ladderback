// Tests for the pull request title check (scripts/check-pr-title.ts).
// `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { test } from "node:test";
import { problems } from "./check-pr-title.ts";

test("a Conventional Commit for users passes", () => {
  assert.deepEqual(problems("feat: translate the start page into Japanese"), []);
  assert.deepEqual(problems("fix(store)!: keep the log writable"), []);
});

test("a stack named in the title is refused, in any case, since the title becomes the changelog line", () => {
  for (const title of [
    "feat: translate the start page into Japanese (stacked on #2121)",
    "feat: the next hub shows the statement (Stacked on #2144)",
    "fix: stacked on #12, keep the hold",
  ]) {
    assert.equal(problems(title).length, 1, title);
    assert.match(problems(title)[0] ?? "", /stacked on #N/);
  }
});

test("the word stacked alone is not a stack's name", () => {
  assert.deepEqual(problems("fix(web): keep stacked dialogs in focus order"), []);
});

test("a trailing pull request number is still refused", () => {
  assert.equal(problems("fix: keep the hold (#12)").length, 1);
});

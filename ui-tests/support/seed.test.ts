// The check that a text holds the hub's recovery seed (support/seed.ts) finds
// it in each shape a leak would take, and not in a text without it.
//
// `just test-ui <engine>` runs it with `node --test`, before the scenarios,
// with the tooling's browser tests.

import assert from "node:assert/strict";
import { test } from "node:test";

import { holdsSeed } from "./seed.ts";

const SEED = "0123456789ABCDEFGHJKMNPQRSTVWXYZ0123456789ABCDEFGHJK";
const GROUPS = SEED.match(/.{4}/g) ?? [];
const HEX = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

test("the seed's 13 groups make up its 52 characters", () => {
  assert.equal(GROUPS.length, 13);
  assert.equal(GROUPS.join(""), SEED);
});

for (const [shape, text] of [
  ["with hyphens", GROUPS.join("-")],
  ["with no separator", SEED],
  ["with spaces", GROUPS.join(" ")],
  ["in small letters", GROUPS.join("-").toLowerCase()],
  ["as a JSON array of its groups", JSON.stringify({ groups: GROUPS })],
  ["as Rust's debug output", `KitDto { groups: [${GROUPS.map((group) => `"${group}"`).join(", ")}] }`],
  ["as two groups in a row", `log: ${GROUPS[5]} ${GROUPS[6]}.`],
  ["as two groups in a row in small letters", `log: ${GROUPS[5]?.toLowerCase()}_${GROUPS[6]?.toLowerCase()}`],
  ["as hex", `seed=${HEX}`],
  ["as hex in capitals", `seed=${HEX.toUpperCase()}`],
] as const) {
  test(`the seed ${shape} is found`, () => {
    assert.ok(holdsSeed(text, SEED, HEX));
  });
}

test("one group alone, or groups apart, is not the seed", () => {
  assert.ok(!holdsSeed(`Group 6 of 13: ${GROUPS[5]}. Then ${GROUPS[7]}.`, SEED, HEX));
  assert.ok(!holdsSeed("The Recovery Kit is waiting.", SEED, HEX));
});

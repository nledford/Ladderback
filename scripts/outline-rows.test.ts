// Tests for the journey lint's cap on the rows of an `@ui` outline
// (ui-tests/scripts/outline-rows.ts; development.md §13.2, decision 181).
// `just lint` runs them with `node --test`.

import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_UI_ROWS, oversizedOutlines } from "../ui-tests/scripts/outline-rows.ts";

/** An outline with `rows` rows in one table, `above` the lines just above its
 *  `Examples:`. */
function outline(rows: number, above: string[] = []): string[] {
  return [
    '  Scenario Outline: The "<demo>" demo',
    '    When I open the "<demo>" demo',
    "",
    ...above,
    "    Examples:",
    "      | demo |",
    ...Array.from({ length: rows }, (_, row) => `      | Demo ${row} |`),
  ];
}

/** The lines `oversizedOutlines` reports in a feature of `body`'s lines,
 *  each with its outline's rows. Line 1 is the tag, line 2 the feature. */
function found(body: string[], tag = "@ui"): string[] {
  const feature = [tag, "Feature: A page", "", ...body].join("\n");
  return oversizedOutlines(feature).map(({ line, rows }) => `${line} ${rows}`);
}

test("the cap is six rows", () => {
  assert.equal(MAX_UI_ROWS, 6);
});

test("an @ui outline at the cap passes", () => {
  assert.deepEqual(found(outline(MAX_UI_ROWS)), []);
});

test("an @ui outline over the cap is reported at its Examples", () => {
  assert.deepEqual(found(outline(MAX_UI_ROWS + 1)), ["7 7"]);
});

test("an outline outside @ui has no cap", () => {
  assert.deepEqual(found(outline(40), ""), []);
  assert.deepEqual(found(outline(40), "@e2e"), []);
});

test("@ui on the outline or on its Examples puts it under the cap", () => {
  const [first, ...rest] = outline(MAX_UI_ROWS + 1);
  assert.deepEqual(found(["  @ui", first ?? "", ...rest], ""), ["8 7"]);
  assert.deepEqual(found(outline(MAX_UI_ROWS + 1, ["    @ui"]), ""), ["8 7"]);
});

test("@ui on a rule puts its outlines under the cap", () => {
  assert.deepEqual(found(["  @ui", "  Rule: A rule", "", ...outline(MAX_UI_ROWS + 1)], ""), ["10 7"]);
});

test("the rows of every table of an outline count together", () => {
  const body = [...outline(4), "", "    Examples:", "      | demo |", "      | Demo 4 |", "      | Demo 5 |", "      | Demo 6 |"];
  assert.deepEqual(found(body), ["7 7", "14 7"]);
});

test("each outline has its own count", () => {
  assert.deepEqual(found([...outline(4), "", ...outline(4)]), []);
});

test("a comment naming the browser axis just above the Examples lets it pass", () => {
  assert.deepEqual(found(outline(9, ["    # Browser axis: width; each row is a breakpoint of the header."])), []);
  assert.deepEqual(found(outline(9, ["    # Browser axis: forced colors, direction; the rows cross both."])), []);
});

test("the comment may sit above the Examples' tags", () => {
  assert.deepEqual(found(outline(9, ["    # Browser axis: component; one row a demo.", "    @slow"])), []);
});

test("an axis comment covers only the table it is above", () => {
  const body = [
    ...outline(4, ["    # Browser axis: text size; each row is a size."]),
    "",
    "    Examples:",
    "      | demo |",
    "      | Demo 4 |",
    "      | Demo 5 |",
    "      | Demo 6 |",
  ];
  assert.deepEqual(found(body), ["15 7"]);
});

test("a comment with a blank line before the Examples doesn't count", () => {
  assert.deepEqual(found(outline(9, ["    # Browser axis: width; each row is a breakpoint.", ""])), ["9 9"]);
});

test("a comment naming no browser axis doesn't count", () => {
  assert.deepEqual(found(outline(9, ["    # Each row is a different message."])), ["8 9"]);
  assert.deepEqual(found(outline(9, ["    # Browser axis: wording; each row is a message."])), ["8 9"]);
  assert.deepEqual(found(outline(9, ["    # Browser axis: width and wording; each row is a message."])), ["8 9"]);
});

test("an axis comment without its reason doesn't count", () => {
  assert.deepEqual(found(outline(9, ["    # Browser axis: width"])), ["8 9"]);
  assert.deepEqual(found(outline(9, ["    # Browser axis: width;"])), ["8 9"]);
});

test("comments and blank lines inside a table aren't rows, and the rows after them count", () => {
  const more = (rows: number) => Array.from({ length: rows }, (_, row) => `      | More ${row} |`);
  assert.deepEqual(found([...outline(3), "      # More rows.", "", ...more(MAX_UI_ROWS - 3)]), []);
  assert.deepEqual(found([...outline(3), "      # More rows.", "", ...more(MAX_UI_ROWS - 2)]), ["7 7"]);
});

test("an outline written with any scenario keyword is under the cap", () => {
  const [, ...rest] = outline(MAX_UI_ROWS + 1);
  for (const keyword of ["Scenario", "Example", "Scenario Template"])
    assert.deepEqual(found([`  ${keyword}: The "<demo>" demo`, ...rest]), ["7 7"], keyword);
  const scenarios = outline(MAX_UI_ROWS + 1).map((line) => line.replace("Examples:", "Scenarios:"));
  assert.deepEqual(found(scenarios), ["7 7"]);
});

test("a description under the Examples doesn't end its table", () => {
  const [first, second, blank, , ...table] = outline(MAX_UI_ROWS + 1);
  const body = [first ?? "", second ?? "", blank ?? "", "    Examples: demos", "      Each row is a demo.", ...table];
  assert.deepEqual(found(body), ["7 7"]);
});

test("what a doc string holds is no Gherkin", () => {
  for (const fence of ['"""', "```"]) {
    const [first, , ...rest] = outline(MAX_UI_ROWS + 1);
    const quoted = [
      "    When I paste",
      `      ${fence}`,
      "      Feature: quoted",
      "      Scenario: quoted",
      "      | not a row |",
      `      ${fence}`,
    ];
    assert.deepEqual(found([first ?? "", ...quoted, ...rest]), ["12 7"], fence);
  }
});

test("a feature with Windows line endings is read the same", () => {
  const feature = ["@ui", "Feature: A page", "", ...outline(MAX_UI_ROWS + 1)].join("\r\n");
  assert.deepEqual(oversizedOutlines(feature), [{ line: 7, rows: MAX_UI_ROWS + 1 }]);
});

test("only the tag @ui itself puts an outline under the cap", () => {
  for (const tag of ["@uiless", "@ui-only"]) assert.deepEqual(found(outline(MAX_UI_ROWS + 1), tag), [], tag);
});

test("tags belong to the element right after them", () => {
  assert.deepEqual(found([...outline(1, ["    @ui"]), "", ...outline(MAX_UI_ROWS + 1)], ""), []);
});

test("an outline ends where the next scenario starts", () => {
  assert.deepEqual(found([...outline(MAX_UI_ROWS + 1), "", ...outline(1)]), ["7 7"]);
  assert.deepEqual(found([...outline(MAX_UI_ROWS), "", "  Scenario: Another", "    Given these:", "      | a |", "      | b |"]), []);
});

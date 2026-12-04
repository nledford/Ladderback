// Steps of a run's Log on a machine's page on the hub
// (features/ui/machine_page.feature; §16, decision 204, point 7): the hub's
// answer to the page's read of a run's log, as a Given sets it, in place of
// a machine connected to the hub, and the section below the operations'
// table that shows the log: its heading, its lines, and that it never
// widens the table. Every other request reaches the hub.

import assert from "node:assert/strict";

import { type DataTable, Given, Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { focusComesTo, journey, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";

const LOG = "**/api/v1/hub/machines/*/operations/*/log**";

// The lines of the run, newest first, each numbered within the run.
const LINES = ["operation demo-home ended: failed", "demo-home: a file changed", "operation demo-home started"].map(
  (message, index, all) => ({
    at: `2026-11-15T09:00:0${all.length - index}.250Z`,
    level: "info",
    source: "ladderback::backup",
    message,
    number: all.length - index,
  }),
);

/** The page of `LINES` below the line numbered `before`, `size` lines long,
 *  as the hub answers it. */
function page(before: number | null, size: number): Record<string, unknown> {
  const below = LINES.filter((line) => before === null || line.number < before);
  const lines = below.slice(0, size);
  const last = lines.at(-1);
  const next = below.length > size && last !== undefined ? { next: last.number } : {};
  return { lines, ...next, "let-go": 0, lost: 0, written: LINES.length };
}

/** The `before` of the read `url` asks for, or `null` for the newest page. */
function before(url: string): number | null {
  const asked = new URL(url).searchParams.get("before");
  return asked === null ? null : Number(asked);
}

// The machine answers the hub's reads of the run's log, `size` lines a page.
Given("the machine answers the hub's reads of a run's log {int} lines a page", function (this: BrowserWorld, size: number) {
  this.contextRoutes.push(async (context) => {
    await context.route(LOG, (route) => route.fulfill({ json: page(before(route.request().url()), size) }));
  });
});

// The machine doesn't answer the hub's first read of the run's log in time
// (504 run-log-no-answer), and answers each read after it, a page of 10.
Given("the machine gives no answer to the hub's first read of a run's log", function (this: BrowserWorld) {
  let reads = 0;
  this.contextRoutes.push(async (context) => {
    await context.route(LOG, (route) => {
      reads += 1;
      if (reads === 1) {
        return route.fulfill({
          status: 504,
          contentType: "application/json",
          body: JSON.stringify({ code: "run-log-no-answer" }),
        });
      }
      return route.fulfill({ json: page(before(route.request().url()), 10) });
    });
  });
});

// The run numbered 40 lines and keeps none of them: 30 days after it ended.
Given("every line of the machine's run is gone", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route(LOG, (route) => route.fulfill({ json: { lines: [], "let-go": 40, lost: 0, written: 40 } }));
  });
});

// The section's heading names the run by when it ended, in words that
// change with the time the scenario runs: it is found by the words before.
const LOG_NAME = /^Log of the run that ended /;

// The bidi isolation marks around a message's placeables, which a reader
// never hears.
const ISOLATION_MARKS = /[\u2066-\u2069]/g;

/** The table of the open run's lines, named by the section's heading. */
function logTable(world: BrowserWorld): Locator {
  return world.page.getByRole("table", { name: LOG_NAME });
}

/** The messages the run's log lists, from the top, or what it found in
 *  their place, so a poll keeps asking until the lines come. */
async function messages(world: BrowserWorld): Promise<string[] | string> {
  const found = logTable(world);
  if ((await found.count()) !== 1) return "no log of a run shows";
  const headers = (await found.getByRole("columnheader").allTextContents()).map((text) => text.trim());
  const column = headers.findIndex((header) => header.startsWith("Message"));
  if (column === -1) return `the log has no column "Message" (its headers: ${headers.join(", ")})`;
  const shown: string[] = [];
  for (const row of await found.getByRole("row").all()) {
    const cells = await row.getByRole("cell").or(row.getByRole("rowheader")).allTextContents();
    if (cells.length === 0) continue;
    shown.push((cells[column] ?? "").replace(ISOLATION_MARKS, "").trim());
  }
  return shown;
}

Then("the log of the run lists, from the top, the messages:", async function (this: BrowserWorld, expected: DataTable) {
  const listed = expected.raw().map(([message]) => message);
  await expect.poll(() => messages(this)).toEqual(listed);
});

Then("focus is on the heading of the run's log", async function (this: BrowserWorld) {
  await focusComesTo(this.page, journey(this.page).byRole("heading", { name: LOG_NAME }), "the heading of the run's log");
});

Then("the page shows no log of a run", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("heading", { name: LOG_NAME })).toHaveCount(0);
});

Then("the page shows one log of a run", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("heading", { name: LOG_NAME })).toHaveCount(1);
});

// The runs' Log buttons share their name, so a step tells them apart by
// their place in the table, from the top.
const ORDINALS: Record<string, number> = { first: 0, second: 1 };

function nthButton(world: BrowserWorld, ordinal: string, name: string): Locator {
  const index = ORDINALS[ordinal];
  assert.ok(index !== undefined, `"${ordinal}" is not a place this step knows`);
  return journey(world.page)
    .byRole("button", { name: namePattern(name) })
    .nth(index);
}

When(
  /^I press (Tab|Shift\+Tab) until focus is on the (first|second) button "([^"]+)"$/,
  async function (this: BrowserWorld, key: string, ordinal: string, name: string) {
    const target = nthButton(this, ordinal, name);
    await target.waitFor({ state: "attached", timeout: patienceMs() });
    await pressUntilFocused(this.page, key, target, `the ${ordinal} button "${name}"`);
  },
);

Then(
  /^the (first|second) button "([^"]+)" is (expanded|collapsed)$/,
  async function (this: BrowserWorld, ordinal: string, name: string, state: string) {
    await expect(nthButton(this, ordinal, name)).toHaveAttribute("aria-expanded", state === "expanded" ? "true" : "false");
  },
);

// How wide each table was when noted, by its name.
const noted = new WeakMap<BrowserWorld, Map<string, number>>();

async function widthOf(world: BrowserWorld, name: string): Promise<number> {
  const table = world.page.getByRole("table", { name: namePattern(name) });
  await expect(table).toHaveCount(1);
  const box = await table.boundingBox();
  assert.ok(box !== null, `the table "${name}" is not drawn`);
  return box.width;
}

When("I note how wide the table {string} is", async function (this: BrowserWorld, name: string) {
  const widths = noted.get(this) ?? new Map<string, number>();
  widths.set(name, await widthOf(this, name));
  noted.set(this, widths);
});

// A table's width comes from its frame and its columns, never from what a
// run's log holds: drawn again, it is as wide as it was, to the pixel.
Then("the table {string} is no wider than it was", async function (this: BrowserWorld, name: string) {
  const was = noted.get(this)?.get(name);
  assert.ok(was !== undefined, `the table "${name}" was not noted`);
  assert.ok((await widthOf(this, name)) <= was + 1, `the table "${name}" grew wider than its ${Math.round(was)}px`);
});

// The table's frame, the region that scrolls it sideways, stays inside the
// page's main content, and the page itself never scrolls sideways.
Then("the table {string} is no wider than the page's content", async function (this: BrowserWorld, name: string) {
  const frame = this.page.getByRole("region", { name: namePattern(name) });
  await expect(frame).toHaveCount(1);
  const fits = await frame.evaluate((frame) => {
    const main = frame.closest("main");
    if (main === null) return "the table is not in the main content";
    const [own, room] = [frame.getBoundingClientRect(), main.getBoundingClientRect()];
    if (own.left < room.left - 1 || own.right > room.right + 1) {
      return `its frame runs ${Math.round(own.left)}-${Math.round(own.right)}px, past the content's ${Math.round(room.left)}-${Math.round(room.right)}px`;
    }
    const root = document.documentElement;
    if (root.scrollWidth > root.clientWidth + 1) return `the page is ${root.scrollWidth}px wide in a ${root.clientWidth}px window`;
    return "fits";
  });
  assert.equal(fits, "fits", `the table "${name}" is wider than the page's content`);
});

// The column's header comes into the window by scrolling the log's own
// frame alone: the page stays where it was sideways. Its start shows, not
// under the pinned row headers, with at least the narrower of the column
// and two fifths of the window before the last twentieth of it, the room a
// wider font would take.
Then(
  "the column {string} of the run's log comes into the window without the page scrolling sideways",
  async function (this: BrowserWorld, column: string) {
    const header = logTable(this).locator("thead th").filter({ hasText: column }).first();
    await expect(header).toHaveCount(1);
    const where = await header.evaluate((header) => {
      header.scrollIntoView({ block: "nearest", inline: "nearest" });
      const box = header.getBoundingClientRect();
      const root = document.documentElement;
      const atStart = document.elementFromPoint(box.left + 4, box.top + box.height / 2);
      return {
        start: box.left,
        end: box.right,
        window: root.clientWidth,
        scrolled: window.scrollX,
        page: root.scrollWidth,
        seen: atStart !== null && header.contains(atStart),
      };
    });
    assert.equal(where.scrolled, 0, "the page scrolled sideways to show the column");
    assert.ok(where.page <= where.window + 1, `the page is ${where.page}px wide in a ${where.window}px window`);
    assert.ok(where.start >= 0, `the column "${column}" starts ${Math.round(where.start)}px before the window`);
    assert.ok(where.seen, `the start of the column "${column}" is under something else`);
    const room = Math.min(where.end, where.window * 0.95) - where.start;
    const needed = Math.min(where.end - where.start, where.window * 0.4);
    assert.ok(
      room >= needed,
      `the column "${column}" shows ${Math.round(room)}px of the ${Math.round(needed)}px it needs (${Math.round(where.start)}-${Math.round(where.end)}px of a ${where.window}px window)`,
    );
  },
);

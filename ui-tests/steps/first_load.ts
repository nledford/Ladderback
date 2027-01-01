// Journey steps for a page's first load (technical design §4.5, the
// skeleton's caller): while the daemon's first answer is on its way, the page
// says the wait in words just before the region it fills, outside it, and
// the region is busy and shows the still shape of what is coming. A skeleton
// is hidden from a screen reader and has no role, so it is found by its class
// inside the busy region, which has no role or name either: it is found by
// the attribute that makes it busy, as the gallery's skeleton steps do. The
// words are found by their text.

import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

import { Given, Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import type { BrowserWorld } from "../support/world.ts";

// A pixel of rounding between skeletons laid out side by side.
const ROUNDING_PX = 1;

interface Box {
  top: number;
  height: number;
}

/** The main content's one busy region in view, once it shows skeletons that
 *  a screen reader skips. */
async function busyRegion(world: BrowserWorld): Promise<Locator> {
  const busy = world.page.getByRole("main").locator('[aria-busy="true"]:visible');
  await expect(busy).toHaveCount(1);
  const skeletons = busy.locator(".skeleton");
  assert.ok((await skeletons.count()) > 0, "the busy region shows no skeleton");
  for (const skeleton of await skeletons.all()) {
    await expect(skeleton).toHaveAttribute("aria-hidden", "true");
  }
  return busy;
}

/** Asserts `words`, the one visible run of them in `scope`, stand just
 *  before a busy region and outside it, where a screen reader reads them:
 *  ARIA lets assistive technology leave a busy region's content unread until
 *  it stops being busy (§4.5, the skeleton's caller). "Just before" is the
 *  next element after the words' line, the innermost element around them
 *  with anything after it. */
export async function saidJustBeforeBusy(scope: Locator, words: string): Promise<void> {
  const said = scope.getByText(words, { exact: true });
  await expect(said).toBeVisible();
  const placed = await said.evaluate((element) => {
    let line: Element | null = element;
    while (line && !line.nextElementSibling) {
      line = line.parentElement;
    }
    return {
      insideBusy: element.closest('[aria-busy="true"]') !== null,
      hidden: element.closest('[aria-hidden="true"]') !== null,
      beforeBusy: line?.nextElementSibling?.getAttribute("aria-busy") === "true",
    };
  });
  assert.deepEqual(
    placed,
    { insideBusy: false, hidden: false, beforeBusy: true },
    `"${words}" isn't just before a busy region, outside it, where a screen reader reads it`,
  );
}

/** The region's skeletons line by line, top to bottom: those that stand
 *  side by side share a line. `of` picks what counts as one: a skeleton,
 *  or each bar of one, a line of text each. */
async function linesOf(busy: Locator, of = ".skeleton"): Promise<Box[][]> {
  const boxes: Box[] = await busy.locator(of).evaluateAll((all) =>
    all.map((skeleton) => {
      const { top, height } = skeleton.getBoundingClientRect();
      return { top, height };
    }),
  );
  const lines: Box[][] = [];
  for (const box of boxes.sort((a, b) => a.top - b.top)) {
    const line = lines.at(-1);
    const first = line?.at(0);
    if (line && first && Math.abs(first.top - box.top) <= ROUNDING_PX) {
      line.push(box);
    } else {
      lines.push([box]);
    }
  }
  return lines;
}

// A table's shape: its header, then its rows, each a skeleton per column.
Then(
  "a region of the page is busy and shows the still shape of a table, its header and {int} rows of {int} columns",
  async function (this: BrowserWorld, rows: number, columns: number) {
    const lines = await linesOf(await busyRegion(this));
    assert.equal(lines.length, rows + 1, `the skeleton has ${lines.length} lines, not a header and ${rows} rows`);
    for (const [index, line] of lines.entries()) {
      assert.equal(line.length, columns, `line ${index + 1} of the skeleton has ${line.length} columns, not ${columns}`);
    }
  },
);

// A form's shape: each field a label above its box, which is taller than the
// label's line, then the button below them.
Then(
  "a region of the page is busy and shows the still shape of a form, {int} field(s) and its button",
  async function (this: BrowserWorld, fields: number) {
    const lines = await linesOf(await busyRegion(this));
    assert.equal(lines.length, fields * 2 + 1, `the skeleton has ${lines.length} lines, not ${fields} fields and a button`);
    assert.ok(
      lines.every((line) => line.length === 1),
      "a form's skeleton stands one part to a line",
    );
    const parts = lines.flat();
    for (let field = 0; field < fields; field += 1) {
      const [label, box] = [parts.at(field * 2), parts.at(field * 2 + 1)];
      assert.ok(label && box && box.height > label.height, `field ${field + 1} is no taller than its label`);
    }
    const [label, button] = [parts.at(0), parts.at(-1)];
    assert.ok(label && button && button.height > label.height, "the button is no taller than a label");
  },
);

Then("the page says {string} just before its busy region, outside it", async function (this: BrowserWorld, words: string) {
  await saidJustBeforeBusy(this.page.getByRole("main"), words);
});

Then("no region of the page is busy", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("main").locator('[aria-busy="true"]')).toHaveCount(0);
});

// The gap above a line, in its own font's em, rounded to a hundredth: from
// the paragraph before it, the last one that ends above it, to its own
// block. A paragraph's margin is 1em, and the margins between two blocks
// collapse into the larger, so two paragraphs stand 1em apart however a
// region between them is boxed. A size container lays out what it holds on
// its own, and the margins inside it added to the page's (#1761's review).
Then("the line {string} stands 1em below the paragraph before it", async function (this: BrowserWorld, words: string) {
  const line = this.page.getByRole("main").getByText(words).first();
  await expect(line).toBeVisible();
  await expect
    .poll(
      () =>
        line.evaluate((element) => {
          const block = element.closest("p") ?? element;
          const { top } = block.getBoundingClientRect();
          const above = [...document.querySelectorAll("main p")]
            .map((paragraph) => paragraph.getBoundingClientRect())
            .filter((box) => box.height > 0 && box.bottom <= top)
            .map((box) => box.bottom);
          const gap = top - Math.max(...above);
          return Math.round((gap / Number.parseFloat(getComputedStyle(block).fontSize)) * 100) / 100;
        }),
      { message: `the gap above "${words}", in em` },
    )
    .toBe(1);
});

// The same, counting only paragraphs the reader can see: an unseen copy in a
// toast's room has a box too, and must not hide a gap above what follows.
Then("the line {string} stands 1em below the visible paragraph before it", async function (this: BrowserWorld, words: string) {
  const main = this.page.getByRole("main");
  const group = main.getByRole("radiogroup", { name: words, exact: true });
  const line = (await group.count()) > 0 ? group.first() : main.getByRole("paragraph").filter({ hasText: words }).first();
  await expect(line).toBeVisible();
  await expect
    .poll(
      () =>
        line.evaluate((element) => {
          const block = element.querySelector(":scope > legend") ?? element.closest("p") ?? element;
          const { top } = block.getBoundingClientRect();
          const above = [...document.querySelectorAll("main p")]
            .filter((paragraph) => {
              const style = getComputedStyle(paragraph);
              return style.display !== "none" && style.visibility !== "hidden";
            })
            .map((paragraph) => paragraph.getBoundingClientRect())
            .filter((box) => box.height > 0 && box.bottom <= top)
            .map((box) => box.bottom);
          const gap = top - Math.max(...above);
          return Math.round((gap / Number.parseFloat(getComputedStyle(block).fontSize)) * 100) / 100;
        }),
      { message: `the gap above "${words}", in em` },
    )
    .toBe(1);
});

// The page's timers run on a clock that stands still from before the page
// loads, so the steps say when the wait it shows begins and ends, however
// long the browser takes over them.
Given("the page's clock stands still from the start until a step moves it on", function (this: BrowserWorld) {
  this.fakeClock = true;
  this.clockStillFromStart = true;
});

// Each timer of the page that falls due meanwhile runs, in order.
When("the page's clock moves on {int} millisecond(s)", async function (this: BrowserWorld, ms: number) {
  assert.ok(this.fakeClock, "the page's clock can't be moved on: no Given installed it");
  await this.page.clock.runFor(ms);
});

// Before the wait has lasted long enough to show (§4.5): the region is busy
// from the start, but neither its still shape nor the words that say the wait
// show, so an answer that comes sooner flashes nothing.
Then(
  "a region of the page is busy but shows nothing yet, neither the still shape of what is coming nor {string}",
  async function (this: BrowserWorld, words: string) {
    const main = this.page.getByRole("main");
    const busy = main.locator('[aria-busy="true"]');
    await expect(busy).toHaveCount(1);
    await expect(busy).toBeHidden();
    await expect(busy.locator(".skeleton").filter({ visible: true })).toHaveCount(0);
    await expect(main.getByText(words, { exact: true }).filter({ visible: true })).toHaveCount(0);
  },
);

// How long, in real time, the page is watched while its clock stands still.
const KEPT_WATCH_MS = 500;
const KEPT_LOOK_EVERY_MS = 50;

// The wait, once shown, stays its least time (§4.5) even though the answer
// has come: watched for half a real second while the page's clock stands
// still, the region stays busy with its still shape, the words stay, and the
// content hasn't taken their place.
Then(
  "the page keeps the still shape of what is coming and says {string} while its clock stands still",
  async function (this: BrowserWorld, words: string) {
    const main = this.page.getByRole("main");
    const ends = Date.now() + KEPT_WATCH_MS;
    do {
      const shapes = await main.locator('[aria-busy="true"] .skeleton').filter({ visible: true }).count();
      const said = await main.getByText(words, { exact: true }).filter({ visible: true }).count();
      const tables = await main.getByRole("table").count();
      assert.ok(
        shapes > 0 && said === 1 && tables === 0,
        `the page stopped showing its wait: ${shapes} skeletons, "${words}" shown ${said} times, ${tables} tables`,
      );
      await sleep(KEPT_LOOK_EVERY_MS);
    } while (Date.now() < ends);
  },
);

// The reading is refused at the browser's door, as a stopped daemon's is.
Given("the Snapshots page's reading of the repositories reaches no daemon", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/repositories", (route) => route.abort("connectionrefused"));
  });
});

// Where a card's still shape stood, and the columns of the grid it stood
// in, noted while the page waited, to compare with the cards that come.
interface CardsShape {
  first: { x: number; y: number; width: number };
  frame: string;
  columns: string;
}
const cardsShapes = new WeakMap<BrowserWorld, CardsShape>();

// Cards' shape (§4.5, decision 189): the busy region is the cards' grid, a
// still card in each of its items, side by side where the page is wide
// enough; each card a heading's line, a badge's, then a line per fact, one
// part to a line.
Then(
  "a region of the page is busy and shows the still shape of {int} cards in the cards' grid, each a heading, a badge and {int} facts",
  async function (this: BrowserWorld, count: number, facts: number) {
    const busy = await busyRegion(this);
    const items = busy.locator(":scope > *");
    await expect(items).toHaveCount(count);
    const tops: number[] = [];
    for (const [index, item] of (await items.all()).entries()) {
      const lines = await linesOf(item, ".skeleton-bar");
      assert.equal(
        lines.length,
        facts + 2,
        `still card ${index + 1} has ${lines.length} lines, not a heading, a badge and ${facts} facts`,
      );
      assert.ok(
        lines.every((line) => line.length === 1),
        `still card ${index + 1} stands one part to a line`,
      );
      // Its badge a pill's place, a block, not a line of text.
      await expect(item.locator(".skeleton-block")).toHaveCount(1);
      const [heading, fact] = [lines.at(0)?.at(0), lines.at(-1)?.at(0)];
      assert.ok(heading && fact && heading.height > fact.height, `still card ${index + 1}'s heading is no taller than a fact`);
      tops.push((await item.boundingBox())?.y ?? Number.NaN);
    }
    assert.ok(
      tops.every((top) => Math.abs(top - (tops.at(0) ?? Number.NaN)) <= ROUNDING_PX),
      `the still cards don't stand side by side in the cards' grid: their tops are ${tops.join(", ")}`,
    );
    const shape = await busy.evaluate((region) => {
      const frame = region.firstElementChild?.firstElementChild;
      const { x, y, width } = frame?.getBoundingClientRect() ?? { x: Number.NaN, y: Number.NaN, width: Number.NaN };
      return { first: { x, y, width }, frame: frame?.className ?? "", columns: getComputedStyle(region).gridTemplateColumns };
    });
    cardsShapes.set(this, shape);
  },
);

// The first card takes the place of the first still card: the same corner
// and width, in the card's own frame (its classes, so a change to one shows
// in the other), in a grid of the same columns, so nothing above it moved
// and the cards stand where their shapes did.
Then("the first card stands where the still shape of the first card stood, in the same columns", async function (this: BrowserWorld) {
  const noted = cardsShapes.get(this);
  assert.ok(noted, "no step noted the still shape of the cards");
  const card = this.page.getByRole("main").getByRole("article").first();
  await expect(card).toBeVisible();
  const placed = await card.evaluate((article) => {
    const { x, y, width } = article.getBoundingClientRect();
    const list = article.closest("ul");
    return { first: { x, y, width }, frame: article.className, columns: list ? getComputedStyle(list).gridTemplateColumns : "" };
  });
  assert.equal(placed.frame, noted.frame, "the still card's frame isn't the card's");
  assert.equal(placed.columns, noted.columns, "the cards' grid has other columns than their still shape's");
  for (const side of ["x", "y", "width"] as const) {
    assert.ok(
      Math.abs(placed.first[side] - noted.first[side]) <= ROUNDING_PX,
      `the first card's ${side} is ${placed.first[side]}, its still shape's was ${noted.first[side]}`,
    );
  }
});

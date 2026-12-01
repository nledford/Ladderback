// Stopping a page's clock (support/clock.ts) when real time has moved it past
// the time read for the stop, as a slow runner does (#1876), tried in a real
// browser on a page of the test's own. It tests the test tooling, not the
// product, so it lives beside the tooling.
//
// `just test-ui <engine>` runs it with `node --test`, before the scenarios, in
// the engine `LADDERBACK_UI_BROWSER` names (Chromium when unset), as
// support/focus-check.browser.test.ts does.

import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

import { type Browser, chromium, firefox, type Page, webkit } from "playwright";

import { pageTime, stopClockAt } from "./clock.ts";
import type { Engine } from "./world.ts";

const engines = { chromium, firefox, webkit };
const chosen = process.env.LADDERBACK_UI_BROWSER || "chromium";
const isEngine = (name: string): name is Engine => Object.hasOwn(engines, name);
if (!isEngine(chosen)) {
  throw new Error(`LADDERBACK_UI_BROWSER is "${chosen}"; it must be one of chromium, firefox, webkit`);
}
const browserType = engines[chosen];

// A scenario step's limit (support/world.ts), for the launch and for each test.
const LIMIT_MS = 30_000;

// How long, in real time, a stopped clock is watched. What is under test is
// the page's clock against real time, so the watch is real time; a clock
// still running would read later after a millisecond of it.
const STILL_MS = 200;

// When a timer the page sets on its stopped clock falls due: well within the
// watch, were the clock running.
const DUE_MS = 50;

let browser: Browser | undefined;

before(
  async () => {
    browser = await browserType.launch();
  },
  { timeout: LIMIT_MS },
);

after(async () => {
  await browser?.close();
});

/** A blank page in a context of its own, its clock installed and keeping real
 *  time, the page's time read, and then its time read again once real time
 *  has moved the clock past the first reading, as on a slow runner between
 *  the read and the stop. */
async function withPassedClock<T>(use: (page: Page, read: number, passed: number) => Promise<T>): Promise<T> {
  assert.ok(browser !== undefined, "the browser is not running: `before` failed");
  const context = await browser.newContext();
  try {
    const page = await context.newPage();
    await page.clock.install();
    const read = await pageTime(page);
    let passed = read;
    while (passed <= read) passed = await pageTime(page);
    return await use(page, read, passed);
  } finally {
    await context.close();
  }
}

/** Asserts that `page`'s clock reads the same over `STILL_MS` of real time,
 *  and returns that reading. */
async function standsStill(page: Page): Promise<number> {
  const stood = await pageTime(page);
  await sleep(STILL_MS);
  assert.equal(await pageTime(page), stood, `the page's clock moved on over ${STILL_MS} ms of real time`);
  return stood;
}

// What `stopClockAt` relies on: Playwright refuses a time the clock has gone
// past, but has stopped the clock before it refuses. A Playwright that throws
// first fails here rather than leave the second stop to race real time.
test("Playwright stops the clock even as it refuses a time the clock has gone past", { timeout: LIMIT_MS }, async () => {
  await withPassedClock(async (page, read, passed) => {
    await assert.rejects(page.clock.pauseAt(read), /Cannot fast-forward to the past/);
    const stood = await standsStill(page);
    assert.ok(stood >= passed, `the clock stopped at ${stood}, before ${passed}, a time it had read`);
  });
});

test("a clock past the time read stops where it stands, and a step alone moves it on", { timeout: LIMIT_MS }, async () => {
  await withPassedClock(async (page, read, passed) => {
    await stopClockAt(page, read);
    const stood = await standsStill(page);
    assert.ok(stood >= passed, `the clock stopped at ${stood}, before ${passed}, a time it had read`);
    await page.evaluate((due) => {
      document.title = "waiting";
      setTimeout(() => {
        document.title = "fallen due";
      }, due);
    }, DUE_MS);
    await sleep(STILL_MS);
    assert.equal(await page.title(), "waiting", "a timer fell due on a stopped clock");
    await page.clock.fastForward(DUE_MS);
    assert.equal(await page.title(), "fallen due", "a timer stayed due once the clock was moved on to it");
  });
});

// Stopping a page's clock, which `page.clock.install()` set going in real
// time, so that from then on only a step moves it on. Playwright stops a
// clock only at a time it is given (`clock.pauseAt`), and moves the clock on
// to that time, never back. The time to give is the page's own, read just
// before; but real time moves the clock on until the stop lands, and on a
// slow runner it went past the tenth of a second once added to the read, so
// `pauseAt` threw "Cannot fast-forward to the past" (#1876). No margin is
// sure to be enough.
//
// The call that throws has stopped the clock anyway: Playwright 1.65's
// `pauseAt` stops the clock's real time first, then finds the time it was
// given behind it (`packages/injected/src/clock.ts`). The clock then stands
// where real time had moved it, a second read finds it there, and a stop at
// that reading moves it nowhere, with nothing left to race.
// `clock.browser.test.ts` holds Playwright to that.

import type { Page } from "playwright";

/** The words of Playwright's refusal to move a clock on to a time behind it. */
const PASSED = "Cannot fast-forward to the past";

/** The time `page`'s clock reads, in milliseconds since the epoch. */
export function pageTime(page: Page): Promise<number> {
  return page.evaluate(() => Date.now());
}

/** Stops `page`'s clock at `time`, a time read from it, or, when real time
 *  has moved it past `time` since, where it stands. Throws any other error. */
export async function stopClockAt(page: Page, time: number): Promise<void> {
  try {
    await page.clock.pauseAt(time);
  } catch (error) {
    if (!(error instanceof Error && error.message.includes(PASSED))) throw error;
    await page.clock.pauseAt(await pageTime(page));
  }
}

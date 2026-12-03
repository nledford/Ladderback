// A page put in the browser's back/forward cache, as far as the page can
// tell. Playwright's Chromium runs with that cache off, so going back and
// forward reloads the page and proves nothing of what the page keeps; the
// page learns it is put away from the `pagehide` the browser sends it, with
// `persisted` set, so that event is sent as the browser sends it. It is the
// browser's event, not the reader's, so it lives here rather than in a
// journey's steps.

import type { Page } from "playwright";

/** Sends `page` the `pagehide` a browser sends a page it keeps in its
 *  back/forward cache. */
export async function putInBackForwardCache(page: Page): Promise<void> {
  await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
}

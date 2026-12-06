// Where focus is as a table's row leaves the page (#2052). A row whose
// control held focus must hand it on before it goes: once the row is gone,
// focus has fallen to the page, and a handoff that comes after, in a later
// task or on a dialog's late `close` event, is one a screen reader has
// already heard fall. A step that only waits for focus to come somewhere
// can't tell the two apart, so the page records where focus is as each row
// leaves.

import assert from "node:assert/strict";

import type { Locator, Page } from "playwright";

import { patienceMs } from "./patience.ts";

// The focused element as each removal of a table's rows was seen, and the
// observer that sees them.
type RowRemovals = { ladderbackRowRemovals?: { observer: MutationObserver; focus: (Element | null)[] } };

/** Records, from now on, where focus is as each row leaves a table body on
 *  `page`. The observer runs as the task that took the row away ends, before
 *  any later task: the handoff it sees is one made before the row went or in
 *  that same task, never one deferred to a timer, a frame or an event. */
export async function watchRowRemovals(page: Page): Promise<void> {
  await page.evaluate(() => {
    const focus: (Element | null)[] = [];
    const observer = new MutationObserver((records) => {
      const rowLeft = records.some(
        (record) =>
          record.target instanceof HTMLTableSectionElement &&
          [...record.removedNodes].some((node) => node instanceof HTMLTableRowElement),
      );
      if (rowLeft) focus.push(document.activeElement);
    });
    observer.observe(document.body, { childList: true, subtree: true });
    (window as unknown as RowRemovals).ladderbackRowRemovals = { observer, focus };
  });
}

/** Waits until a row has left a table body since {@link watchRowRemovals},
 *  then asserts that focus was on the one element `target` finds each time a
 *  row left: never on the page itself, nor anywhere else. */
export async function assertFocusAsRowsLeft(page: Page, target: Locator, description: string): Promise<void> {
  await page.waitForFunction(() => ((window as unknown as RowRemovals).ladderbackRowRemovals?.focus.length ?? 0) > 0, undefined, {
    timeout: patienceMs(),
  });
  const element = await target.elementHandle({ timeout: patienceMs() });
  assert.ok(element, `the page has no ${description}`);
  const elsewhere = await page.evaluate((wanted) => {
    const removals = (window as unknown as RowRemovals).ladderbackRowRemovals;
    if (removals === undefined) return ["nowhere: no step watched the rows leave"];
    removals.observer.disconnect();
    return removals.focus
      .filter((focused) => focused !== wanted)
      .map((focused) =>
        focused === null || focused === document.body
          ? "the page body"
          : `<${focused.localName}> ${JSON.stringify((focused.textContent ?? "").trim().slice(0, 40))}`,
      );
  }, element);
  assert.deepEqual(elsewhere, [], `as a row left its table, focus was not on ${description}`);
}

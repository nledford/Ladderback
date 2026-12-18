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

/** Records where focus is as rows leave, or as `row` leaves when supplied.
 *  A move of that row within the same task is not a departure. The observer
 *  runs as the task that took the row away ends, before
 *  any later task: the handoff it sees is one made before the row went or in
 *  that same task, never one deferred to a timer, a frame or an event. */
export async function watchRowRemovals(page: Page, row?: Locator): Promise<void> {
  const observedRow = row === undefined ? null : await row.elementHandle({ timeout: patienceMs() });
  if (row !== undefined) assert.ok(observedRow, "the row to watch is missing");
  await page.evaluate((observedRow) => {
    const focus: (Element | null)[] = [];
    const originalTable = observedRow?.closest("table");
    const observer = new MutationObserver((records) => {
      const rowLeft = records.some((record) =>
        [...record.removedNodes].some((node) =>
          observedRow === null
            ? record.target instanceof HTMLTableSectionElement && node instanceof HTMLTableRowElement
            : node === observedRow || node.contains(observedRow),
        ),
      );
      if (rowLeft && (observedRow === null || !originalTable?.isConnected || !originalTable.contains(observedRow))) {
        focus.push(document.activeElement);
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    (window as unknown as RowRemovals).ladderbackRowRemovals = { observer, focus };
  }, observedRow);
  await observedRow?.dispose();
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

// Where focus had fallen as each item of a list, or a section, left the
// page, judged as it left: `null` where it was on an element still on the
// page. Judged then, not later, so an element that held focus and leaves
// after focus has moved on counts as kept (#2067).
type ItemRemovals = { ladderbackItemRemovals?: { observer: MutationObserver; fallen: (string | null)[] } };

/** Records, from now on, where focus is as each item leaves a list on
 *  `page`, or a section leaves it: a list, unlike a table, may show what one
 *  of its items opens in a section of its own, which leaves with it (#2067).
 *  As {@link watchRowRemovals}, the handoff seen is one made before the
 *  element went or in that same task. */
export async function watchItemRemovals(page: Page): Promise<void> {
  await page.evaluate(() => {
    const fallen: (string | null)[] = [];
    const observer = new MutationObserver((records) => {
      const left = records.some((record) =>
        [...record.removedNodes].some(
          (node) =>
            (node instanceof HTMLLIElement && record.target instanceof HTMLUListElement) ||
            (node instanceof HTMLElement && node.localName === "section"),
        ),
      );
      if (!left) return;
      const focused = document.activeElement;
      fallen.push(
        focused === null || focused === document.body
          ? "the page body"
          : focused.isConnected
            ? null
            : `a removed <${focused.localName}>`,
      );
    });
    observer.observe(document.body, { childList: true, subtree: true });
    (window as unknown as ItemRemovals).ladderbackItemRemovals = { observer, fallen };
  });
}

/** Waits until an item or a section has left the page since
 *  {@link watchItemRemovals}, then asserts that focus was never on the page
 *  itself as one left: it was on an element still on the page each time. */
export async function assertFocusKeptAsItemsLeft(page: Page): Promise<void> {
  await page.waitForFunction(() => ((window as unknown as ItemRemovals).ladderbackItemRemovals?.fallen.length ?? 0) > 0, undefined, {
    timeout: patienceMs(),
  });
  const fallen = await page.evaluate(() => {
    const removals = (window as unknown as ItemRemovals).ladderbackItemRemovals;
    if (removals === undefined) return ["nowhere: no step watched the items leave"];
    removals.observer.disconnect();
    return removals.fallen.filter((fallen) => fallen !== null);
  });
  assert.deepEqual(fallen, [], "as an item left its list, focus had fallen to the page");
}

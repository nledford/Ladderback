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

// Each removal of a table's rows as it was seen: the element focus was on,
// and, said then, while the row's table and any dialog around focus were as
// they were, which row left and where focus was (#2510).
type RowDeparture = { focused: Element | null; row: string; focus: string };

// The departures seen so far, and the observer that sees them.
type RowRemovals = { ladderbackRowRemovals?: { observer: MutationObserver; departures: RowDeparture[] } };

/** Records where focus is as rows leave, or as `row` leaves when supplied.
 *  A move of that row within the same task is not a departure. The observer
 *  runs as the task that took the row away ends, before
 *  any later task: the handoff it sees is one made before the row went or in
 *  that same task, never one deferred to a timer, a frame or an event. Each
 *  departure is said as it is seen: the row, by its header and its table's
 *  name, and focus, by its element's role and name and the open dialog it is
 *  in, so that a failure tells focus left in a dialog from focus fallen to
 *  the page. */
export async function watchRowRemovals(page: Page, row?: Locator): Promise<void> {
  const observedRow = row === undefined ? null : await row.elementHandle({ timeout: patienceMs() });
  if (row !== undefined) assert.ok(observedRow, "the row to watch is missing");
  await page.evaluate((observedRow) => {
    const text = (element: Element | null | undefined) => JSON.stringify((element?.textContent ?? "").trim().slice(0, 60));
    // An element's accessible name, near enough to tell one from another.
    const nameOf = (element: Element) => {
      const ids = element.getAttribute("aria-labelledby");
      if (ids !== null) {
        const words = ids
          .split(/\s+/)
          .map((id) => (document.getElementById(id) ?? element.querySelector(`#${CSS.escape(id)}`))?.textContent?.trim() ?? "")
          .filter((word) => word !== "");
        if (words.length > 0) return JSON.stringify(words.join(" ").slice(0, 60));
      }
      const label = element.getAttribute("aria-label");
      if (label !== null) return JSON.stringify(label.slice(0, 60));
      if (element instanceof HTMLTableElement && element.caption !== null) return text(element.caption);
      const labels = (element as HTMLInputElement).labels;
      if (labels && labels.length > 0) return text(labels[0]);
      return text(element);
    };
    const roles: Record<string, string> = {
      a: "link",
      button: "button",
      dialog: "dialog",
      h1: "heading",
      h2: "heading",
      h3: "heading",
      h4: "heading",
      h5: "heading",
      h6: "heading",
      input: "textbox",
      select: "combobox",
      summary: "button",
      table: "table",
      textarea: "textbox",
    };
    const roleOf = (element: Element) => element.getAttribute("role") ?? roles[element.localName] ?? `<${element.localName}>`;
    const describeRow = (row: Element, table: Element | null | undefined) =>
      `row ${text(row.querySelector("th"))} of ${table ? `the table ${nameOf(table)}` : "no table"}`;
    const describeFocus = (focused: Element | null) => {
      if (focused === null || focused === document.body || focused === document.documentElement) return "the page body";
      if (!focused.isConnected) return `a removed ${roleOf(focused)} ${nameOf(focused)}`;
      const dialog = focused.closest("dialog");
      const place = dialog === null ? "outside any dialog" : `in the ${dialog.open ? "open" : "closed"} dialog ${nameOf(dialog)}`;
      return `the ${roleOf(focused)} ${nameOf(focused)}, ${place}`;
    };
    const departures: RowDeparture[] = [];
    const originalTable = observedRow?.closest("table");
    // Said now, while the row is still in its table.
    const observedRowSaid = observedRow === null ? "" : describeRow(observedRow, originalTable);
    const observer = new MutationObserver((records) => {
      const left = records.flatMap((record) =>
        [...record.removedNodes]
          .filter((node) =>
            observedRow === null
              ? record.target instanceof HTMLTableSectionElement && node instanceof HTMLTableRowElement
              : node === observedRow || node.contains(observedRow),
          )
          .map((node) =>
            observedRow === null ? describeRow(node as Element, (record.target as Element).closest("table")) : observedRowSaid,
          ),
      );
      const [row] = left;
      if (row !== undefined && (observedRow === null || !originalTable?.isConnected || !originalTable.contains(observedRow))) {
        const focused = document.activeElement;
        departures.push({ focused, row: [...new Set(left)].join(" and "), focus: describeFocus(focused) });
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    (window as unknown as RowRemovals).ladderbackRowRemovals = { observer, departures };
  }, observedRow);
  await observedRow?.dispose();
}

/** Waits until a row has left a table body since {@link watchRowRemovals},
 *  then asserts that focus was on the one element `target` finds each time a
 *  row left: never on the page itself, nor anywhere else. A failure says,
 *  for each departure focus was elsewhere, which row left and where focus
 *  was. */
export async function assertFocusAsRowsLeft(page: Page, target: Locator, description: string): Promise<void> {
  await page.waitForFunction(() => ((window as unknown as RowRemovals).ladderbackRowRemovals?.departures.length ?? 0) > 0, undefined, {
    timeout: patienceMs(),
  });
  const element = await target.elementHandle({ timeout: patienceMs() });
  assert.ok(element, `the page has no ${description}`);
  const elsewhere = await page.evaluate((wanted) => {
    const removals = (window as unknown as RowRemovals).ladderbackRowRemovals;
    if (removals === undefined) return ["nowhere: no step watched the rows leave"];
    removals.observer.disconnect();
    return removals.departures
      .filter((departure) => departure.focused !== wanted)
      .map((departure) => `as ${departure.row} left, focus was on ${departure.focus}`);
  }, element);
  assert.deepEqual(elsewhere, [], `as a row left its table, focus was not on ${description}:\n${elsewhere.join("\n")}`);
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

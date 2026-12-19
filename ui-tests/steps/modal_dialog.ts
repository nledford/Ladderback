// Journey steps for the shared modal dialog in the gallery (technical design
// §4.5): its title, its polite region, its focus trap and its return of focus.

import assert from "node:assert/strict";

import { Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { focusComesTo, journey, namePattern, whereFocusIs } from "../support/keyboard.ts";
import { holdDialogCloses, raiseHeldCloses } from "../support/late-close.ts";
import { assertFocusAsRowsLeft, watchRowRemovals } from "../support/row-removal.ts";
import type { BrowserWorld } from "../support/world.ts";

// A dialog is named by its title, a heading at the level its place in the
// page calls for (§4.5): the one its `aria-labelledby` points at.
Then("the dialog {string} is titled by a heading at level {int}", async function (this: BrowserWorld, name: string, level: number) {
  const dialog = journey(this.page).byRole("dialog", { name: namePattern(name) });
  const title = dialog.getByRole("heading", { level, name: namePattern(name) });
  assert.equal(await title.count(), 1, `the dialog "${name}" has no heading "${name}" at level ${level}`);
  assert.equal(
    await dialog.getAttribute("aria-labelledby"),
    await title.getAttribute("id"),
    `the dialog "${name}" is not named by its heading at level ${level}`,
  );
});

// A review says in its own polite region what the page's announcer can't
// while the modal is open (§4.5). The region has no role of its own (a second
// `status` would hide the page's one), so it is found as the live region
// holding the text.
Then("the dialog {string} politely says {string}", async function (this: BrowserWorld, name: string, text: string) {
  const dialog = journey(this.page).byRole("dialog", { name: namePattern(name) });
  await expect
    .poll(
      () =>
        dialog.evaluate((el, said) => {
          const marks = /[\u2066-\u2069]/g;
          return [...el.querySelectorAll('[aria-live="polite"]')].some((region) =>
            (region.textContent ?? "").replace(marks, "").includes(said),
          );
        }, text),
      { message: `the dialog "${name}" never said "${text}" in its polite region` },
    )
    .toBe(true);
});

// The counterpart of a button held with `aria-disabled`: it can be pressed.
Then("the dialog {string} has its button {string} available", async function (this: BrowserWorld, name: string, button: string) {
  const found = journey(this.page)
    .byRole("dialog", { name: namePattern(name) })
    .getByRole("button", { name: namePattern(button) });
  await expect(found).toHaveCount(1);
  await expect(found).not.toHaveAttribute("aria-disabled", "true");
  await expect(found).toHaveAccessibleDescription("");
});

// The wrap the dialog's own trap does: Tab on its last control puts focus on
// its first, not just anywhere inside.
Then("focus is on the first control of the dialog {string}", async function (this: BrowserWorld, name: string) {
  const first = this.page
    .getByRole("dialog", { name })
    .locator(
      'button:not([disabled]), a[href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
    )
    .first();
  await journey(this.page).assertFocused(first, `the first control of the dialog ${JSON.stringify(name)}`);
});

// The browser queues a dialog's `close` event, and Chromium has been seen to
// raise it only after the reader's next key press (#2039). Held back here, it
// comes when the step that raises it says, after that key press. The key is
// the one that closes the dialog: Escape, or Enter on a button that does.
// Where focus is as a table's row leaves is recorded too, for a confirm that
// takes a row away (#2052).
When("I press {word} while the browser holds back the dialog's close event", async function (this: BrowserWorld, key: string) {
  await holdDialogCloses(this.page);
  await watchRowRemovals(this.page);
  await journey(this.page).press(key);
});

// As above, but watching only the row the confirm takes away, named by its
// row header and its table: a removal of any other row is no departure.
When(
  "I press {word} while the browser holds back the dialog's close event, watching row {string} of table {string}",
  async function (this: BrowserWorld, key: string, row: string, table: string) {
    await holdDialogCloses(this.page);
    const target = this.page
      .getByRole("table", { name: namePattern(table) })
      .getByRole("row")
      .filter({ has: this.page.getByRole("rowheader", { name: namePattern(row) }) });
    await watchRowRemovals(this.page, target);
    await journey(this.page).press(key);
  },
);

// Focus is there as the key press that closed the dialog ends, before any
// other key: no wait, so a return of focus that waits for a later event fails.
Then("focus is already on the button {string}", async function (this: BrowserWorld, name: string) {
  await journey(this.page).assertFocused(
    journey(this.page).byRole("button", { name: namePattern(name) }),
    `the button ${JSON.stringify(name)} as the dialog closed: it is ${await whereFocusIs(this.page)}`,
  );
});

// The held `close` event comes, and focus stays on the control Tab moved it
// to, checked as it comes and again two frames later.
Then("focus stays where Tab put it as the dialog's held close event comes", async function (this: BrowserWorld) {
  const moved = await raiseHeldCloses(this.page);
  assert.equal(moved, null, `the dialog's late close event moved focus ${moved}`);
});

// A dialog's confirm took a control's row out of its table, and focus went
// to the table's heading as the row left: it was there as the row's removal
// was seen, never on the page itself, and stays as the held `close` event
// comes and two frames later. The handoff can't come later, in a task of its
// own or on that event, which may come late or not at all (#2052).
Then(
  "focus is on the heading {string} before the dialog's held close event comes, and stays there",
  async function (this: BrowserWorld, name: string) {
    const heading = journey(this.page).byRole("heading", { name: namePattern(name) });
    await assertFocusAsRowsLeft(this.page, heading, `the heading "${name}"`);
    await focusComesTo(this.page, heading, `the heading "${name}"`);
    const moved = await raiseHeldCloses(this.page);
    assert.equal(moved, null, `the dialog's late close event moved focus ${moved}`);
  },
);

// A dialog its page has taken away, not merely closed: no dialog with that
// name is left in the page, shown or hidden. A page takes a dialog away once
// the dialog has cleared the `open` its owner gave it, as the page does with
// Sign in again (§4.5, sessions).
Then("the page no longer holds the dialog {string}", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("dialog", { name: namePattern(name), includeHidden: true })).toHaveCount(0);
});

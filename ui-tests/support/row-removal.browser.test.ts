// The journey's row-departure observer must ignore unrelated removals but
// still catch focus handed off only after the observed row has left.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { chromium, firefox, webkit, type Browser } from "playwright";
import { assertFocusAsRowsLeft, watchRowRemovals } from "./row-removal.ts";

const engine = process.env.LADDERBACK_UI_BROWSER || "chromium";
const browserType = Object.entries({ chromium, firefox, webkit }).find(([name]) => name === engine)?.[1];
if (browserType === undefined) throw new Error(`Unknown browser: ${engine}`);
let browser: Browser;
before(async () => {
  browser = await browserType.launch();
});
after(async () => {
  await browser.close();
});

const html = `<h2 tabindex="-1">Waiting</h2><button>Confirm</button>
<table><tbody><tr><th>Target</th></tr><tr><th>Other</th></tr></tbody></table>`;

test(`${engine}: unrelated row removal before the target leaves is ignored`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(html);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.getByRole("button").focus();
    await page.getByRole("row", { name: "Other" }).evaluate((row) => row.remove());
    await page.evaluate(() => {
      document.querySelector("h2")?.focus();
      document.querySelector("tr")?.remove();
    });
    await assertFocusAsRowsLeft(page, page.getByRole("heading"), "heading");
  } finally {
    await page.close();
  }
});

test(`${engine}: moving the target to another table records its departure`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(`${html}<table><tbody id="destination"></tbody></table>`);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.getByRole("button").focus();
    await page.getByRole("row", { name: "Target" }).evaluate((row) => document.querySelector("#destination")?.append(row));
    await page.getByRole("heading").focus();
    await assert.rejects(assertFocusAsRowsLeft(page, page.getByRole("heading"), "heading"));
  } finally {
    await page.close();
  }
});

test(`${engine}: moving the target within its table is not a departure`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(html);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.getByRole("button").focus();
    await page.getByRole("row", { name: "Target" }).evaluate((row) => row.parentElement?.append(row));
    await page.evaluate(() => {
      document.querySelector("h2")?.focus();
      document.querySelector("tr:last-child")?.remove();
    });
    await assertFocusAsRowsLeft(page, page.getByRole("heading"), "heading");
  } finally {
    await page.close();
  }
});

test(`${engine}: a late handoff after the target leaves is rejected`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(html);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.getByRole("button").focus();
    await page.getByRole("row", { name: "Target" }).evaluate((row) => row.remove());
    await page.getByRole("heading").focus();
    await assert.rejects(assertFocusAsRowsLeft(page, page.getByRole("heading"), "heading"));
  } finally {
    await page.close();
  }
});

test(`${engine}: removing the target's whole table records its departure`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(html);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.getByRole("heading").focus();
    await page.getByRole("table").evaluate((table) => table.remove());
    await assertFocusAsRowsLeft(page, page.getByRole("heading"), "heading");
  } finally {
    await page.close();
  }
});

const named = `<h2 id="waiting" tabindex="-1">Waiting</h2>
<table aria-labelledby="waiting"><tbody><tr><th scope="row">Target</th></tr><tr><th scope="row">Other</th></tr></tbody></table>
<dialog aria-labelledby="review"><h2 id="review">Review Target</h2><button>Approve Target</button></dialog>`;

test(`${engine}: a failure names the row that left and the open dialog focus was in`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(named);
    await watchRowRemovals(page, page.getByRole("row", { name: "Target" }));
    await page.evaluate(() => document.querySelector("dialog")?.showModal());
    await page.getByRole("button", { name: "Approve Target" }).focus();
    await page.evaluate(() => document.querySelector("tr")?.remove());
    await assert.rejects(assertFocusAsRowsLeft(page, page.getByRole("heading", { name: "Waiting" }), "heading"), (error: Error) => {
      assert.match(
        error.message,
        /as row "Target" of the table "Waiting" left, focus was on the button "Approve Target", in the open dialog "Review Target"/,
      );
      return true;
    });
  } finally {
    await page.close();
  }
});

test(`${engine}: a failure names the row that left and focus fallen to the page body`, async () => {
  const page = await browser.newPage();
  try {
    await page.setContent(named);
    await watchRowRemovals(page);
    await page.evaluate(() => {
      (document.activeElement as HTMLElement | null)?.blur();
      document.querySelector("tr:last-child")?.remove();
    });
    await assert.rejects(assertFocusAsRowsLeft(page, page.getByRole("heading", { name: "Waiting" }), "heading"), (error: Error) => {
      assert.match(error.message, /as row "Other" of the table "Waiting" left, focus was on the page body/);
      return true;
    });
  } finally {
    await page.close();
  }
});

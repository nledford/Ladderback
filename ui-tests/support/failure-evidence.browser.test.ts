// The failure-evidence helper keeps Playwright's own screenshot CSP diagnostic
// out of the page-policy diagnostics while preserving refusals the page caused
// before or during the screenshot. It runs with the engine `LADDERBACK_UI_BROWSER`
// names, as `just test-ui <engine>` runs the browser tooling tests first.

import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { after, before, test } from "node:test";

import { type Browser, chromium, firefox, webkit } from "playwright";

import { screenshotFailureEvidence } from "./failure-evidence.ts";

const engine = process.env.LADDERBACK_UI_BROWSER || "chromium";
const browserType = Object.entries({ chromium, firefox, webkit }).find(([name]) => name === engine)?.[1];
if (browserType === undefined) {
  throw new Error(`LADDERBACK_UI_BROWSER is "${engine}"; it must be one of chromium, firefox, webkit`);
}

const LIMIT_MS = 30_000;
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

test(`${engine}: failure evidence preserves page CSP diagnostics`, { timeout: LIMIT_MS }, async () => {
  assert.ok(browser !== undefined, "the browser is not running: `before` failed");
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const scratch = await mkdtemp(`${tmpdir()}/ladderback-1761-`);
  const screenshot = `${scratch}/failure.png`;
  const policyBlocks: string[] = [];
  try {
    const page = await context.newPage();
    page.on("console", (message) => {
      if (/Content[- ]Security[- ]Policy/i.test(message.text())) policyBlocks.push(message.text());
    });
    await page.setContent(`<!doctype html>
<html lang="en">
  <head>
    <meta http-equiv="Content-Security-Policy" content="default-src 'self'">
    <title>Failure evidence</title>
  </head>
  <body><button type="button">Read the stats now</button></body>
</html>`);
    policyBlocks.push("page refusal before screenshot");
    await screenshotFailureEvidence(page, screenshot, policyBlocks);
    assert.deepEqual(policyBlocks, ["page refusal before screenshot"]);
  } finally {
    await context.close();
    await rm(scratch, { recursive: true, force: true });
  }
});

test("failure evidence removes only Playwright's screenshot CSP diagnostics", async () => {
  const policyBlocks = ["page refusal before screenshot"];
  const page = {
    screenshot: async () => {
      policyBlocks.push(
        "Refused to apply a stylesheet because its hash, its nonce, or 'unsafe-inline' appears in neither the style-src directive nor the default-src directive",
        "Refused to apply a stylesheet because its hash, its nonce, or 'unsafe-inline' does not appear in the style-src directive",
        "page refusal during screenshot",
      );
      return Buffer.alloc(0);
    },
  };

  await screenshotFailureEvidence(page, "not-written.png", policyBlocks);
  assert.deepEqual(policyBlocks, ["page refusal before screenshot", "page refusal during screenshot"]);
});

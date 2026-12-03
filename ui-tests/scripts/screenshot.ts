// Screenshots of one page of a running daemon, for a pull request's before
// and after images (development.md §13.8). `just screenshot` starts the daemon
// on scratch folders and runs this.
//
// Usage: node ui-tests/scripts/screenshot.ts <base URL> <path> <out dir> <name> [selector]
//
// Writes <name>-1280-light.png, <name>-1280-dark.png, <name>-390-light.png
// and <name>-390-dark.png into <out dir>: full-page shots of a 1280×800 and a
// 390×844 window, with the color scheme set as a browser sets it and motion
// reduced, so no transition is caught half-way. Each shot waits for the
// network to go quiet and for [selector] (default: the page's `main`) to show.
// Prints each file's path. Runs in Chromium, which `just setup` installs.

import { mkdirSync } from "node:fs";
import { hostname } from "node:os";
import { join } from "node:path";

import { chromium } from "playwright";

const [base, path, out, name, selector = "main"] = process.argv.slice(2);
if (!base || !path || !out || !name) {
  console.error("usage: node ui-tests/scripts/screenshot.ts <base URL> <path> <out dir> <name> [selector]");
  process.exit(2);
}
const url = new URL(path, base).href;

// The hub's own card, its attention links and the header name this machine by
// the operating system's host name, which `[agent] hostname` doesn't change
// (#1980). A screenshot shows neutral demo data only (development.md §13.9),
// so every text that holds the host name, or its short form before the first
// `.`, shows `demo-hub` instead. The full name goes first, so its short form
// isn't left with the domain after it.
const HOST = hostname();
const REAL_NAMES = [HOST, HOST.split(".")[0] ?? ""].filter((n, i, all) => n !== "" && all.indexOf(n) === i);
const DEMO_HUB = "demo-hub";

const SIZES = [
  [1280, 800],
  [390, 844],
] as const;
const SCHEMES = ["light", "dark"] as const;

mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
try {
  for (const [width, height] of SIZES) {
    for (const scheme of SCHEMES) {
      const context = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, reducedMotion: "reduce" });
      const page = await context.newPage();
      await page.goto(url, { waitUntil: "networkidle" });
      await page.locator(selector).first().waitFor({ state: "visible", timeout: 15_000 });
      await page.evaluate(
        ([names, to]) => {
          const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
          for (let node = walk.nextNode(); node; node = walk.nextNode()) {
            let text = node.nodeValue ?? "";
            for (const from of names) text = text.split(from).join(to);
            if (text !== node.nodeValue) node.nodeValue = text;
          }
        },
        [REAL_NAMES, DEMO_HUB] as const,
      );
      await page.evaluate(() => document.fonts.ready);
      // A last moment for layout after the text changed.
      await page.waitForTimeout(500);
      const file = join(out, `${name}-${width}-${scheme}.png`);
      await page.screenshot({ path: file, fullPage: true });
      console.log(file);
      await context.close();
    }
  }
} finally {
  await browser.close();
}

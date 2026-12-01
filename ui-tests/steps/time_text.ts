// Journey steps for the shared time text in the gallery (#1882): each
// instant reads as its age against the demo's clock, the instant itself in a
// time element, and one that can't be read stands as it came, with none.

import { Then } from "@cucumber/cucumber";
import type { DataTable } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { demoSection } from "../support/gallery.ts";
import { namePattern } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";

Then(
  "the {string} demo shows these times, in order:",
  async function (this: BrowserWorld, component: string, expected: DataTable) {
    const rows = expected.hashes();
    const items = demoSection(this.page, component).getByRole("listitem");
    await expect(items).toHaveCount(rows.length);
    for (const [place, row] of rows.entries()) {
      const item = items.nth(place);
      await expect(item).toHaveText(namePattern(row.reads ?? ""));
      const time = item.getByRole("time");
      if (row.instant) {
        await expect(time).toHaveCount(1);
        await expect(time).toHaveAttribute("datetime", row.instant);
      } else {
        await expect(time).toHaveCount(0);
      }
    }
  },
);

// Steps for the hub recovery-mode journey (features/ui/hub_recovery.feature;
// decision 137). The scenario seeds only the recovery marker, as a restored
// hub's database would, then exercises the person-facing page.

import assert from "node:assert/strict";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

import { Given, Then } from "@cucumber/cucumber";

import { askHub } from "./approving_machines.ts";
import type { BrowserWorld } from "../support/world.ts";

/** Puts one proved floor in the hub's recovery table. */
Given("the hub is in recovery mode", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "no Given started a hub of the scenario's own");
  const database = new DatabaseSync(path.join(this.ownServer.scratch, "data", "ladderback.db"));
  try {
    database.exec("PRAGMA busy_timeout = 5000");
    database
      .prepare("INSERT INTO hub_recovery_floors (repo_id, holder, epoch, expires_at, held) VALUES (?, ?, ?, ?, ?)")
      .run("07".repeat(32), "018f0000-0000-7000-8000-0000000000e1", 2, Date.now() + 86_400_000, 1);
  } finally {
    database.close();
  }
  const answer = await askHub(this, "/api/v1/hub/recovery");
  assert.equal(answer.status, 200, `the hub's recovery state could not be read: ${answer.text}`);
  assert.deepEqual(JSON.parse(answer.text), {
    recovering: true,
    "needs-handover": false,
    "hold-unreadable": false,
  });
});

/**
 * The hub answers it is in recovery mode because it runs on another computer
 * than its data folder records, where only `ladderback hub-recover` ends it
 * (decision 137). The answer is scripted: a real hub would need another
 * computer's identifier recorded in its data folder.
 */
Given("the hub is in recovery mode on another computer than its data folder records", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/recovery", async (route) => {
      if (route.request().method() === "GET") {
        await route.fulfill({ json: { recovering: true, "needs-handover": true } });
      } else {
        await route.fallback();
      }
    });
  });
});

/**
 * The hub answers that its recovery hold still runs, `left` seconds to go,
 * or that its file can't be read (decision 185), as `hold` says at each
 * read. The answer is scripted: nothing in this release writes the hold, so
 * a real hub has none. Recovery mode is the real hub's, so a confirmation
 * still reaches it.
 */
function holdAnswered(world: BrowserWorld, hold: () => Record<string, unknown>): void {
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/recovery", async (route) => {
      if (route.request().method() === "GET") {
        const real = await route.fetch();
        await route.fulfill({ response: real, json: { ...(await real.json()), ...hold() } });
      } else {
        await route.fallback();
      }
    });
  });
}

Given("the hub's recovery hold has {int} seconds left", function (this: BrowserWorld, left: number) {
  holdAnswered(this, () => ({ "hold-seconds-left": left }));
});

/**
 * The hold runs when the page is read, and has run by the time the person
 * confirms: the page must read it again rather than say what it read first.
 */
Given(
  "the hub's recovery hold has {int} seconds left, and has run once recovery mode ends",
  function (this: BrowserWorld, left: number) {
    let ended = false;
    holdAnswered(this, () => (ended ? {} : { "hold-seconds-left": left }));
    this.contextRoutes.push(async (context) => {
      await context.route("**/api/v1/hub/recovery/confirmation", async (route) => {
        ended = true;
        await route.fallback();
      });
    });
  },
);

Given("the hub can't read its recovery hold", function (this: BrowserWorld) {
  holdAnswered(this, () => ({ "hold-unreadable": true }));
});

/**
 * The hold runs at the page's first read, and has run by its next: the
 * page, left open, must read it again and say it ended by itself.
 */
Given(
  "the hub's recovery hold has {int} seconds left, and has run by the page's next read",
  function (this: BrowserWorld, left: number) {
    let reads = 0;
    holdAnswered(this, () => (reads++ === 0 ? { "hold-seconds-left": left } : {}));
  },
);

// Nothing on the page offers to end or shorten the hold: no button or link
// names it.
Then("the page offers no button or link about the recovery hold", async function (this: BrowserWorld) {
  const named = /hold|recovery wait/i;
  for (const role of ["button", "link"] as const) {
    const offered = this.page.getByRole(role, { name: named });
    assert.equal(await offered.count(), 0, `the page offers a ${role} about the recovery hold`);
  }
});

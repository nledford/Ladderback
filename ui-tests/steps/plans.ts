// Steps of the Plans page (features/ui/plans.feature and the @ui scenarios
// of features/planning/plan_leaves_out.feature): typing over what a field
// holds, a plan over the folder that holds the data folder and what its form
// says of it, a plan's row gone from the list, the run the scheduler planned
// for a saved plan, and the change form of a plan on a page whose names a
// pseudolocale transformed. Elements are found by role and accessible name,
// as in every journey, or by a plan's ID, which is data no catalog changes.

import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

import { Given, Then, When } from "@cucumber/cucumber";
import type { Request, Route } from "playwright";

import { expect } from "../support/expect.ts";
import { journey, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { patienceMs, untilStepLimit } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { plannedRun, rowNamed, serveDemoPlans } from "./live.ts";
import { expand } from "./repositories.ts";

// The reads of the plans list each world's daemon holds back, as the page's
// requests, and what lets them go, so a step can release them and wait until
// the page has the answers.
interface HeldReads {
  requests: Request[];
  release: () => void;
}
const heldReads = new WeakMap<BrowserWorld, HeldReads>();

// A second plan over the system's temporary folder, which holds the scratch
// folder and so the daemon's data folder in it. It is only opened, never
// run.
Given(
  "a demo plan {string} with a scratch repository, and a plan {string} over the folder that holds Ladderback's data folder",
  async function (this: BrowserWorld, plan: string, data: string) {
    const over = ["[[plans]]", `id = ${JSON.stringify(data)}`, 'repository = "demo"', `sources = [${JSON.stringify(tmpdir())}]`, ""];
    await serveDemoPlans(this, [plan], "tiny", {}, {}, {}, over);
  },
);

// The plan's sources line, as serveDemoPlans wrote it, comes to name the
// system's temporary folder, as a person edits the file by hand. The daemon
// reads its configuration afresh for every request.
When(
  "the configuration file is changed so the plan {string} backs up the folder that holds Ladderback's data folder",
  async function (this: BrowserWorld, plan: string) {
    assert.ok(this.ownServer, "this scenario's daemon was never started");
    const file = path.join(this.ownServer.scratch, "config", "config.toml");
    const config = await readFile(file, "utf8");
    const line = `sources = [${JSON.stringify(path.join(this.ownServer.scratch, "source"))}]`;
    assert.ok(config.includes(`id = ${JSON.stringify(plan)}\nrepository = "demo"\n${line}`), `the plan ${plan} has no line ${line}`);
    await writeFile(file, config.replace(line, `sources = [${JSON.stringify(tmpdir())}]`));
  },
);

// What a screen reader reads after the group's legend as it enters the group.
Then("the form's group {string} is described as saying {string}", async function (this: BrowserWorld, name: string, text: string) {
  const words = new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  await expect(this.page.getByRole("group", { name, exact: true })).toHaveAccessibleDescription(words);
});

Then("the form's group {string} has no description", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("group", { name, exact: true })).toHaveAccessibleDescription("");
});

// The page reads the plans list when it opens, and again once a plan is
// saved; the step holds back every read after the first until "the daemon has
// answered the held reads of the plans list" lets them go, so the reader can
// leave the form or the page before a saved plan's list comes back, however
// long the walk there takes. A read the page makes after that goes through.
Given("the daemon holds back its answer to each read of the plans list after the first", function (this: BrowserWorld) {
  let reads = 0;
  const { promise: released, resolve: release } = Promise.withResolvers<void>();
  const held: HeldReads = { requests: [], release };
  heldReads.set(this, held);
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/plans",
      async (route) => {
        if (route.request().method() === "GET") {
          reads += 1;
          if (reads > 1) {
            held.requests.push(route.request());
            await released;
          }
        }
        await route.continue();
      },
    );
  });
});

// Every read of the plans list after the first, the one a save makes among
// them, is answered by `answer` instead of the daemon.
function answerReadsAfterFirst(world: BrowserWorld, answer: (route: Route) => Promise<void>): void {
  let reads = 0;
  world.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/plans",
      async (route) => {
        if (route.request().method() === "GET") {
          reads += 1;
          if (reads > 1) return answer(route);
        }
        await route.continue();
      },
    );
  });
}

// The daemon refuses the list as it does when it can't read the
// configuration file (503 config-unavailable).
Given("the daemon refuses each read of the plans list after the first", function (this: BrowserWorld) {
  answerReadsAfterFirst(this, (route) =>
    route.fulfill({
      status: 503,
      contentType: "application/json",
      body: JSON.stringify({
        code: "config-unavailable",
        args: { file: { type: "text", value: "/etc/ladderback/config.toml" } },
      }),
    }),
  );
});

// The read of one plan, the one its Change button makes, is refused as the
// list's is when the daemon can't read the configuration file.
Given("the daemon refuses the read of the plan {string}", function (this: BrowserWorld, id: string) {
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === `/api/v1/plans/${encodeURIComponent(id)}`,
      async (route) => {
        if (route.request().method() !== "GET") return route.continue();
        await route.fulfill({
          status: 503,
          contentType: "application/json",
          body: JSON.stringify({
            code: "config-unavailable",
            args: { file: { type: "text", value: "/etc/ladderback/config.toml" } },
          }),
        });
      },
    );
  });
});

// The read is lost on its way, as when the daemon has stopped.
Given("each read of the plans list after the first reaches no daemon", function (this: BrowserWorld) {
  answerReadsAfterFirst(this, (route) => route.abort("connectionrefused"));
});

// Lets the held reads go, then waits until the page has each one's whole
// answer and has done what it does with it: a saved plan's page closes the
// form on the answer, then moves focus a timer later, so the step lets the
// page's queued timers and a frame run. The reads it lets go are the ones
// that have reached the daemon by then: a scenario walks the page between
// the save and this step, so the save's read is among them.
When("the daemon has answered the held reads of the plans list", async function (this: BrowserWorld) {
  const held = heldReads.get(this);
  assert.ok(held !== undefined && held.requests.length > 0, "the daemon held back no read of the plans list");
  held.release();
  for (const request of held.requests) {
    const response = await request.response();
    assert.ok(response, `the read of the plans list at ${request.url()} got no answer`);
    await response.finished();
  }
  await this.page.evaluate(
    () =>
      new Promise<void>((done) => {
        setTimeout(() => setTimeout(() => requestAnimationFrame(() => done()), 0), 0);
      }),
  );
});

When("I select all the text and type {string}", async function (this: BrowserWorld, text: string) {
  const keys = journey(this.page);
  await keys.press("ControlOrMeta+A");
  await keys.type(await expand(this, text));
});

// A plan deleted leaves the table as soon as the page has read the list again.
Then("the table {string} has no row {string}", async function (this: BrowserWorld, name: string, row: string) {
  const rows = rowNamed(this, name, row);
  await untilStepLimit(
    `the rows ${row} of the table ${name} go down to 0`,
    () => rows.count(),
    (count) => count === 0,
  );
});

// The cell of a plan's next run gives in its `<time datetime>` the run the
// daemon planned, as the plans list sends it: a saved plan's list is read
// again as soon as the daemon answers, and the scheduler plans its run a
// moment later.
Then("the row {string} of the table {string} shows a next run", async function (this: BrowserWorld, row: string, name: string) {
  const found = rowNamed(this, name, row).first();
  await untilStepLimit(
    `the daemon's planned run of ${row} is the datetime of a cell of the row ${row} of the table ${name}`,
    async () => {
      const planned = await plannedRun(this, row);
      const given = await found
        .getByRole("cell")
        .evaluateAll((cells) => cells.map((cell) => cell.querySelector("time")?.getAttribute("datetime") ?? null))
        .catch((): (string | null)[] => []);
      return { planned, given };
    },
    ({ planned, given }) => planned !== null && given.includes(planned),
  );
});

// The configuration file the scenario's daemon saved still gives the plan
// its interval: what a save keeps is what the next start of the daemon reads.
Then("the plan {string} still runs every {string}", async function (this: BrowserWorld, plan: string, every: string) {
  assert.ok(this.ownServer, "this scenario's daemon was never started");
  const config = await readFile(path.join(this.ownServer.scratch, "config", "config.toml"), "utf8");
  const table = config
    .split(/^\[\[plans\]\]$/m)
    .slice(1)
    .find((each) => each.includes(`id = ${JSON.stringify(plan)}`));
  assert.ok(table, `the configuration file has no plan ${plan}:\n${config}`);
  assert.ok(table.includes(`every = ${JSON.stringify(every)}`), `the plan ${plan} doesn't run every ${every}:\n${table}`);
});

// For a page whose buttons a pseudolocale named: the first button of the row
// the plan's ID heads.
When("I press Tab until focus is on the first button of the plan {string}", async function (this: BrowserWorld, plan: string) {
  const button = this.page
    .getByRole("row")
    .filter({ has: this.page.getByRole("rowheader", { name: namePattern(plan) }) })
    .getByRole("button")
    .first();
  await button.waitFor({ timeout: patienceMs() });
  await pressUntilFocused(this.page, "Tab", button, `the first button of the plan ${plan}`);
});

// The change form of a plan is headed, and named, by the plan's ID, and
// shows once the plan is read.
Then("the page shows the form of the plan {string}", async function (this: BrowserWorld, plan: string) {
  const pattern = new RegExp(plan.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  await this.page.getByRole("heading", { level: 2, name: pattern }).waitFor({ timeout: patienceMs() });
  await this.page.getByRole("form", { name: pattern }).getByRole("textbox").first().waitFor({ timeout: patienceMs() });
});

// Steps for the start page's warning of scheduled plans whose failed backups
// no notification rule would tell (features/ui/start_page.feature; #1730).
// Each Given serves the plans on the daily schedule, with the rules the
// scenario names; a channel's address is read from the environment, or the
// keyring, only when a message is sent, and no scenario sends one.

import assert from "node:assert/strict";

import { Given, Then } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { patienceMs, untilSettled, untilStepLimit } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { serveDemoPlans } from "./live.ts";

// How long a check that the page shows no warning gives one on its way out:
// a check that something isn't there keeps a window of its own rather than
// the step's limit (#1104).
const GONE_MS = 10_000;

// Each scenario's first status answer the page was given, once it has been.
const statusRead = new WeakMap<BrowserWorld, Promise<void>>();

// Watches for the page's first status answer, from the browser's start, so a
// check that the page shows no warning comes after the answer it is drawn
// from.
function watchStatus(world: BrowserWorld): void {
  const { promise, resolve } = Promise.withResolvers<void>();
  statusRead.set(world, promise);
  world.contextRoutes.push(async (context) => {
    context.on("response", (response) => {
      if (new URL(response.url()).pathname === "/api/v1/status") resolve();
    });
  });
}

const DAILY = { cron: "0 3 * * *" };

/** The `[notifications]` tables of one ntfy channel and the rule `rule`,
 *  which tells it of the failed backups of `plans` (of every plan when it
 *  names none). */
function failuresRule(rule: string, plans: readonly string[], url = 'url-env = "DEMO_NTFY_URL"'): string[] {
  return [
    "[notifications.channels.desk]",
    'kind = "ntfy"',
    url,
    "",
    `[notifications.rules.${JSON.stringify(rule)}]`,
    'events = ["backup.failed"]',
    'channel = "desk"',
    ...(plans.length > 0 ? [`plans = ${JSON.stringify(plans)}`] : []),
    "",
  ];
}

async function serveDaily(world: BrowserWorld, plans: readonly string[], after: readonly string[]): Promise<void> {
  const schedules = Object.fromEntries(plans.map((plan) => [plan, DAILY]));
  await serveDemoPlans(world, plans, "tiny", {}, schedules, {}, after);
}

// The page-wide banner, which has no role of its own (§4.5): the one that
// says a notification rule tells no one, or tells only through the keyring.
function notice(world: BrowserWorld) {
  return world.page
    .locator(".banner")
    .filter({ hasText: /No notification rule tells anyone|are told only through notification channels/ });
}

Given("the plan {string} runs every day and no notification rule", async function (this: BrowserWorld, plan: string) {
  await serveDaily(this, [plan], []);
});

Given(
  "the plans {string}, {string}, {string} and {string} run every day, and a notification rule tells of the failures of {string} only",
  async function (this: BrowserWorld, first: string, second: string, third: string, fourth: string, told: string) {
    await serveDaily(this, [first, second, third, fourth], failuresRule("failures", [told]));
  },
);

Given(
  "the plan {string} runs every day and a notification rule tells of its failures",
  async function (this: BrowserWorld, plan: string) {
    watchStatus(this);
    await serveDaily(this, [plan], failuresRule("failures", []));
  },
);

Given(
  "the plan {string} runs every day and its failures are told only through a channel whose URL is in the keyring",
  async function (this: BrowserWorld, plan: string) {
    await serveDaily(this, [plan], failuresRule("failures", [], 'url-keyring = "ladderback/desk"'));
  },
);

// On a Mac, stands in for the platform fact, as the Full Disk Access steps
// stand in for the probe: the daemon judges by the system it runs on, which
// shares this host, and a Mac's reaches the keyring whenever it runs. There,
// once every scheduled plan's failure is told, its status answer says each is
// told only while the person is logged in, as a Linux daemon's does.
// Elsewhere the daemon's own answer passes through, so the scenario proves
// the composition hands it the system's reach.
Given("the daemon runs where the keyring can't be read while you're logged out", function (this: BrowserWorld) {
  if (process.platform !== "darwin") return;
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/status",
      async (route) => {
        if (route.request().method() !== "GET") return route.continue();
        const response = await route.fetch();
        const body = (await response.json()) as {
          plans?: { id: string }[];
          "untold-failures"?: { state: string; plans?: string[] };
        };
        const said = body["untold-failures"]?.state;
        if (said === "covered" || said === "keyring-while-logged-out") {
          body["untold-failures"] = {
            state: "keyring-while-logged-out",
            plans: (body.plans ?? []).map((plan) => plan.id),
          };
        }
        await route.fulfill({ response, json: body });
      },
    );
  });
});

Then("a notice says {string}", async function (this: BrowserWorld, sentence: string) {
  await expect(notice(this)).toHaveCount(1, { timeout: patienceMs() });
  // Fluent isolates each argument (U+2068, U+2069), which a reader never sees.
  const words = (await notice(this).textContent())?.replaceAll(/[\u2068\u2069]/g, "") ?? "";
  assert.ok(words.includes(sentence), `the notice says ${JSON.stringify(words)}`);
});

// The daemon's own answer, read first, so the page's lack of a warning below
// is one it has had time to draw from that answer, not a page still reading.
Then("the daemon says every scheduled plan's failed backup would be told", async function (this: BrowserWorld) {
  assert.ok(this.baseUrl, "this scenario's daemon was never started");
  const url = new URL("/api/v1/status", this.baseUrl);
  const state = await untilStepLimit(
    "the daemon's status answer",
    async () => {
      const response = await fetch(url, { headers: { Origin: url.origin } });
      if (!response.ok) return null;
      const status = (await response.json()) as { "untold-failures"?: { state: string } };
      return status["untold-failures"]?.state ?? null;
    },
    (read) => read !== null,
  );
  assert.equal(state, "covered");
});

Then("no notice says a notification rule tells no one of a failed backup", async function (this: BrowserWorld) {
  const read = statusRead.get(this);
  assert.ok(read, "the scenario never watched for the page's status answer");
  await untilSettled(read, "the page never read the daemon's status");
  // The answer reaches the page's code after the route answers it: two frames
  // later, the page has drawn whatever it drew for it.
  await this.page.evaluate(() => {
    const { promise, resolve } = Promise.withResolvers<void>();
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    return promise;
  });
  await expect(notice(this)).toHaveCount(0, { timeout: Math.min(GONE_MS, patienceMs()) });
});

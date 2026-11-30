// Steps of the Full Disk Access journeys (features/ui/full_disk_access.feature):
// what the agent's Full Disk Access probe found, as a Given sets it in the
// daemon's answers, the warning banner every page shows for it, and the steps
// the start page shows. Elements are found by role and accessible name, as in
// every journey; the banner, which has no role (§4.5), by its words.

import assert from "node:assert/strict";

import { Given, Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { patienceMs, untilSettled } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";

// How long a check that the page shows no warning gives one on its way out:
// a check that something isn't there keeps a window of its own rather than
// the step's limit (#1104).
const GONE_MS = 10_000;

// The warning's heading, which names its region.
const WARNING = "Full Disk Access is missing";

type FoundState = "granted" | "missing" | "unknown";

// What the scripted answers say, as the scenario's Givens set it, and whether
// the page has read it yet.
interface Scripted {
  state: FoundState;
  afterCheck: FoundState | null;
  checkHeld: HeldCheck | null;
  opensSettings: boolean;
  read: Promise<void>;
  wasRead: () => void;
}

// The page's next check that the agent holds until a step lets it answer: the
// check once the page has asked it, the step's way to let the agent answer,
// and the answer once the page has it.
interface HeldCheck {
  taken: boolean;
  asked: PromiseWithResolvers<void>;
  answer: PromiseWithResolvers<void>;
  answered: PromiseWithResolvers<void>;
}

// One per scenario: the world is new for each.
const scripted = new WeakMap<BrowserWorld, Scripted>();

// The scenario's answers, set up on its first Given: the daemon's own answer
// on the agent's platform is replaced, so each journey is the same on every
// computer that runs it.
function answers(world: BrowserWorld): Scripted {
  const known = scripted.get(world);
  if (known) return known;
  const { promise: read, resolve: wasRead } = Promise.withResolvers<void>();
  const fresh: Scripted = { state: "unknown", afterCheck: null, checkHeld: null, opensSettings: false, read, wasRead };
  scripted.set(world, fresh);
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/full-disk-access**", async (route) => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (request.method() === "GET" && path === "/api/v1/full-disk-access") {
        await route.fulfill({ json: { state: fresh.state, "opens-settings": fresh.opensSettings } });
        fresh.wasRead();
      } else if (request.method() === "POST" && path === "/api/v1/full-disk-access/check") {
        const held = fresh.checkHeld !== null && !fresh.checkHeld.taken ? fresh.checkHeld : null;
        if (held) {
          held.taken = true;
          held.asked.resolve();
          await held.answer.promise;
        }
        if (fresh.afterCheck !== null) fresh.state = fresh.afterCheck;
        await route.fulfill({ json: { state: fresh.state, "opens-settings": fresh.opensSettings } });
        held?.answered.resolve();
      } else if (request.method() === "POST" && path === "/api/v1/full-disk-access/settings") {
        await route.fulfill({ status: 204 });
      } else {
        await route.fulfill({ status: 404, json: { code: "not-found" } });
      }
    });
  });
  return fresh;
}

function foundState(word: string): FoundState {
  assert.ok(word === "granted" || word === "missing" || word === "unknown", `unknown Full Disk Access state "${word}"`);
  return word;
}

function warning(world: BrowserWorld) {
  return world.page.getByRole("region", { name: namePattern(WARNING) });
}

// The page-wide banner, which has no role of its own (§4.5): the one banner
// that names Full Disk Access.
function banner(world: BrowserWorld) {
  return world.page.locator(".banner").filter({ hasText: /Full Disk Access/ });
}

Given("the agent has found Full Disk Access {word}", function (this: BrowserWorld, state: string) {
  answers(this).state = foundState(state);
});

Given("the browser runs on the agent's own Mac", function (this: BrowserWorld) {
  answers(this).opensSettings = true;
});

Given("the agent finds the grant when it checks again", function (this: BrowserWorld) {
  answers(this).afterCheck = "granted";
});

// The agent holds its answer to the page's next check until a step lets it
// answer, so a scenario sees the warning's buttons while it waits however long
// its checks take; a fixed wait raced them, which a busy runner lost (#1841).
Given("the agent holds its answer to the page's next check", function (this: BrowserWorld) {
  answers(this).checkHeld = {
    taken: false,
    asked: Promise.withResolvers<void>(),
    answer: Promise.withResolvers<void>(),
    answered: Promise.withResolvers<void>(),
  };
});

// Lets the agent answer the check it held, and waits until the page has it.
When("the agent answers the check it held", async function (this: BrowserWorld) {
  const held = answers(this).checkHeld;
  assert.ok(held, "no Given held the page's next check");
  await untilSettled(held.asked.promise, "the page asked no check for the agent to hold");
  held.answer.resolve();
  await untilSettled(held.answered.promise, "the page never had the answer to the check");
});

// The agent's next probe, before a backup, finds another answer: the page
// learns it on the next page the reader goes to.
When("the agent then finds Full Disk Access {word}", function (this: BrowserWorld, state: string) {
  answers(this).state = foundState(state);
});

Then("the page warns that Full Disk Access is missing", async function (this: BrowserWorld) {
  await warning(this).waitFor({ state: "visible", timeout: patienceMs() });
});

Then("the page lists the steps to grant Full Disk Access", async function (this: BrowserWorld) {
  const steps = warning(this).getByRole("list").getByRole("listitem");
  await steps.first().waitFor({ state: "visible", timeout: patienceMs() });
  assert.ok((await steps.count()) >= 3, `the warning lists ${await steps.count()} steps`);
});

Then(
  "the page shows the Full Disk Access banner, its link {string} leading to the start page",
  async function (this: BrowserWorld, name: string) {
    await expect(banner(this)).toHaveCount(1);
    const link = banner(this).getByRole("link", { name: namePattern(name) });
    await expect(link).toHaveCount(1);
    await expect(link).toHaveAttribute("href", "/");
  },
);

// Not dismissible while the grant is missing (#948): no Dismiss button, nor
// any other.
Then("the Full Disk Access banner offers no button", async function (this: BrowserWorld) {
  await expect(banner(this)).toHaveCount(1);
  await expect(banner(this).getByRole("button")).toHaveCount(0);
});

Then("the page shows no Full Disk Access banner", async function (this: BrowserWorld) {
  await expect(banner(this)).toHaveCount(0);
});

// Only once the page has read what the agent found and drawn what it read: a
// page that never asked, or has yet to handle the answer, would show no
// warning either.
Then("the page doesn't warn of Full Disk Access", async function (this: BrowserWorld) {
  await untilSettled(answers(this).read, "the page never read what the agent found of Full Disk Access");
  // The answer reaches the page's code after the route answers it: two frames
  // later, the page has drawn whatever it drew for it.
  await this.page.evaluate(() => {
    const { promise, resolve } = Promise.withResolvers<void>();
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    return promise;
  });
  // What `untilSettled` left of the step, at most: a window must end in it.
  await expect(warning(this)).toHaveCount(0, { timeout: Math.min(GONE_MS, patienceMs()) });
  await expect(banner(this)).toHaveCount(0, { timeout: Math.min(GONE_MS, patienceMs()) });
});

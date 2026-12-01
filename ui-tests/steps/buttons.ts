// Journey steps for the shared button on the pages (technical design §4.5,
// decision 113): how a page's buttons are drawn, and a page's button busy
// while the daemon answers its press. Role-and-name locators, as everywhere
// in steps/.

import assert from "node:assert/strict";

import { Given, Then, When } from "@cucumber/cucumber";
import type { Request } from "playwright";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { untilSettled } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";

// What each look draws, read from the page's own tokens: a filled button's
// background is its tone, an outlined one's is the page's, edged in its tone.
const LOOKS: Record<string, { fill: string | null; edge: string }> = {
  "filled in Ladder Blue": { fill: "var(--accent)", edge: "var(--accent)" },
  "outlined in Ladder Blue": { fill: null, edge: "var(--accent)" },
  "outlined in the color of errors": { fill: null, edge: "var(--error)" },
  outlined: { fill: null, edge: "var(--muted)" },
};

Then("the button {string} has the look {string}", async function (this: BrowserWorld, name: string, look: string) {
  const wanted = LOOKS[look];
  assert.ok(wanted, `no look "${look}"`);
  const button = this.page.getByRole("button", { name: namePattern(name) });
  await expect(button).toHaveCount(1);
  const found = await button.evaluate((element, wanted) => {
    const colorOf = (value: string) => {
      const probe = document.createElement("span");
      probe.style.color = value;
      element.append(probe);
      const color = getComputedStyle(probe).color;
      probe.remove();
      return color;
    };
    const style = getComputedStyle(element);
    return {
      fill: style.backgroundColor,
      edge: style.borderTopColor,
      edgeStyle: style.borderTopStyle,
      wantedFill: wanted.fill === null ? "rgba(0, 0, 0, 0)" : colorOf(wanted.fill),
      wantedEdge: colorOf(wanted.edge),
    };
  }, wanted);
  assert.equal(found.edgeStyle, "solid", `the edge of "${name}"`);
  assert.equal(found.fill, found.wantedFill, `the fill of "${name}"`);
  assert.equal(found.edge, found.wantedEdge, `the edge of "${name}"`);
});

// Every button, those in closed dialogs too, has the shared button's one
// small corner (`--radius-small`), which no browser draws its own button
// with: a button in the browser's look is named in the failure.
Then("every button on the page is drawn from the tokens, none in the browser's own look", async function (this: BrowserWorld) {
  const native = await this.page.evaluate(() => {
    const probe = document.createElement("div");
    probe.style.borderRadius = "var(--radius-small)";
    document.body.append(probe);
    const corner = getComputedStyle(probe).borderTopLeftRadius;
    probe.remove();
    // A tab is a button too, drawn flat on its list's rule by the tabs'
    // own rules (§4.5, "Tabs"), whose look the tabs' scenarios check; so is
    // a disclosure menu's button, drawn as the navigation's words beside it
    // (decision 152), whose look the disclosure menu's scenarios check.
    return Array.from(document.querySelectorAll("button:not([role='tab']):not(.disclosure-menu-button)"))
      .filter((button) => getComputedStyle(button).borderTopLeftRadius !== corner)
      .map((button) => (button.getAttribute("aria-label") ?? button.textContent ?? "").trim());
  });
  assert.deepEqual(native, [], "buttons drawn in the browser's own look");
});

/** An answer the daemon holds, per scenario and kind: the request once the
 *  page has sent it, the step's way to let the daemon answer it, and how
 *  many such asks the page made. */
interface Held {
  count: number;
  request: Promise<Request>;
  answer: () => void;
}
const held = new WeakMap<BrowserWorld, Map<string, Held>>();

// The daemon holds the page's first ask that `matches` until a step lets it
// answer, so a scenario sees the page's buttons while it waits however long
// its checks take; a fixed wait raced them, which a busy runner lost (#1818).
// Every such ask is counted.
function hold(world: BrowserWorld, kind: string, path: (pathname: string) => boolean, method?: (method: string) => boolean) {
  const request = Promise.withResolvers<Request>();
  const answered = Promise.withResolvers<void>();
  const asked: Held = { count: 0, request: request.promise, answer: answered.resolve };
  const kinds = held.get(world) ?? new Map<string, Held>();
  kinds.set(kind, asked);
  held.set(world, kinds);
  world.contextRoutes.push(async (context) => {
    await context.route(
      (url) => path(url.pathname),
      async (route) => {
        if (method === undefined || method(route.request().method())) {
          asked.count += 1;
          if (asked.count === 1) {
            request.resolve(route.request());
            await answered.promise;
          }
        }
        await route.continue();
      },
    );
  });
}

function heldOf(world: BrowserWorld, kind: string): Held {
  const asked = held.get(world)?.get(kind);
  assert.ok(asked, `no Given held the page's next ${kind}`);
  return asked;
}

// Lets the daemon answer what it held, and waits until the page has the
// answer whole. What the page says of it then waits for the polite region's
// merge window, which the region's steps allow for; the time the daemon takes
// to decide is not theirs to allow for, and an approval that could delete
// snapshots reads the repository again first.
async function answerHeld(world: BrowserWorld, kind: string) {
  const asked = heldOf(world, kind);
  const request = await untilSettled(asked.request, `the page sent no ${kind} for the daemon to hold`);
  asked.answer();
  const response = await untilSettled(request.response(), `the ${kind} got no answer`);
  assert.ok(response, `the ${kind} got no answer`);
  await untilSettled(response.finished(), `the answer to the ${kind} never finished`);
}

const SAVE = "save of a plan";
const TEST = "test of a repository";
const APPROVAL = "approval of a proposal";
const REJECTION = "rejection of a proposal";
const READING = "reading of a plan";
const REPOSITORIES_READING = "reading of the repositories";
const MACHINE_REJECTION = "rejection of a machine";

const isProposal = (decision: string) => (pathname: string) =>
  pathname.startsWith("/api/v1/proposals/") && pathname.endsWith(`/${decision}`);

Given("the daemon holds its answer to the page's next save of a plan", function (this: BrowserWorld) {
  hold(
    this,
    SAVE,
    (pathname) => pathname === "/api/v1/plans" || pathname.startsWith("/api/v1/plans/"),
    (method) => method !== "GET",
  );
});

Given("the daemon holds its answer to the page's next test of a repository", function (this: BrowserWorld) {
  hold(this, TEST, (pathname) => pathname === "/api/v1/repositories/_test");
});

Given("the daemon holds its answer to the page's next approval of a proposal", function (this: BrowserWorld) {
  hold(this, APPROVAL, isProposal("approve"));
});

Given("the daemon holds its answer to the page's next rejection of a proposal", function (this: BrowserWorld) {
  hold(this, REJECTION, isProposal("reject"));
});

Given("the hub holds its answer to the page's next rejection of a machine", function (this: BrowserWorld) {
  hold(this, MACHINE_REJECTION, (pathname) => pathname.startsWith("/api/v1/hub/machines/") && pathname.endsWith("/rejection"));
});

// One plan's table, which a Change button reads to open its form; the list
// of plans is another path.
Given("the daemon holds its answer to the page's next reading of a plan", function (this: BrowserWorld) {
  hold(
    this,
    READING,
    (pathname) => pathname.startsWith("/api/v1/plans/"),
    (method) => method === "GET",
  );
});

// The list of repositories, which Add a plan reads to open its form.
Given("the daemon holds its answer to the page's next reading of the repositories", function (this: BrowserWorld) {
  hold(
    this,
    REPOSITORIES_READING,
    (pathname) => pathname === "/api/v1/repositories",
    (method) => method === "GET",
  );
});

// The page opens a form from the answer once it has it, a few tasks later,
// so the step waits those out before what follows checks the form.
async function answerReading(world: BrowserWorld, kind: string) {
  await answerHeld(world, kind);
  await world.page.evaluate(
    () =>
      new Promise<void>((done) => {
        setTimeout(() => setTimeout(() => requestAnimationFrame(() => done()), 0), 0);
      }),
  );
}

When("the daemon answers the reading it held", async function (this: BrowserWorld) {
  await answerReading(this, READING);
});

When("the daemon answers the reading of the repositories it held", async function (this: BrowserWorld) {
  await answerReading(this, REPOSITORIES_READING);
});

When("the daemon answers the save it held", async function (this: BrowserWorld) {
  await answerHeld(this, SAVE);
});

When("the daemon answers the test it held", async function (this: BrowserWorld) {
  await answerHeld(this, TEST);
});

When("the daemon answers the approval it held", async function (this: BrowserWorld) {
  await answerHeld(this, APPROVAL);
});

When("the daemon answers the rejection it held", async function (this: BrowserWorld) {
  await answerHeld(this, REJECTION);
});

When("the hub answers the rejection of a machine it held", async function (this: BrowserWorld) {
  await answerHeld(this, MACHINE_REJECTION);
});

Then("the page asked to save a plan once", function (this: BrowserWorld) {
  assert.equal(heldOf(this, SAVE).count, 1, "the page's saves of a plan");
});

Then("the page asked to approve the proposal once", function (this: BrowserWorld) {
  assert.equal(heldOf(this, APPROVAL).count, 1, "the page's approvals of the proposal");
});

// Unavailable for now: it says so and stays in the Tab order.
Then("the button {string} is unavailable", async function (this: BrowserWorld, name: string) {
  const button = this.page.getByRole("button", { name: namePattern(name) });
  await expect(button).toHaveCount(1);
  await expect(button).toHaveAttribute("aria-disabled", "true");
  await expect(button).not.toHaveAttribute("disabled");
});

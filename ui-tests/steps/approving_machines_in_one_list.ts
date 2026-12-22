// Steps of approving several machines waiting after the hub's recovery in one
// list (features/ui/approving_machines_in_one_list.feature; §16, decision
// 185). The rows are real machines paired with a token, whose hub answer
// approving_machines_after_a_recovery.ts shapes so they read as machines back
// after the recovery. Those aren't in the hub's intake, so the list's approval
// is answered here: the step keeps what the page asked, and answers as the
// hub would approve it or refuse it. The acceptance suite, the store contract
// and the http tests prove the real path. Elements are found by role and
// accessible name.

import assert from "node:assert/strict";

import { Given, Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { focusComesTo, journey, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";
import { askHub, hubFingerprint, listedMachine, showsFingerprint, shownKey } from "./approving_machines.ts";
import { ofSecondKey } from "./approving_machines_after_a_recovery.ts";
import { ISOLATION_MARKS } from "./pairing_dialog.ts";

const TITLE = "Approve machines back after the recovery";

/** A list's approval as the page asked for it. */
interface Asked {
  machines: { "machine-id": string; key: string }[];
  confirmation: string;
}

/** The approvals the page asked for, per scenario. */
const asked = new WeakMap<BrowserWorld, Asked[]>();

/** Answers the page's approvals of a list with `answer`, keeping each one
 *  asked. */
function answerApprovals(world: BrowserWorld, answer: (body: Asked) => Promise<{ status: number; json: unknown }>): void {
  asked.set(world, []);
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/machines/approvals", async (route) => {
      const body = route.request().postDataJSON() as Asked;
      asked.get(world)?.push(body);
      await route.fulfill(await answer(body));
    });
  });
}

// The machines are really approved, each through the hub's approval of one
// machine, so the reads and the events that follow agree with the answer;
// the page reads only that the hub approved.
Given("the hub approves the list of machines it is asked to", function (this: BrowserWorld) {
  answerApprovals(this, async (body) => {
    const confirmation = await hubFingerprint(this);
    for (const machine of body.machines) {
      const approved = await askHub(this, `/api/v1/hub/machines/${machine["machine-id"]}/approval`, {
        key: machine.key,
        confirmation,
      });
      assert.equal(approved.status, 200, `the hub approved nothing: ${approved.text}`);
    }
    return { status: 200, json: { machines: [] } };
  });
});

Given("the hub refuses the list because {string} no longer waits", function (this: BrowserWorld, hostname: string) {
  answerApprovals(this, async () => {
    const machine = await listedMachine(this, hostname);
    return {
      status: 409,
      json: { code: "approval-not-waiting", args: { machine_id: { type: "text", value: machine["machine-id"] } } },
    };
  });
});

// The hub's refusal names the waiting machine by its machine ID, and the
// registered machine holding its name by its hostname.
Given(
  "the hub refuses the list because {string} holds the name of {string}",
  function (this: BrowserWorld, holder: string, hostname: string) {
    answerApprovals(this, async () => {
      const machine = await listedMachine(this, hostname);
      return {
        status: 409,
        json: {
          code: "approval-name-taken",
          args: {
            machine_id: { type: "text", value: machine["machine-id"] },
            hostname: { type: "text", value: hostname },
            holder: { type: "text", value: holder },
            last_seen: { type: "timestamp", value: { utc_ms: Date.UTC(2026, 10, 21, 9) } },
          },
        },
      };
    });
  },
);

Then(
  "the hub was asked to approve {string} and {string} under the keys it listed, in one request",
  async function (this: BrowserWorld, first: string, second: string) {
    await expect.poll(() => asked.get(this)?.length ?? 0).toBe(1);
    const [request] = asked.get(this) ?? [];
    assert.ok(request, "the page asked the hub nothing");
    const wanted = await Promise.all(
      [first, second].map(async (hostname) => {
        const machine = await listedMachine(this, hostname);
        return { "machine-id": machine["machine-id"], key: machine.key };
      }),
    );
    assert.deepEqual(request.machines, wanted);
    assert.ok(request.confirmation.length > 0, "the page sent no step-up");
  },
);

Then(
  "the dialog {string} shows the key fingerprints {string} and {string} showed",
  async function (this: BrowserWorld, name: string, first: string, second: string) {
    const dialog = this.page.getByRole("dialog", { name: namePattern(name) });
    for (const hostname of [first, second]) await showsFingerprint(dialog, hostname, shownKey(this, hostname));
  },
);

// What the review says under the heading that names the machine, up to the
// next machine's box, past the isolation marks a reader doesn't hear.
Then("the list's review says of {string} {string}", async function (this: BrowserWorld, hostname: string, words: string) {
  const heading = this.page
    .getByRole("dialog", { name: namePattern(TITLE) })
    .getByRole("heading", { name: namePattern(`What pairing changes on ${hostname}`) });
  await expect
    .poll(async () => ((await heading.locator("xpath=..").textContent()) ?? "").replace(ISOLATION_MARKS, ""))
    .toContain(words);
});

Then("the checkboxes {string} and {string} start unchecked", async function (this: BrowserWorld, first: string, second: string) {
  for (const name of [first, second]) {
    await expect(
      this.page.getByRole("dialog", { name: namePattern(TITLE) }).getByRole("checkbox", { name: namePattern(name) }),
    ).not.toBeChecked();
  }
});

/** `words` anywhere in a text, read past the isolation marks around fetched
 *  text a reader doesn't hear. */
function within(words: string): RegExp {
  return new RegExp(namePattern(words).source.replace(/^\^|\$$/g, ""));
}

// What a screen reader hears after the box's name.
Then(
  "the checkbox {string} of the second key is described as saying {string}",
  async function (this: BrowserWorld, name: string, words: string) {
    const box = this.page.getByRole("checkbox", { name: namePattern(await ofSecondKey(this, name)) });
    await expect(box).toHaveAccessibleDescription(within(words));
  },
);

Then(
  "the group {string} in the dialog is described as saying {string}",
  async function (this: BrowserWorld, name: string, words: string) {
    const group = this.page.getByRole("dialog").getByRole("group", { name: namePattern(name) });
    await expect(group).toHaveAccessibleDescription(within(words));
  },
);

Then("focus is on the checkbox {string} of the second key, which is invalid", async function (this: BrowserWorld, name: string) {
  const whole = await ofSecondKey(this, name);
  const box = journey(this.page).byRole("checkbox", { name: namePattern(whole) });
  await focusComesTo(this.page, box, `the checkbox ${JSON.stringify(whole)}`);
  await expect(box).toHaveAttribute("aria-invalid", "true");
});

// Each box of the review whose name begins with `hostname`, by keyboard:
// Tab to it, then Space.
When("I check both {string} checkboxes", async function (this: BrowserWorld, hostname: string) {
  const boxes = this.page
    .getByRole("dialog", { name: namePattern(TITLE) })
    .getByRole("checkbox", { name: new RegExp(`^${namePattern(hostname).source.slice(1, -1)}`) });
  await expect(boxes).toHaveCount(2);
  for (const box of await boxes.all()) {
    await pressUntilFocused(this.page, "Tab", box, `a checkbox "${hostname}, key …"`);
    await journey(this.page).press("Space");
    await expect(box).toBeChecked();
  }
});

Then("the textbox {string} in the dialog still holds the hub key's fingerprint", async function (this: BrowserWorld, name: string) {
  const field = this.page.getByRole("dialog").getByRole("textbox", { name: namePattern(name) });
  await expect(field).toHaveValue(await hubFingerprint(this));
});

// The page decides before it sends, so a request it made would already be
// kept by the time focus has moved.
Then("the hub was asked nothing", function (this: BrowserWorld) {
  const kept = asked.get(this);
  assert.ok(kept, "no step answers the hub's approvals of a list");
  assert.deepEqual(kept, []);
});

// Drawn nowhere and out of the accessibility tree, yet still taking its
// place, so the table under it doesn't move when the button shows.
Then("the button {string} keeps its room, hidden from a screen reader", async function (this: BrowserWorld, name: string) {
  const hidden = this.page.getByRole("button", { name: namePattern(name), includeHidden: true });
  await expect(hidden).toHaveCount(1);
  await expect(hidden).toBeHidden();
  await expect(this.page.getByRole("button", { name: namePattern(name) })).toHaveCount(0);
  const box = await hidden.evaluate((button) => {
    const { width, height } = button.getBoundingClientRect();
    return { width, height };
  });
  assert.ok(box.height > 0 && box.width > 0, `the button "${name}" takes no room: ${JSON.stringify(box)}`);
});

// Not in the accessibility tree at all, hidden or not: the line keeps no room.
Then("the button {string} isn't on the page", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("button", { name: namePattern(name), includeHidden: true })).toHaveCount(0);
});

Then("the dialog {string} doesn't scroll sideways", async function (this: BrowserWorld, name: string) {
  const dialog = this.page.getByRole("dialog", { name: namePattern(name) });
  await expect(dialog).toBeVisible();
  const { scroll, client } = await dialog.evaluate((element) => ({ scroll: element.scrollWidth, client: element.clientWidth }));
  assert.ok(scroll <= client + 1, `the dialog "${name}" scrolls sideways: ${scroll}px of content in ${client}px`);
});

/** The review's box named `name`. */
function reviewBox(world: BrowserWorld, name: string) {
  return world.page.getByRole("dialog", { name: namePattern(TITLE) }).getByRole("checkbox", { name: namePattern(name) });
}

Then("focus is on the checkbox {string} in the dialog, which is invalid", async function (this: BrowserWorld, name: string) {
  const box = journey(this.page).byRole("checkbox", { name: namePattern(name) });
  await focusComesTo(this.page, box, `the checkbox ${JSON.stringify(name)}`);
  await expect(reviewBox(this, name)).toHaveAttribute("aria-invalid", "true");
});

// What a screen reader hears after the box's name.
Then(
  "the checkbox {string} in the dialog is described as saying {string}",
  async function (this: BrowserWorld, name: string, words: string) {
    await expect(reviewBox(this, name)).toHaveAccessibleDescription(within(words));
  },
);

// Marked while the review stays open, with nothing pressed.
Then(
  "the checkbox {string} in the dialog is invalid, described as saying {string}",
  async function (this: BrowserWorld, name: string, words: string) {
    const box = reviewBox(this, name);
    await expect(box).toHaveAttribute("aria-invalid", "true");
    await expect(box).toHaveAccessibleDescription(within(words));
  },
);

// The boxes in the review's order, which is the table's: the later one is
// the one the page names.
Then("focus is on the later of the two {string} checkboxes, which is invalid", async function (this: BrowserWorld, hostname: string) {
  const boxes = this.page
    .getByRole("dialog", { name: namePattern(TITLE) })
    .getByRole("checkbox", { name: new RegExp(`^${namePattern(hostname).source.slice(1, -1)}`) });
  await expect(boxes).toHaveCount(2);
  const later = boxes.nth(1);
  await expect(later).toBeFocused();
  await expect(later).toHaveAttribute("aria-invalid", "true");
  await expect(boxes.nth(0)).not.toHaveAttribute("aria-invalid", "true");
});

// Nothing marks the box before the press while the lists are paused (A3).
Then("the checkbox {string} in the dialog isn't invalid", async function (this: BrowserWorld, name: string) {
  const box = reviewBox(this, name);
  await expect(box).toBeVisible();
  await expect(box).not.toHaveAttribute("aria-invalid", "true");
});

// A refusal a box says is drawn with no live region of its own: the box's
// description says it as the box takes focus, once (A6).
Then("the dialog {string} has no alert, so the box says it once", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("dialog", { name: namePattern(name) }).getByRole("alert")).toHaveCount(0);
});

// Focus a mark made in place didn't take away (WCAG 2.4.3).
Then("focus stays on the textbox {string} in the dialog", async function (this: BrowserWorld, name: string) {
  const field = this.page.getByRole("dialog", { name: namePattern(TITLE) }).getByRole("textbox", { name: namePattern(name) });
  await expect(field).toBeFocused();
});

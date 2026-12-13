// Steps of a machine waiting after the hub's recovery from its Recovery Kit
// (features/ui/approving_machines_after_a_recovery.feature; §16, decision
// 185): the hub's list of machines, shaped on its way to the page so a
// machine that paired with a token reads as one that came back by itself,
// flagged, or doubled under its machine ID with another key. One computer
// can't make two machines under one ID, nor rebuild its hub mid-journey, so
// the hub's own answer is given the flags, as second_computer_refused.ts
// gives it a refusal; the @e2e scenarios of hub_recovery.feature prove the
// real path. Elements are found by role and accessible name.

import { Given, Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { focusComesTo, ISOLATION, journey, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { pressUntilFocusIsOn } from "./accessibility.ts";
import { shownKey, table } from "./approving_machines.ts";
import { ISOLATION_MARKS } from "./pairing_dialog.ts";

/** A listed machine, as far as these steps read and change it. */
interface Listed {
  "machine-id": string;
  hostname: string;
  "name-key": string;
  key: string;
  fingerprint: string;
  status: string;
  recovered?: boolean;
  "shares-name"?: boolean;
  "shares-id"?: boolean;
}

/** How a scenario shapes the hub's list on its way to the page. */
interface Shaping {
  /** Hostnames listed as waiting after the recovery. */
  recovered: Set<string>;
  /** A hostname listed twice under one machine ID, the second time with
   *  another key and fingerprint, both waiting after the recovery. */
  doubled?: string;
  /** The name every waiting machine is listed under, each flagged as
   *  sharing it. */
  sharedName?: string;
  /** Machines paired with a token listed under another machine's name, by
   *  their own: a machine waiting after the recovery under that name is
   *  flagged as sharing it once such a one is listed, as the hub flags it. */
  pairedUnder: Map<string, string>;
}

const shapings = new WeakMap<BrowserWorld, Shaping>();

/** The fingerprint the doubled row's second key is listed with, per
 *  scenario, once the page has read it. */
const secondFingerprints = new WeakMap<BrowserWorld, string>();

/** The scenario's shaping, and the route that applies it, made once: a
 *  second route would answer the page in the first one's place. */
function shaping(world: BrowserWorld): Shaping {
  const known = shapings.get(world);
  if (known !== undefined) return known;
  const given: Shaping = { recovered: new Set(), pairedUnder: new Map() };
  shapings.set(world, given);
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/machines", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
        return;
      }
      const answer = await route.fetch();
      const body = (await answer.json()) as { machines?: Listed[] };
      const machines = body.machines ?? [];
      for (const agent of machines) {
        if (given.recovered.has(agent.hostname)) agent.recovered = true;
      }
      for (const agent of machines) {
        const under = given.pairedUnder.get(agent.hostname);
        if (under === undefined || agent.recovered) continue;
        // Its name key is the hub's own for the name it takes.
        const named = machines.find((other) => other.hostname === under);
        agent.hostname = under;
        agent["name-key"] = named?.["name-key"] ?? agent["name-key"];
        for (const waiting of machines.filter((other) => other.recovered && other.hostname === under)) {
          waiting["shares-name"] = true;
        }
      }
      if (given.sharedName !== undefined) {
        const named = machines.find((other) => other.hostname === given.sharedName);
        for (const agent of machines.filter((agent) => agent.status === "pending")) {
          agent.hostname = given.sharedName;
          agent["name-key"] = named?.["name-key"] ?? agent["name-key"];
          agent.recovered = true;
          agent["shares-name"] = true;
        }
      }
      const first = machines.find((agent) => agent.hostname === given.doubled && agent.status === "pending");
      if (first !== undefined) {
        first.recovered = true;
        first["shares-id"] = true;
        // The first fingerprint's groups in reverse order: another of the
        // same shape, whose first group differs.
        const fingerprint = first.fingerprint.split("-").reverse().join("-");
        secondFingerprints.set(world, fingerprint);
        machines.push({ ...first, key: `${first.key}-second`, fingerprint });
      }
      await route.fulfill({ response: answer, json: body });
    });
  });
  return given;
}

Given("the hub lists {string} as waiting after the recovery", function (this: BrowserWorld, hostname: string) {
  shaping(this).recovered.add(hostname);
});

Given(
  "the hub lists a second {string} under its machine ID with another key, both waiting after the recovery",
  function (this: BrowserWorld, hostname: string) {
    shaping(this).doubled = hostname;
  },
);

Given(
  "the hub lists {string} under the name {string}, paired with a token",
  function (this: BrowserWorld, hostname: string, name: string) {
    shaping(this).pairedUnder.set(hostname, name);
  },
);

// Every button of the table, read by its accessible name past the isolation
// marks, once the table holds `count` of them: no two are the same.
Then(
  "no two of the {int} buttons of the table {string} share a name",
  async function (this: BrowserWorld, count: number, name: string) {
    const names = async (): Promise<string[]> =>
      (
        await table(this, name)
          .getByRole("button")
          .evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label") ?? button.textContent ?? ""))
      ).map((text) => text.replace(ISOLATION_MARKS, "").trim());
    await expect.poll(async () => (await names()).length).toBe(count);
    const read = await names();
    expect(new Set(read).size, `the buttons' names: ${JSON.stringify(read)}`).toBe(count);
  },
);

Then(
  "focus is on the button {string} with the first group of the key {string} showed",
  async function (this: BrowserWorld, name: string, hostname: string) {
    const whole = `${name} ${shownKey(this, hostname).split("-")[0]}`;
    await focusComesTo(
      this.page,
      journey(this.page).byRole("button", { name: namePattern(whole) }),
      `the button ${JSON.stringify(whole)}`,
    );
  },
);

Given("the hub lists both as waiting after the recovery under the name {string}", function (this: BrowserWorld, hostname: string) {
  shaping(this).sharedName = hostname;
});

/** The whole name of the button `name` of the doubled row's second key:
 *  `name` and the first group of that key's fingerprint, as its Key cell
 *  shows it first. */
export async function ofSecondKey(world: BrowserWorld, name: string): Promise<string> {
  await expect.poll(() => secondFingerprints.get(world) ?? "").not.toBe("");
  const group = (secondFingerprints.get(world) ?? "").split("-")[0];
  return `${name} ${group}`;
}

When("I press Tab until focus is on the button {string} of the second key", async function (this: BrowserWorld, name: string) {
  await pressUntilFocusIsOn(this, "Tab", "button", await ofSecondKey(this, name));
});

Then("focus is on the button {string} of the second key", async function (this: BrowserWorld, name: string) {
  const whole = await ofSecondKey(this, name);
  await focusComesTo(
    this.page,
    journey(this.page).byRole("button", { name: namePattern(whole) }),
    `the button ${JSON.stringify(whole)}`,
  );
});

// The rows' text drops the isolation marks around fetched text, which a
// reader doesn't hear.
Then(
  "the table {string} says {string} on {int} rows",
  async function (this: BrowserWorld, name: string, words: string, count: number) {
    await expect
      .poll(async () => {
        const rows = await table(this, name).getByRole("row").allTextContents();
        return rows.filter((text) => text.replace(ISOLATION_MARKS, "").includes(words)).length;
      })
      .toBe(count);
  },
);

// The first of the rows under the shared name, by its keyed Approve button,
// up to the review it opens.
When("I approve the first {string} on the Machines tab, up to its review", async function (this: BrowserWorld, hostname: string) {
  const approve = this.page
    .getByRole("button", { name: new RegExp(`^${ISOLATION}Approve ${ISOLATION}${hostname}${ISOLATION}, key `) })
    .first();
  await approve.waitFor({ state: "visible", timeout: patienceMs() });
  await pressUntilFocused(this.page, "Tab", approve, `the first button "Approve ${hostname}, key …"`);
  await journey(this.page).press("Enter");
});

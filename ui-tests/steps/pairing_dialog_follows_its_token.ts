// Steps of `features/ui/pairing_dialog_follows_its_token.feature`: the
// pairing dialog once a machine pairs with the token it shows (§16,
// decisions 121 and 193): the group of that machine in the dialog, its key
// fingerprint and its buttons, and a machine that pairs with another token.
// Elements are found by role and accessible name, as in every journey; a
// control of the dialog is found in it, since the Machines tab beneath
// holds a button of the same name in the machine's row.

import { Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { focusComesTo, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { hubFingerprint, pairMachine, shownKey, showsFingerprint } from "./approving_machines.ts";

/** The open dialog's one element of `role` named `name`. */
function inDialog(world: BrowserWorld, role: string, name: string): Locator {
  return world.page.getByRole("dialog").getByRole(role as Parameters<Locator["getByRole"]>[0], { name: namePattern(name) });
}

function group(world: BrowserWorld, name: string): Locator {
  return inDialog(world, "group", name);
}

When("a machine named {string} pairs with another token of the hub", async function (this: BrowserWorld, hostname: string) {
  await pairMachine(this, hostname);
});

When("I type a fingerprint that isn't the hub key's", async function (this: BrowserWorld) {
  const zeros = "0000-0000-0000-0000-0000";
  const fingerprint = await hubFingerprint(this);
  await this.page.keyboard.type(fingerprint === zeros ? "1111-1111-1111-1111-1111" : zeros);
});

When(
  "I press Shift+Tab until focus is on the {word} {string} in the dialog",
  async function (this: BrowserWorld, role: string, name: string) {
    const target = inDialog(this, role, name);
    await target.waitFor({ state: "visible", timeout: patienceMs() });
    await pressUntilFocused(this.page, "Shift+Tab", target, `the ${role} "${name}" in the dialog`);
  },
);

Then("focus is on the {word} {string} in the dialog", async function (this: BrowserWorld, role: string, name: string) {
  await focusComesTo(this.page, inDialog(this, role, name), `the ${role} "${name}" in the dialog`);
});

Then("focus is on the group {string}", async function (this: BrowserWorld, name: string) {
  await focusComesTo(this.page, group(this, name), `the group "${name}"`);
});

Then(
  "the group {string} shows the key fingerprint {string} showed",
  async function (this: BrowserWorld, name: string, hostname: string) {
    await showsFingerprint(group(this, name), hostname, shownKey(this, hostname));
  },
);

Then(
  "the group {string} holds the buttons {string} and {string}",
  async function (this: BrowserWorld, name: string, first: string, second: string) {
    for (const button of [first, second]) {
      await expect(group(this, name).getByRole("button", { name: namePattern(button) })).toBeVisible();
    }
  },
);

Then("the group {string} holds no button", async function (this: BrowserWorld, name: string) {
  await expect(group(this, name)).toBeVisible();
  await expect(group(this, name).getByRole("button")).toHaveCount(0);
});

Then(
  "the group {string} holds the buttons {string} and {string}, both unavailable",
  async function (this: BrowserWorld, name: string, first: string, second: string) {
    for (const button of [first, second]) {
      await expect(group(this, name).getByRole("button", { name: namePattern(button) })).toHaveAttribute("aria-disabled", "true");
    }
  },
);

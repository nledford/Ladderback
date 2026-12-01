// Steps of `features/ui/unused_pairing_tokens.feature`: the Machines tab's
// list of the unused pairing tokens, each by its token ID, and Revoke
// (§16, decisions 121 and 193). A row is found by its row header, the token
// ID, and a control by its role and name.

import assert from "node:assert/strict";

import { Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { journey, namePattern } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";
import { pressUntilFocusIsOn, region, tabInDialog, untilRegionSays } from "./accessibility.ts";
import { ownBase } from "./api_tokens.ts";
import { askHub, keepShownKey, runOnMachine, table } from "./approving_machines.ts";
import { ISOLATION_MARKS, madeToken } from "./pairing_dialog.ts";

/** The row of the token the dialog showed in the table `name`. */
function tokenRow(world: BrowserWorld, name: string): Locator {
  const { id } = madeToken(world);
  return table(world, name)
    .getByRole("row")
    .filter({ has: world.page.getByRole("rowheader", { name: namePattern(id) }) });
}

/** The name of the button that revokes the token the dialog showed, and of
 *  its review's confirm. */
function revokeName(world: BrowserWorld): string {
  return `Revoke token ${madeToken(world).id}`;
}

/** The unused tokens the hub lists, as its page reads them. */
async function listedTokens(world: BrowserWorld): Promise<{ "token-id": string; "made-at": string; "expires-at": string }[]> {
  const listed = await askHub(world, "/api/v1/hub/pairing-tokens");
  assert.equal(listed.status, 200, `the hub listed no tokens: ${listed.text}`);
  // The hub's own answer, whose shape `api::PairingTokensDto` fixes.
  const { tokens } = JSON.parse(listed.text) as { tokens: { "token-id": string; "made-at": string; "expires-at": string }[] };
  return tokens;
}

Then("the table {string} lists the token the dialog showed", async function (this: BrowserWorld, name: string) {
  await expect(tokenRow(this, name)).toHaveCount(1);
});

Then("the table {string} no longer lists the token the dialog showed", async function (this: BrowserWorld, name: string) {
  await expect(tokenRow(this, name)).toHaveCount(0);
});

Then("the table {string} lists {string}", async function (this: BrowserWorld, name: string, header: string) {
  await expect(table(this, name).getByRole("rowheader", { name: namePattern(header) })).toHaveCount(1);
});

// Each time is a `<time>` whose machine-readable value is the hub's own.
Then(
  "the table {string} lists only the token the dialog showed, with when it was made and when it lapses",
  async function (this: BrowserWorld, name: string) {
    const { id } = madeToken(this);
    const listed = await listedTokens(this);
    assert.deepEqual(
      listed.map((token) => token["token-id"]),
      [id],
      "the hub lists only the token the dialog showed",
    );
    const [token] = listed;
    assert.ok(token);
    await expect(table(this, name).getByRole("rowheader")).toHaveCount(1);
    const times = tokenRow(this, name).locator("time");
    await expect(times).toHaveCount(2);
    assert.deepEqual(await times.evaluateAll((all) => all.map((time) => time.getAttribute("datetime"))), [
      token["made-at"],
      token["expires-at"],
    ]);
  },
);

Then("the table {string} holds none of the pairing token the dialog showed", async function (this: BrowserWorld, name: string) {
  const { token } = madeToken(this);
  await expect(table(this, name)).toBeVisible();
  const html = await table(this, name).evaluate((found) => found.outerHTML);
  assert.ok(!html.includes(token), "the table holds the pairing token's text");
});

When("I press Tab until focus is on the button that revokes the token the dialog showed", async function (this: BrowserWorld) {
  await pressUntilFocusIsOn(this, "Tab", "button", revokeName(this));
});

Then("focus is on the button that revokes the token the dialog showed", async function (this: BrowserWorld) {
  const name = revokeName(this);
  const keys = journey(this.page);
  await keys.assertFocused(keys.byRole("button", { name: namePattern(name) }), `the button "${name}"`);
});

Then(
  "the review of revoking the token the dialog showed starts on its button {string}",
  async function (this: BrowserWorld, button: string) {
    const review = this.page.getByRole("dialog", { name: namePattern(`${revokeName(this)}?`) });
    await expect(review).toBeVisible();
    await expect(review.getByRole("button", { name: namePattern(button) })).toBeFocused();
  },
);

When(
  "I press Tab until focus is on the review's button that revokes the token the dialog showed",
  async function (this: BrowserWorld) {
    await tabInDialog(this, "button", revokeName(this));
  },
);

Then("the polite region reads that the token the dialog showed was revoked", async function (this: BrowserWorld) {
  const expected = `Token ${madeToken(this).id} is revoked. No machine can pair with it.`;
  await untilRegionSays(await region(this, "polite"), "polite", (said) => said.replace(ISOLATION_MARKS, "") === expected);
});

// A machine that pairs keeps the key it showed, which a later step compares
// with the page's; one refused shows none, and says why.
When("a machine named {string} pairs with the token the dialog showed", async function (this: BrowserWorld, hostname: string) {
  const { token } = madeToken(this);
  const base = ownBase(this);
  const { code, said } = await runOnMachine(this, hostname, ["pair", base, "--hostname", hostname, "--yes"], `${token}\n`);
  machineSaid.set(this, { code, said });
  if (code === 0) keepShownKey(this, hostname, said);
});

/** What the last machine that paired said, and how it ended, per scenario. */
const machineSaid = new WeakMap<BrowserWorld, { code: number | null; said: string }>();

Then("the machine {string} is refused because the token was canceled on the hub", function (this: BrowserWorld, hostname: string) {
  const ran = machineSaid.get(this);
  assert.ok(ran, `${hostname} never paired`);
  assert.notEqual(ran.code, 0, `${hostname} paired:\n${ran.said}`);
  assert.ok(ran.said.includes("This token was canceled on the hub. Make a new one."), ran.said);
});

// Steps of pairing a machine from its own page
// (features/ui/pairing_from_the_machines_page.feature; §16, decision 193):
// hubs of the scenario's own, each a daemon on folders of its own beside the
// scenario's machine, which make a pairing token for their own address, and
// what the machine's Settings shows of them. Elements are found by role and
// accessible name, as in every journey.

import assert from "node:assert/strict";
import type { ChildProcess } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

import { After, Given, Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { tearDown } from "../support/teardown.ts";
import { type BrowserWorld, startServer } from "../support/world.ts";
import { ownBase } from "./api_tokens.ts";
import { ISOLATION_MARKS } from "./pairing_dialog.ts";
import { folders } from "./sign_in.ts";

/** A hub of the scenario's own: its daemon, its folders, its address, its
 *  key's fingerprint and the token it made. */
interface Hub {
  child: ChildProcess;
  scratch: string;
  base: string;
  fingerprint: string;
  token: string;
}

/** The hubs each scenario started, in order: the last made the token the
 *  person pastes. */
const hubs = new WeakMap<BrowserWorld, Hub[]>();

After(async function (this: BrowserWorld) {
  for (const hub of hubs.get(this) ?? []) await tearDown({ daemon: hub.child, scratch: hub.scratch });
  hubs.delete(this);
});

/** Asks `base` for `route` as its own page would with sign-in off. */
async function ask(base: string, route: string, body?: unknown): Promise<{ status: number; text: string }> {
  const answer = await fetch(`${base}${route}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { Origin: base, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: answer.status, text: await answer.text() };
}

function lastHub(world: BrowserWorld): Hub {
  const hub = hubs.get(world)?.at(-1);
  assert.ok(hub, "no Given started a hub");
  return hub;
}

/** The machines `hub` lists. */
async function machinesOf(hub: Hub): Promise<{ fingerprint: string; status: unknown }[]> {
  const listed = await ask(hub.base, "/api/v1/hub/machines");
  assert.equal(listed.status, 200, `the hub listed no machines: ${listed.text}`);
  const { machines } = JSON.parse(listed.text) as { machines: { fingerprint: string; status: unknown }[] };
  return machines;
}

// A hub with sign-in off on loopback, whose plain http address machines on
// this computer may pair over, and a token it made for that address.
Given(/^a (?:second )?hub on another port that made a pairing token for its own address$/, async function (this: BrowserWorld) {
  const scratch = await mkdtemp(path.join(tmpdir(), "ladderback-ui-other-hub-"));
  const { child, url } = await startServer(scratch, folders(scratch), ["--hub", "--listen", "127.0.0.1:0"]);
  const started = hubs.get(this) ?? [];
  hubs.set(this, started);
  // Kept before any check, so the After hook stops it whatever fails.
  const hub: Hub = { child, scratch, base: url, fingerprint: "", token: "" };
  started.push(hub);
  const key = await ask(url, "/api/v1/hub");
  assert.equal(key.status, 200, `the hub's key could not be read: ${key.text}`);
  const { fingerprint } = JSON.parse(key.text) as { fingerprint: string };
  hub.fingerprint = fingerprint;
  const made = await ask(url, "/api/v1/hub/pairing-tokens", { address: url, confirmation: fingerprint });
  assert.equal(made.status, 201, `the hub made no token: ${made.text}`);
  const { token } = JSON.parse(made.text) as { token: string };
  hub.token = token;
});

// Paired through the machine's own route, as its page pairs it.
Given("the daemon is paired with that hub", async function (this: BrowserWorld) {
  const hub = lastHub(this);
  const paired = await ask(ownBase(this), "/api/v1/pairing", { token: hub.token, confirmation: hub.fingerprint });
  assert.equal(paired.status, 201, `the machine didn't pair: ${paired.text}`);
});

// A page the browser doesn't hold to be a secure context, as one that came
// over plain http to an address other than loopback (decision 120).
Given("the browser doesn't treat the page as a secure context", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.addInitScript(() => {
      Object.defineProperty(window, "isSecureContext", { get: () => false, configurable: true });
    });
  });
});

/** The daemon's held answer to the page's first read of a token, per
 *  scenario: the request once the page sent it, and what lets it go. */
const heldReads = new WeakMap<BrowserWorld, { sent: Promise<void>; answer: () => void }>();

// The page's first read of a pasted token waits for its answer until a step
// lets the daemon give it, so the field can change while it is on its way.
Given("the daemon holds its answer to the page's first read of a pairing token", function (this: BrowserWorld) {
  const sent = Promise.withResolvers<void>();
  const answered = Promise.withResolvers<void>();
  heldReads.set(this, { sent: sent.promise, answer: answered.resolve });
  let holding = false;
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/pairing/token", async (route) => {
      if (route.request().method() !== "POST" || holding) {
        await route.fallback();
        return;
      }
      holding = true;
      sent.resolve();
      await answered.promise;
      await route.fallback();
    });
  });
});

When("the daemon answers the read it held", async function (this: BrowserWorld) {
  const held = heldReads.get(this);
  assert.ok(held, "no Given held the daemon's answer");
  await held.sent;
  held.answer();
});

// A status region is announced only when it is in the page before its words
// change (WCAG 4.1.3), so the tab holds it, empty, from the start.
Then("the region {string} holds a status that says nothing yet", async function (this: BrowserWorld, name: string) {
  const status = this.page.getByRole("region", { name: namePattern(name) }).getByRole("status");
  await expect(status).toHaveCount(1);
  await expect(status).toHaveText("");
});

// A person approves the machine on the hub's own page, which the machine
// hears of at its next connection to the hub.
When("the hub approves the machine", async function (this: BrowserWorld) {
  const hub = lastHub(this);
  const listed = await ask(hub.base, "/api/v1/hub/machines");
  assert.equal(listed.status, 200, `the hub listed no machines: ${listed.text}`);
  const { machines } = JSON.parse(listed.text) as { machines: { "machine-id": string; key: string }[] };
  const [machine] = machines;
  assert.ok(machine, "the hub lists no machine");
  const approved = await ask(hub.base, `/api/v1/hub/machines/${machine["machine-id"]}/approval`, {
    key: machine.key,
    confirmation: hub.fingerprint,
  });
  assert.equal(approved.status, 200, `the hub approved nothing: ${approved.text}`);
});

// A paste lands as one insertion, as the browser's own paste does.
When("I paste the hub's pairing token", async function (this: BrowserWorld) {
  await this.page.keyboard.insertText(lastHub(this).token);
});

Then("the dialog {string} shows the hub's address and the fingerprint of its key", async function (this: BrowserWorld, name: string) {
  const hub = lastHub(this);
  const dialog = this.page.getByRole("dialog", { name: namePattern(name) });
  await expect(dialog).toContainText(hub.base);
  const group = dialog.getByRole("group", { name: namePattern("Hub key fingerprint") });
  await expect(group).toBeVisible();
  const spoken = (await group.ariaSnapshot()).replace(ISOLATION_MARKS, "");
  const characters = [...spoken.matchAll(/img "(.)"/g)].map((match) => match[1]).join("");
  assert.equal(characters, hub.fingerprint.replaceAll("-", ""));
});

Then("the hub lists no machine", async function (this: BrowserWorld) {
  assert.deepEqual(await machinesOf(lastHub(this)), []);
});

Then(
  "the page says {string} with the key fingerprint the hub lists for the machine",
  async function (this: BrowserWorld, words: string) {
    // Shown once the hub has answered the pairing, which it then lists.
    const status = this.page.getByRole("status").filter({ hasText: words });
    await expect(status).toBeVisible();
    const listed = await machinesOf(lastHub(this));
    assert.equal(listed.length, 1, `the hub lists ${listed.length} machines`);
    const [machine] = listed;
    assert.ok(machine);
    const group = status.getByRole("group", { name: namePattern("This machine's key fingerprint") });
    const spoken = (await group.ariaSnapshot()).replace(ISOLATION_MARKS, "");
    const characters = [...spoken.matchAll(/img "(.)"/g)].map((match) => match[1]).join("");
    assert.equal(characters, machine.fingerprint.replaceAll("-", ""));
  },
);

Then("the page's alert names the key fingerprints of both hubs and {string}", async function (this: BrowserWorld, command: string) {
  const started = hubs.get(this) ?? [];
  assert.equal(started.length, 2, "two hubs were started");
  const alert = this.page.getByRole("alert").filter({ hasText: command });
  await expect(alert).toBeVisible();
  const said = ((await alert.textContent()) ?? "").replace(ISOLATION_MARKS, "");
  for (const hub of started) assert.ok(said.includes(hub.fingerprint), `the alert doesn't name ${hub.fingerprint}: ${said}`);
});

// The daemon pairs, but its answer never reaches the page, as when the
// connection drops on the way back.
Given("the daemon's answer to the page's pairing is lost on its way back", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/pairing", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      await route.fetch();
      await route.abort("connectionreset");
    });
  });
});

Then("the page's alert says {string}", async function (this: BrowserWorld, words: string) {
  await expect(this.page.getByRole("alert").filter({ hasText: words })).toBeVisible();
});

// Steps of approving, rejecting and removing a machine on the hub's page
// (features/ui/approving_machines.feature and removing_machines.feature;
// §16, decisions 121 and 154): machines of the scenario's own that pair
// with its hub through `ladderback pair`, each on folders of its own, and
// what the Machines tab lists and its reviews show. Elements are found by
// role and accessible name, as in every journey.

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

import { Given, Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { type BrowserWorld, binary, binaryEnv } from "../support/world.ts";
import { ownBase } from "./api_tokens.ts";
import { tabInDialog } from "./accessibility.ts";
import { ISOLATION_MARKS, tabTo } from "./pairing_dialog.ts";
import { folders } from "./sign_in.ts";

/** The key fingerprint each machine showed when it paired, by hostname, per
 *  scenario. */
const shownKeys = new WeakMap<BrowserWorld, Map<string, string>>();

/** What each table read when a step noted it, by its name, per scenario. */
const noted = new WeakMap<BrowserWorld, Map<string, string>>();

/** The folders of the machine named `hostname`, inside the scenario's own
 *  scratch folder, which the After hook of live.ts removes. */
function machineScratch(world: BrowserWorld, hostname: string): string {
  assert.ok(world.ownServer, "no Given started a hub of the scenario's own");
  return path.join(world.ownServer.scratch, `machine-${hostname}`);
}

/** Runs `ladderback args` on the folders of the machine named `hostname`,
 *  with `input` on its standard input: its exit code and what it wrote to
 *  standard error. It waits for `close`, not `exit`, so the standard error
 *  is read to its end before it is returned. */
export async function runOnMachine(
  world: BrowserWorld,
  hostname: string,
  args: string[],
  input = "",
): Promise<{ code: number | null; said: string }> {
  const scratch = machineScratch(world, hostname);
  const child = spawn(binary, args, {
    stdio: ["pipe", "ignore", "pipe"],
    env: binaryEnv(scratch, folders(scratch)),
  });
  let said = "";
  child.stderr.on("data", (chunk: Buffer) => {
    said += chunk;
  });
  child.stdin.end(input);
  const [code] = (await once(child, "close")) as [number | null];
  return { code, said };
}

/** `runOnMachine`, once it succeeded: what it wrote to standard error. */
async function onMachine(world: BrowserWorld, hostname: string, args: string[], input = ""): Promise<string> {
  const { code, said } = await runOnMachine(world, hostname, args, input);
  assert.equal(code, 0, `ladderback ${args.join(" ")} failed:\n${said}`);
  return said;
}

/** Asks the hub for `route` as its own page would with sign-in off, from
 *  its origin, and answers with its status and its body's text: a Given
 *  runs before the scenario's page and its browser context exist, so it
 *  asks outside them. */
export async function askHub(world: BrowserWorld, route: string, body?: unknown): Promise<{ status: number; text: string }> {
  const base = ownBase(world);
  const answer = await fetch(`${base}${route}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { Origin: base, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: answer.status, text: await answer.text() };
}

/** The hub key's fingerprint, which a step-up with sign-in off asks for. */
export async function hubFingerprint(world: BrowserWorld): Promise<string> {
  const answer = await askHub(world, "/api/v1/hub");
  assert.equal(answer.status, 200, `the hub's key could not be read: ${answer.text}`);
  const { fingerprint } = JSON.parse(answer.text) as { fingerprint?: string };
  assert.ok(fingerprint, "the hub's key has no fingerprint");
  return fingerprint;
}

/** A machine named `hostname` pairs with a token the hub's page made, and
 *  waits for approval: the key it showed is kept. */
export async function pairMachine(world: BrowserWorld, hostname: string): Promise<void> {
  const base = ownBase(world);
  const fingerprint = await hubFingerprint(world);
  const made = await askHub(world, "/api/v1/hub/pairing-tokens", { address: base, confirmation: fingerprint });
  assert.equal(made.status, 201, `the hub made no token: ${made.text}`);
  const { token } = JSON.parse(made.text) as { token: string };
  const said = await onMachine(world, hostname, ["pair", base, "--hostname", hostname, "--yes"], `${token}\n`);
  keepShownKey(world, hostname, said);
}

/** Keeps the key the machine named `hostname` showed as it paired, from
 *  what `ladderback pair` wrote, which must name one. */
export function keepShownKey(world: BrowserWorld, hostname: string, said: string): void {
  const key = /This machine's key: ([0-9A-Z-]+)\./.exec(said)?.[1];
  assert.ok(key, `the machine showed no key:\n${said}`);
  const keys = shownKeys.get(world) ?? new Map<string, string>();
  keys.set(hostname, key);
  shownKeys.set(world, keys);
}

export function shownKey(world: BrowserWorld, hostname: string): string {
  const key = shownKeys.get(world)?.get(hostname);
  assert.ok(key, `no machine named ${hostname} paired`);
  return key;
}

/** What a screen reader hears of a fingerprint group named `name`. */
function spokenFingerprint(name: string, fingerprint: string): string {
  const characters = [...fingerprint.replaceAll("-", "")].map((character) => `  - img "${character}"`).join("\n");
  return `- group "${name}":\n${characters}`;
}

export async function showsFingerprint(scope: Locator, hostname: string, fingerprint: string): Promise<void> {
  const name = `${hostname}'s key fingerprint`;
  const group = scope.getByRole("group", { name: namePattern(name) });
  await expect(group).toBeVisible();
  const snapshot = (await group.ariaSnapshot()).trim().replace(ISOLATION_MARKS, "");
  assert.equal(snapshot, spokenFingerprint(name, fingerprint));
}

export function table(world: BrowserWorld, name: string): Locator {
  return world.page.getByRole("table", { name: namePattern(name) });
}

Given("a machine named {string} waits for approval on the hub", async function (this: BrowserWorld, hostname: string) {
  await pairMachine(this, hostname);
});

/** The machine named `hostname` connects to the hub with a config.toml that
 *  maintains the repositories `local` itself, each with an ID, and gives
 *  `unnamed`, which record none, so its report leaves them out: its `Hello`
 *  says so. */
async function saysWhatPairingChanges(world: BrowserWorld, hostname: string, local: string[], unnamed: string[]): Promise<void> {
  const config = path.join(machineScratch(world, hostname), "config");
  await mkdir(config, { recursive: true });
  const entry = (name: string, lines: string[]) =>
    [`[repositories.${name}]`, `repository = "/srv/${name}"`, 'password-env = "DEMO_PASSWORD"', ...lines, ""].join("\n");
  const entries = [
    ...local.map((name, index) => {
      const id = (index + 1).toString(16).padStart(2, "0").repeat(32);
      return entry(name, [`repository-id = "${id}"`, 'maintenance = "local"']);
    }),
    ...unnamed.map((name) => entry(name, [])),
  ];
  await writeFile(path.join(config, "config.toml"), ["schema = 1", "", ...entries].join("\n"));
  await onMachine(world, hostname, ["hub-status"]);
}

Given(
  "a machine named {string} waits for approval on the hub and says what pairing changes on it",
  async function (this: BrowserWorld, hostname: string) {
    await pairMachine(this, hostname);
    await saysWhatPairingChanges(this, hostname, ["photos"], ["spare"]);
  },
);

When("the machine {string} says what pairing changes on it", async function (this: BrowserWorld, hostname: string) {
  await saysWhatPairingChanges(this, hostname, ["photos"], ["spare"]);
});

When(
  "the machine {string} says it maintains {string} itself too",
  async function (this: BrowserWorld, hostname: string, name: string) {
    await saysWhatPairingChanges(this, hostname, ["photos", name], ["spare"]);
  },
);

/** What a dialog's polite regions were given to say since a step listened,
 *  each text as it was set, a repeat again, per scenario. */
const heard = new WeakMap<BrowserWorld, () => Promise<string[]>>();

When("I listen to what the dialog {string} politely says", async function (this: BrowserWorld, name: string) {
  const dialog = this.page.getByRole("dialog", { name: namePattern(name) });
  const said = await dialog.evaluateHandle((element) => {
    const texts: string[] = [];
    for (const region of element.querySelectorAll('[aria-live="polite"]')) {
      new MutationObserver(() => {
        const text = region.textContent ?? "";
        if (text !== "") texts.push(text);
      }).observe(region, { childList: true, characterData: true, subtree: true });
    }
    return texts;
  });
  heard.set(this, async () => (await said.jsonValue()).map((text) => text.replace(ISOLATION_MARKS, "")));
});

// A region a screen reader speaks again is one whose text is set again.
Then("since I listened, the dialog politely said {string} once", async function (this: BrowserWorld, text: string) {
  const listened = heard.get(this);
  assert.ok(listened, "no step listened to a dialog");
  await expect.poll(listened).toEqual([text]);
});

// Six of each list, two more than are named, each name as long as one may be.
Given(
  "a machine named {string} waits for approval on the hub and says the most of what pairing changes on it",
  async function (this: BrowserWorld, hostname: string) {
    await pairMachine(this, hostname);
    const longest = (kind: string) => Array.from({ length: 6 }, (_, index) => `${kind}${index}-`.padEnd(64, "x"));
    await saysWhatPairingChanges(this, hostname, longest("local"), longest("spare"));
  },
);

/** The agent ID and key the hub lists for the machine named `hostname`. */
export async function listedMachine(world: BrowserWorld, hostname: string): Promise<{ "machine-id": string; key: string }> {
  const listed = await askHub(world, "/api/v1/hub/machines");
  assert.equal(listed.status, 200, `the hub listed no machines: ${listed.text}`);
  const { machines } = JSON.parse(listed.text) as { machines: { "machine-id": string; hostname: string; key: string }[] };
  const machine = machines.find((agent) => agent.hostname === hostname);
  assert.ok(machine, `the hub lists no ${hostname}`);
  return machine;
}

/** Approves the waiting machine named `hostname`, as a person would on
 *  another page of the hub, with the step-up. */
export async function approveMachine(world: BrowserWorld, hostname: string): Promise<void> {
  const machine = await listedMachine(world, hostname);
  const approved = await askHub(world, `/api/v1/hub/machines/${machine["machine-id"]}/approval`, {
    key: machine.key,
    confirmation: await hubFingerprint(world),
  });
  assert.equal(approved.status, 200, `the hub approved nothing: ${approved.text}`);
}

Given("a machine named {string} is approved on the hub", async function (this: BrowserWorld, hostname: string) {
  await pairMachine(this, hostname);
  await approveMachine(this, hostname);
});

When("a person approves {string} on another page of the hub", async function (this: BrowserWorld, hostname: string) {
  await approveMachine(this, hostname);
});

When("a person removes {string} on another page of the hub", async function (this: BrowserWorld, hostname: string) {
  const machine = await listedMachine(this, hostname);
  const removed = await askHub(this, `/api/v1/hub/machines/${machine["machine-id"]}/removal`, { key: machine.key });
  assert.equal(removed.status, 204, `the hub removed nothing: ${removed.text}`);
});

Then("the table {string} no longer lists {string}", async function (this: BrowserWorld, name: string, hostname: string) {
  await expect(table(this, name).getByRole("rowheader", { name: namePattern(hostname) })).toHaveCount(0);
});

When(
  "I approve {string} on the Machines tab, typing a fingerprint that doesn't match",
  async function (this: BrowserWorld, hostname: string) {
    const fingerprint = await hubFingerprint(this);
    const zeros = "0000-0000-0000-0000-0000";
    await tabTo(this, "button", `Approve ${hostname}`);
    await this.page.keyboard.press("Enter");
    await tabInDialog(this, "textbox", "Hub key fingerprint");
    await this.page.keyboard.type(fingerprint === zeros ? "1111-1111-1111-1111-1111" : zeros);
    await tabInDialog(this, "button", `Approve ${hostname}`);
    await this.page.keyboard.press("Enter");
  },
);

Then(
  "the table {string} lists {string} with the key fingerprint the machine showed",
  async function (this: BrowserWorld, name: string, hostname: string) {
    const row = table(this, name)
      .getByRole("row")
      .filter({ has: this.page.getByRole("rowheader", { name: namePattern(hostname) }) });
    await showsFingerprint(row, hostname, shownKey(this, hostname));
  },
);

Then("the dialog {string} shows the key fingerprint the machine showed", async function (this: BrowserWorld, name: string) {
  const hostname = /^(?:Approve|Reject|Remove) (.+)\?$/.exec(name)?.[1];
  assert.ok(hostname, `a review named for its machine: ${name}`);
  await showsFingerprint(this.page.getByRole("dialog", { name: namePattern(name) }), hostname, shownKey(this, hostname));
});

// The note names the other machine as fetched text, between isolation marks
// a reader doesn't hear.
Then("the table {string} says {string}", async function (this: BrowserWorld, name: string, words: string) {
  await expect.poll(async () => ((await table(this, name).textContent()) ?? "").replace(ISOLATION_MARKS, "")).toContain(words);
});

Then("the table {string} doesn't say {string}", async function (this: BrowserWorld, name: string, words: string) {
  await expect.poll(async () => ((await table(this, name).textContent()) ?? "").replace(ISOLATION_MARKS, "")).not.toContain(words);
});

When("I note what the table {string} shows", async function (this: BrowserWorld, name: string) {
  const tables = noted.get(this) ?? new Map<string, string>();
  tables.set(name, (await table(this, name).textContent()) ?? "");
  noted.set(this, tables);
});

// Every row and every cell, how long each machine has waited too, as the
// table read when it was noted.
Then("the table {string} shows what it showed when I noted it", async function (this: BrowserWorld, name: string) {
  const before = noted.get(this)?.get(name);
  assert.ok(before !== undefined, `no step noted the table ${name}`);
  assert.equal((await table(this, name).textContent()) ?? "", before);
});

When("I approve {string} on the Machines tab", async function (this: BrowserWorld, hostname: string) {
  const fingerprint = await hubFingerprint(this);
  await tabTo(this, "button", `Approve ${hostname}`);
  await this.page.keyboard.press("Enter");
  await tabInDialog(this, "textbox", "Hub key fingerprint");
  await this.page.keyboard.type(fingerprint);
  await tabInDialog(this, "button", `Approve ${hostname}`);
  await this.page.keyboard.press("Enter");
  await expect(this.page.getByText(`${hostname} is approved.`)).toBeVisible();
});

Then("the page lists no machine waiting for approval", async function (this: BrowserWorld) {
  await expect(table(this, "Waiting for approval")).toHaveCount(0);
  await expect(this.page.getByText("No machine is waiting for approval.")).toBeVisible();
});

Then("the machine {string} is told the hub approved it", async function (this: BrowserWorld, hostname: string) {
  const said = await onMachine(this, hostname, ["hub-status"]);
  assert.match(said, /Connected\. The hub approved this machine\./);
});

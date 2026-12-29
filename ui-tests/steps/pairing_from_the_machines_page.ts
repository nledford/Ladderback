// Steps of pairing a machine from its own page
// (features/ui/pairing_from_the_machines_page.feature; §16, decision 193):
// hubs of the scenario's own, each a daemon on folders of its own beside the
// scenario's machine, which make a pairing token for their own address, and
// what the machine's Settings shows of them. Elements are found by role and
// accessible name, as in every journey.

import assert from "node:assert/strict";
import type { ChildProcess } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { DatabaseSync } from "node:sqlite";
import { tmpdir } from "node:os";
import path from "node:path";

import { After, Given, Then, When } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import { tearDown } from "../support/teardown.ts";
import { type BrowserWorld, startServer } from "../support/world.ts";
import { ownBase } from "./api_tokens.ts";
import { pressUntilFocusIsOn, tabInDialog } from "./accessibility.ts";
import { ISOLATION_MARKS, tabTo } from "./pairing_dialog.ts";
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
  await makeToken(hub);
});

/** `hub` makes the pairing token the person pastes next. */
async function makeToken(hub: Hub): Promise<void> {
  const made = await ask(hub.base, "/api/v1/hub/pairing-tokens", { address: hub.base, confirmation: hub.fingerprint });
  assert.equal(made.status, 201, `the hub made no token: ${made.text}`);
  const { token } = JSON.parse(made.text) as { token: string };
  hub.token = token;
}

Given("that hub made another pairing token for its own address", async function (this: BrowserWorld) {
  await makeToken(lastHub(this));
});

// The same hub makes a fresh token, to pair again with it (decision 259).
Given("the hub makes another pairing token for its own address", async function (this: BrowserWorld) {
  const hub = lastHub(this);
  const made = await ask(hub.base, "/api/v1/hub/pairing-tokens", { address: hub.base, confirmation: hub.fingerprint });
  assert.equal(made.status, 201, `the hub made no token: ${made.text}`);
  const { token } = JSON.parse(made.text) as { token: string };
  hub.token = token;
});

// Paired through the machine's own route, as its page pairs it.
async function pairWith(world: BrowserWorld, consent: boolean): Promise<void> {
  const hub = lastHub(world);
  const paired = await ask(ownBase(world), "/api/v1/pairing", { token: hub.token, confirmation: hub.fingerprint, consent });
  assert.equal(paired.status, 201, `the machine didn't pair: ${paired.text}`);
}

Given("the daemon is paired with that hub", async function (this: BrowserWorld) {
  await pairWith(this, true);
});

Given("the daemon is paired with that hub, refusing its commands", async function (this: BrowserWorld) {
  await pairWith(this, false);
});

/** The hub-pin of the scenario's machine, which keeps the hub it pairs with
 *  and its consent to that hub's commands. */
function ownPin(world: BrowserWorld): string {
  const own = world.ownServer;
  assert.ok(own, "this scenario's daemon was never started");
  return path.join(own.scratch, "data", "hub-pin");
}

// Filled with names this release doesn't know, which it keeps, to the most
// bytes of a pin it reads (64 KiB).
Given("the machine's hub-pin has no room left", function (this: BrowserWorld) {
  const lines: string[] = [];
  const line = (n: number) => `x${String(n).padStart(7, "0")} = 1\n`;
  const kept = readFileSync(ownPin(this), "utf8");
  for (let size = kept.length; size + line(0).length <= 64 * 1024; size += line(0).length) lines.push(line(lines.length));
  writeFileSync(ownPin(this), kept + lines.join(""), { mode: 0o600 });
});

const NOT_KEPT = /This machine paired, but its hub-pin file has no room to keep/;

Then("the page says that the machine kept no consent to the hub's commands", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("main").getByText(NOT_KEPT)).toBeVisible();
});

// The machine reads its hub again every 5 seconds while it waits for the
// approval.
Then("the page no longer says that the machine kept no consent to the hub's commands", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("main").getByText(NOT_KEPT)).toHaveCount(0, { timeout: patienceMs() });
});

// The token was used, so the hub refuses this pairing: the alert is about
// the one before, and goes as this one begins.
When("I pair again with the token I pasted before", async function (this: BrowserWorld) {
  // The review closed onto the button after the field.
  await pressUntilFocusIsOn(this, "Shift+Tab", "textbox", "Pairing token");
  await this.page.keyboard.insertText(lastHub(this).token);
  await tabTo(this, "button", "Read the token");
  await this.page.keyboard.press("Enter");
  await tabInDialog(this, "button", "Pair");
  await this.page.keyboard.press("Enter");
});

// As `ladderback unpair` leaves the machine, which needs its daemon stopped.
When("the machine leaves its hub meanwhile", function (this: BrowserWorld) {
  rmSync(ownPin(this));
});

Then("the machine's hub-pin holds consent to the hub's commands", function (this: BrowserWorld) {
  assert.match(readFileSync(ownPin(this), "utf8"), /^consent = [0-9a-f]{64}$/m);
});

Then("the machine's hub-pin holds no consent to the hub's commands", function (this: BrowserWorld) {
  const pin = readFileSync(ownPin(this), "utf8");
  assert.match(pin, /^hub-key = /m);
  assert.doesNotMatch(pin, /^consent = /m);
});

// A config that refuses hub commands by default, as the pairing dialog's
// offered answer (decision 260; #2221).
Given("the machine's config.toml sets {string} to false", function (this: BrowserWorld, setting: string) {
  const own = this.ownServer;
  assert.ok(own, "this scenario's daemon was never started");
  const folder = path.join(own.scratch, "config");
  mkdirSync(folder, { recursive: true });
  writeFileSync(path.join(folder, "config.toml"), `schema = 1\n\n[agent]\n${setting} = false\n`);
});

// A config.toml the daemon can't read, which offers no consent by default.
Given("the machine's config.toml is unreadable", function (this: BrowserWorld) {
  const own = this.ownServer;
  assert.ok(own, "this scenario's daemon was never started");
  const folder = path.join(own.scratch, "config");
  mkdirSync(folder, { recursive: true });
  writeFileSync(path.join(folder, "config.toml"), "schema = 1\n[agent\n");
});

/** This machine's `hub-pin`, as the daemon wrote it. */
function machinePin(world: BrowserWorld): string {
  assert.ok(world.ownServer, "no Given started a daemon of the scenario's own");
  return readFileSync(path.join(world.ownServer.scratch, "data", "hub-pin"), "utf8");
}

/** The `consent` line bound to the pinned hub key's fingerprint (decision 259). */
function expectedConsentLine(world: BrowserWorld): string {
  const pin = machinePin(world);
  const hubKey = pin
    .split("\n")
    .find((line) => line.startsWith("hub-key = "))
    ?.slice("hub-key = ".length);
  assert.ok(hubKey, `no hub key in the pin: ${pin}`);
  const fingerprint = createHash("sha256").update(Buffer.from(hubKey, "hex")).digest("hex");
  return `consent = ${fingerprint}`;
}

Then("the machine's hub-pin holds consent to its hub's commands, bound to the hub's key", function (this: BrowserWorld) {
  const pin = machinePin(this);
  assert.ok(pin.split("\n").includes(expectedConsentLine(this)), `the pin holds no consent to the pinned hub key: ${pin}`);
});

Then("the machine's hub-pin holds no consent to its hub's commands", function (this: BrowserWorld) {
  const pin = machinePin(this);
  assert.ok(!pin.split("\n").some((line) => line.trimStart().startsWith("consent =")), `the pin holds consent: ${pin}`);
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

/** Writes `text` as the config.toml of the scenario's machine, whose daemon
 *  reads the file again for each token it is asked to read (#2219). */
function writeOwnConfig(world: BrowserWorld, text: string): void {
  const own = world.ownServer;
  assert.ok(own, "this scenario's daemon was never started");
  const folder = path.join(own.scratch, "config");
  mkdirSync(folder, { recursive: true });
  writeFileSync(path.join(folder, "config.toml"), text);
}

Given("the machine's config.toml turns the hub's commands off", function (this: BrowserWorld) {
  writeOwnConfig(this, "schema = 1\n\n[agent]\nallow-hub-commands = false\n");
});

Given("the machine's config.toml can't be read", function (this: BrowserWorld) {
  writeOwnConfig(this, "schema = 1\n\n[agent\n");
});

Given(
  "the machine's config.toml asks to maintain {string} itself and leaves {string} out",
  function (this: BrowserWorld, photos: string, spare: string) {
    writeOwnConfig(
      this,
      [
        "schema = 1",
        "",
        `[repositories.${photos}]`,
        `repository = "/srv/${photos}"`,
        `repository-id = "${"01".repeat(32)}"`,
        'password-env = "DEMO_PASSWORD"',
        'maintenance = "local"',
        "",
        `[repositories.${spare}]`,
        `repository = "/srv/${spare}"`,
        'password-env = "DEMO_PASSWORD"',
        "",
      ].join("\n"),
    );
  },
);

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
  const spoken = (await group.ariaSnapshot({ timeout: patienceMs() })).replace(ISOLATION_MARKS, "");
  const characters = [...spoken.matchAll(/img "(.)"/g)].map((match) => match[1]).join("");
  assert.equal(characters, hub.fingerprint.replaceAll("-", ""));
});

Then("the hub lists no machine", async function (this: BrowserWorld) {
  assert.deepEqual(await machinesOf(lastHub(this)), []);
});

Then(
  "the page says {string} with the key fingerprint the hub lists for the machine",
  async function (this: BrowserWorld, words: string) {
    // Shown once the hub has answered the pairing, which it then lists, as
    // plain text: the announcer says it (§4.5).
    const section = this.page.getByRole("region", { name: namePattern("Pair with a hub") });
    await expect(section.getByText(words)).toBeVisible();
    const listed = await machinesOf(lastHub(this));
    assert.equal(listed.length, 1, `the hub lists ${listed.length} machines`);
    const [machine] = listed;
    assert.ok(machine);
    const group = section.getByRole("group", { name: namePattern("This machine's key fingerprint") });
    const spoken = (await group.ariaSnapshot({ timeout: patienceMs() })).replace(ISOLATION_MARKS, "");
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

/** The key fingerprints of the two hubs a scripted answer names. */
const FORKED_HUB = "7K3Q-M9XD-2RTV-8HFA-QW5N";
const FORKED_OTHER = "4C2B-PX7M-HD9E-6WQR-1T5A";

/** The daemon answers the page's read of how its pairing stands with a
 *  machine paired, approved, and keeping two hubs recovered from one
 *  Recovery Kit: the hub under `number`, then the other under `other`. A
 *  real fork would need two recoveries of a hub; the daemon's side is
 *  proven by the use cases and the HTTP test (decision 212). */
function answersForked(world: BrowserWorld, number: number, other: number, followsNeither: boolean): void {
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/pairing/machine", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
        return;
      }
      await route.fulfill({
        json: {
          hub: { address: "https://hub.example:9443", fingerprint: FORKED_HUB, certificate: "pinned" },
          heard: { approved: true, fingerprint: "9Z8Y-7X6W-5V4T-3S2R-1Q0P" },
          fork: {
            hub: FORKED_HUB,
            number,
            other: FORKED_OTHER,
            "other-number": other,
            "seen-at": "2027-01-15T08:00:00Z",
            "follows-neither": followsNeither,
          },
        },
      });
    });
  });
}

Given(
  "the daemon says its machine follows the hub under recovery {int} and saw another under recovery {int}, from one Recovery Kit",
  function (this: BrowserWorld, number: number, other: number) {
    answersForked(this, number, other, false);
  },
);

Given(
  "the daemon says its machine saw hubs under recoveries {int} and {int} from one Recovery Kit and follows neither",
  function (this: BrowserWorld, number: number, other: number) {
    answersForked(this, number, other, true);
  },
);

/** The scenarios whose scripted hub has taken a connection since it
 *  refused the machine's build, so it refuses no more. */
const passed = new WeakSet<BrowserWorld>();

// The daemon answers the page's read of how its pairing stands with a
// machine paired and approved, whose hub refuses its build, until a step
// lets a connection pass (#2031).
Given(
  "the daemon says its hub, running Ladderback {string}, refuses its machine's {string}",
  function (this: BrowserWorld, hub: string, machine: string) {
    this.contextRoutes.push(async (context) => {
      await context.route("**/api/v1/pairing/machine", async (route) => {
        if (route.request().method() !== "GET") {
          await route.fallback();
          return;
        }
        const refused = passed.has(this) ? {} : { refused: { older: "machine", hub, machine, since: "2027-01-15T08:00:00Z" } };
        await route.fulfill({
          json: {
            hub: { address: "https://hub.example:9443", fingerprint: FORKED_HUB, certificate: "pinned" },
            heard: { approved: true, fingerprint: "9Z8Y-7X6W-5V4T-3S2R-1Q0P" },
            ...refused,
          },
        });
      });
    });
  },
);

// The machine's next connection passes, as after one side's upgrade: the
// daemon's next answer names no refusal.
When("the machine's next connection to its hub passes", function (this: BrowserWorld) {
  passed.add(this);
});

// What the tab shows of how the pairing stands holds while it is paused:
// the words it showed stay, and the new ones aren't there.
Then("the tab says {string} and not {string}", async function (this: BrowserWorld, shown: string, unshown: string) {
  const section = this.page.getByRole("region", { name: namePattern("Pair with a hub") });
  await expect(section.getByText(shown)).toBeVisible();
  await expect(section.getByText(unshown)).toHaveCount(0);
});

Then("the tab shows no warning", async function (this: BrowserWorld) {
  const section = this.page.getByRole("region", { name: namePattern("Pair with a hub") });
  await expect(section.locator(".alert").filter({ has: this.page.getByRole("img", { name: "Warning" }) })).toHaveCount(0);
});

/** The section's Warning alert, as its words read with the isolation marks
 *  around each argument taken out. An alert is no live region and has no
 *  role, so its class finds it, as `alert.ts`'s steps do. */
async function sectionWarning(world: BrowserWorld): Promise<string> {
  const section = world.page.getByRole("region", { name: namePattern("Pair with a hub") });
  const alert = section.locator(".alert").filter({ has: world.page.getByRole("img", { name: "Warning" }) });
  await expect(alert).toHaveCount(1);
  await expect(alert).toBeVisible();
  return ((await alert.textContent()) ?? "").replace(ISOLATION_MARKS, "");
}

/** The warning's sentence refers to the fingerprints listed below it and
 *  holds neither as text: a fingerprint is read only through its labeled
 *  `Fingerprint` (§4.5). */
function assertNoFingerprintIn(said: string): void {
  for (const fingerprint of [FORKED_HUB, FORKED_OTHER]) {
    assert.ok(!said.includes(fingerprint), `the warning holds ${fingerprint} as text: ${said}`);
  }
}

/** The characters `group`'s fingerprint is spoken as. */
async function spokenFingerprint(world: BrowserWorld, name: string): Promise<string> {
  const section = world.page.getByRole("region", { name: namePattern("Pair with a hub") });
  const group = section.getByRole("group", { name: namePattern(name) });
  const spoken = (await group.ariaSnapshot({ timeout: patienceMs() })).replace(ISOLATION_MARKS, "");
  return [...spoken.matchAll(/img "(.)"/g)].map((match) => match[1]).join("");
}

Then(
  "the page's warning names the key fingerprints of both hubs, {string}, {string} and {string}",
  async function (this: BrowserWorld, first: string, second: string, way: string) {
    const said = await sectionWarning(this);
    for (const words of [first, second, way, "listed below"]) {
      assert.ok(said.includes(words), `the warning doesn't say ${words}: ${said}`);
    }
    assertNoFingerprintIn(said);
    assert.equal(await spokenFingerprint(this, "Key fingerprint of the hub this machine follows"), FORKED_HUB.replaceAll("-", ""));
    assert.equal(await spokenFingerprint(this, "Key fingerprint of the other hub"), FORKED_OTHER.replaceAll("-", ""));
  },
);

Then(
  "the page's warning says this machine follows neither hub, naming {string} and {string}",
  async function (this: BrowserWorld, first: string, second: string) {
    const said = await sectionWarning(this);
    for (const words of ["this machine follows neither hub", first, second, "listed below"]) {
      assert.ok(said.includes(words), `the warning doesn't say ${words}: ${said}`);
    }
    assertNoFingerprintIn(said);
    assert.equal(await spokenFingerprint(this, "Key fingerprint of one hub"), FORKED_HUB.replaceAll("-", ""));
  },
);

Then("the page's warning says {string} and {string}", async function (this: BrowserWorld, first: string, second: string) {
  const said = await sectionWarning(this);
  for (const words of [first, second]) {
    assert.ok(said.includes(words), `the warning doesn't say ${words}: ${said}`);
  }
});

/** The operation of the prune a scenario marks as deleting. */
const DELETING_PRUNE = "01900000-0000-7000-8000-0000000000cc";

// A prune on the machine is past its first delete: its mark is in the
// machine's database, written once the daemon started, as a running prune
// writes it (#2214).
Given("a prune of {string} is deleting on the daemon's machine", function (this: BrowserWorld, alias: string) {
  assert.ok(this.ownServer, "no Given started a daemon of the scenario's own");
  const database = new DatabaseSync(path.join(this.ownServer.scratch, "data", "ladderback.db"));
  try {
    database.exec("PRAGMA busy_timeout = 5000");
    database
      .prepare("INSERT INTO maintenance_deleting (op_id, repo_alias, since) VALUES (?, ?, ?)")
      .run(DELETING_PRUNE, alias, Date.now());
  } finally {
    database.close();
  }
  // Its worker's deletion hold, which keeps the mark counting while the
  // worker may delete. The store can't open a read-only one to lock it,
  // and counts its mark as it does one the worker holds; Node can't take
  // the lock itself (#2214).
  const holds = path.join(this.ownServer.scratch, "data", "deleting");
  mkdirSync(holds, { recursive: true, mode: 0o700 });
  writeFileSync(path.join(holds, `${DELETING_PRUNE}.lock`), "", { mode: 0o400 });
});

Then(
  "the page's alert says a prune of {string} is deleting, names its operation, and says to pair once it ends",
  async function (this: BrowserWorld, alias: string) {
    // The dialog's own alert, the one it has, found by the dialog's role
    // and name: an alert is named by no one, and a name on it would be read
    // in place of its words by some screen readers.
    const dialog = this.page.getByRole("dialog", { name: namePattern("Pair with this hub?") });
    const alert = dialog.getByRole("alert");
    await expect(alert).toBeVisible();
    const said = ((await alert.textContent()) ?? "").replace(ISOLATION_MARKS, "");
    assert.ok(said.includes(`A prune of ${alias} (operation ${DELETING_PRUNE}) is deleting`), said);
    assert.ok(said.includes("Pair it once the prune ends"), said);
  },
);

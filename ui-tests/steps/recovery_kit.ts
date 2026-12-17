// Steps of the Recovery Kit's pages (features/ui/recovery_kit.feature; §16,
// decisions 120, "The recovery key", and 121, "The Recovery Kit"): a hub of
// the scenario's own, its recovery seed read from its data folder as the
// hub keeps it, and what the kit's page, its printout, its confirmation, the
// banner and Settings show of it. Elements are found by role and accessible
// name, as in every journey; the seed is checked for in every place it must
// not reach (I4).

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, stat, utimes, writeFile } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { After, Before, Given, Then, When } from "@cucumber/cucumber";
import { type BrowserContext, request } from "playwright";

import { putInBackForwardCache } from "../support/back-forward-cache.ts";
import { expect } from "../support/expect.ts";
import { journey, namePattern } from "../support/keyboard.ts";
import { patienceMs, stepLimit } from "../support/patience.ts";
import { holdsSeed } from "../support/seed.ts";
import { type BrowserWorld, startServer } from "../support/world.ts";
import { ownBase } from "./api_tokens.ts";
import { tabTo } from "./pairing_dialog.ts";
import { untransformed } from "./pseudolocales.ts";
import { folders, setPassword } from "./sign_in.ts";

/** Crockford's base32, as the kit and every fingerprint write it. */
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** The seed's 13 groups of four. */
const GROUPS = 13;

/** The way the kit's page asks for the kit, and for how the kit stands. */
const KIT_PATH = "/api/v1/hub/recovery-kit";

/** How long the hub may take to tell its rules of a view: its watch of the
 *  machines tells them every 30 s, and a webhook answers within a moment. */
const TOLD_WITHIN_MS = 45_000;

/** The scenarios these steps record the hub's answers for. */
const FEATURE = "features/ui/recovery_kit.feature";

/** An answer the hub sent the page. */
interface Answer {
  method: string;
  url: string;
  status: number;
  cacheControl: string | undefined;
  body: string;
}

/** Each scenario's answers from its hub, oldest first. */
const answers = new WeakMap<BrowserWorld, Answer[]>();

/** Each scenario's webhook, and the bodies it was posted. */
const webhooks = new WeakMap<BrowserWorld, { server: Server; url: string; event: string; bodies: string[] }>();

/** What the scenario's hub wrote to its standard error once it listened. */
const hubLogs = new WeakMap<BrowserWorld, string[]>();

/** The group the confirmation asked for, per scenario. */
const askedGroups = new WeakMap<BrowserWorld, number>();

/** `bits` written five to a character in Crockford's base32, most significant
 *  first, the last character padded with zero bits. */
function crockford(bytes: Uint8Array, characters: number): string {
  let held = 0;
  let count = 0;
  let text = "";
  for (const byte of bytes) {
    held = ((held << 8) | byte) & 0xffff;
    count += 8;
    while (count >= 5) {
      count -= 5;
      text += CROCKFORD[(held >> count) & 31];
    }
  }
  if (count > 0) text += CROCKFORD[(held << (5 - count)) & 31];
  return text.slice(0, characters);
}

/** `text` in groups of four joined by hyphens. */
function grouped(text: string): string {
  return (text.match(/.{1,4}/g) ?? []).join("-");
}

/** The 32 bytes a key file holds as 64 hex digits and a line feed. */
async function keyFile(world: BrowserWorld, name: string): Promise<Buffer> {
  assert.ok(world.ownServer, "no Given started a hub of the scenario's own");
  const text = await readFile(path.join(world.ownServer.scratch, "data", name), "utf8");
  return Buffer.from(text.trim(), "hex");
}

/** The hub's recovery seed as the kit writes it: 52 characters, no hyphen. */
async function seedText(world: BrowserWorld): Promise<string> {
  return crockford(await keyFile(world, "hub-recovery-seed"), 52);
}

/** The seed's 13 groups. */
async function seedGroups(world: BrowserWorld): Promise<string[]> {
  return grouped(await seedText(world)).split("-");
}

/** The fingerprint of the hub's recovery key, as every screen shows a key's:
 *  the first 100 bits of its SHA-256 in groups of four. */
async function recoveryKeyFingerprint(world: BrowserWorld): Promise<string> {
  const digest = createHash("sha256")
    .update(await keyFile(world, "hub-recovery-key"))
    .digest();
  return grouped(crockford(digest, 20));
}

/** `words` found as they are, anywhere in a text. */
function literally(words: string): RegExp {
  return new RegExp(words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
}

/** The names of the images under `snapshot`, in order: the characters a
 *  fingerprint or the seed is spoken as. */
function imageNames(snapshot: string): string[] {
  return [...snapshot.matchAll(/- img "([^"]*)"/g)].map((match) => match[1] ?? "");
}

// Every answer the hub sends the scenario's pages is kept, so a step can
// find the kit's, and the seed in none of the others.
Before(function (this: BrowserWorld, { pickle }) {
  if (!pickle.uri.endsWith(FEATURE)) return;
  const kept: Answer[] = [];
  answers.set(this, kept);
  this.contextRoutes.push(async (context: BrowserContext) => {
    context.on("response", async (response) => {
      const request = response.request();
      if (!new URL(response.url()).pathname.startsWith("/api/")) return;
      // A response that lands as the scenario closes its context can no
      // longer be read; it is kept as far as it was read, and never fails
      // the scenario from this handler, which no step awaits (#2098).
      const body = await response.text().catch(() => "");
      const headers = await response.allHeaders().catch((): Record<string, string> => ({}));
      kept.push({
        method: request.method(),
        url: response.url(),
        status: response.status(),
        cacheControl: headers["cache-control"],
        body,
      });
    });
  });
});

After(async function (this: BrowserWorld) {
  const webhook = webhooks.get(this);
  if (!webhook) return;
  webhook.server.closeAllConnections();
  webhook.server.close();
  await once(webhook.server, "close");
});

/** Starts the scenario's own hub with sign-in on and `password`, with
 *  `config` as its configuration when given, and keeps what it logs. */
async function startHubWithPassword(
  world: BrowserWorld,
  password: string,
  config?: string,
  env: Record<string, string> = {},
): Promise<void> {
  const scratch = await mkdtemp(path.join(tmpdir(), "ladderback-ui-kit-"));
  await setPassword(scratch, password);
  const dirs = folders(scratch);
  if (config !== undefined) {
    const dir = dirs.LADDERBACK_CONFIG_DIR;
    assert.ok(dir);
    await mkdir(dir, { recursive: true });
    await writeFile(path.join(dir, "config.toml"), config);
  }
  const { child, url } = await startServer(scratch, { ...dirs, ...env }, ["--hub", "--listen", "127.0.0.1:0"]);
  world.ownServer = { child, scratch };
  world.baseUrl = url;
  const log: string[] = [];
  hubLogs.set(world, log);
  child.stderr?.on("data", (chunk: Buffer) => log.push(chunk.toString("utf8")));
}

Given(
  "a webhook listening on loopback that the rule {string} sends {string} to",
  async function (this: BrowserWorld, _rule: string, event: string) {
    const bodies: string[] = [];
    const server = createServer((request, response) => {
      const chunks: Buffer[] = [];
      request.on("data", (chunk: Buffer) => chunks.push(chunk));
      request.on("end", () => {
        bodies.push(Buffer.concat(chunks).toString("utf8"));
        response.writeHead(204).end();
      });
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const { port } = server.address() as AddressInfo;
    webhooks.set(this, { server, url: `http://127.0.0.1:${port}/kit`, event, bodies });
  },
);

Given(
  "a hub with sign-in on and the admin password {string} whose config sends its notifications by that rule",
  async function (this: BrowserWorld, password: string) {
    const webhook = webhooks.get(this);
    assert.ok(webhook, "no Given started a webhook");
    // The channel's URL is a secret, so the configuration names the variable
    // that holds it (§11).
    const config = [
      "schema = 1",
      "",
      "[notifications.channels.ops]",
      'kind = "webhook"',
      'url-env = "LADDERBACK_UI_KIT_WEBHOOK"',
      "",
      "[notifications.rules.kit]",
      `events = [${JSON.stringify(webhook.event)}]`,
      'channel = "ops"',
      "",
    ].join("\n");
    await startHubWithPassword(this, password, config, { LADDERBACK_UI_KIT_WEBHOOK: webhook.url });
  },
);

// The seven days count from the time of the seed's file (decision 121, as
// amended 2026-12-01), which the hub reads at each ask.
Given("the hub's recovery seed was made {int} days ago", async function (this: BrowserWorld, days: number) {
  assert.ok(this.ownServer, "no Given started a hub of the scenario's own");
  const file = path.join(this.ownServer.scratch, "data", "hub-recovery-seed");
  const then = new Date(Date.now() - days * 24 * 60 * 60 * 1000);
  await utimes(file, then, then);
});

// Confirming the kit removes the seed's file, and the hub then says the kit
// is confirmed (decision 121): the steady state a hub's pages are in once its
// one-time setup is done.
Given("the hub's Recovery Kit has been confirmed", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "no Given started a hub of the scenario's own");
  await rm(path.join(this.ownServer.scratch, "data", "hub-recovery-seed"));
});

/** Opens the kit's page and opens the kit with `password`, by keyboard. */
async function openKit(world: BrowserWorld, password: string): Promise<void> {
  await world.open("/recovery-kit");
  await tabTo(world, "textbox", "Admin password");
  await journey(world.page).type(password);
  await journey(world.page).press("Enter");
  await world.page.getByRole("list", { name: namePattern("Recovery seed") }).waitFor({ timeout: patienceMs() });
}

When("I open the Recovery Kit with the password {string}", async function (this: BrowserWorld, password: string) {
  await openKit(this, password);
});

/** The group field's name, "Group 7 of 13", as the page asks for it. */
const GROUP_FIELD = /^\p{Cf}?Group \p{Cf}?(\d+)\p{Cf}? of \p{Cf}?13\p{Cf}?$/u;

When("I go to the Recovery Kit's confirmation", async function (this: BrowserWorld) {
  await this.open("/recovery-kit/confirm");
  await this.page.getByRole("textbox", { name: GROUP_FIELD }).waitFor({ timeout: patienceMs() });
});

/** The number of the group the confirmation asks for, as its field names it. */
async function askedGroup(world: BrowserWorld): Promise<number> {
  const field = world.page.getByRole("textbox", { name: GROUP_FIELD });
  await field.waitFor({ timeout: patienceMs() });
  const name = (
    await field.evaluate(
      (element) => element.getAttribute("aria-label") ?? (element as HTMLInputElement).labels?.[0]?.textContent ?? "",
    )
  ).trim();
  const number = Number(GROUP_FIELD.exec(name)?.[1]);
  assert.ok(number >= 1 && number <= GROUPS, `the field's name is ${JSON.stringify(name)}`);
  askedGroups.set(world, number);
  return number;
}

/** Moves focus to the group's field by keyboard and types `text`. */
async function typeInGroupField(world: BrowserWorld, text: string): Promise<void> {
  const field = world.page.getByRole("textbox", { name: GROUP_FIELD });
  const name = (await field.evaluate((element) => (element as HTMLInputElement).labels?.[0]?.textContent ?? "")).trim();
  await tabTo(world, "textbox", name.replace(/\p{Cf}/gu, ""));
  await journey(world.page).type(text);
}

When("I type a group that isn't the one asked for in the group's field", async function (this: BrowserWorld) {
  const asked = await askedGroup(this);
  const groups = await seedGroups(this);
  const other = groups[asked % GROUPS];
  assert.ok(other && other !== groups[asked - 1], "the seed has no other group");
  await typeInGroupField(this, other);
});

When(
  "I type the group asked for in small letters, with O for 0 and L for 1, in the group's field",
  async function (this: BrowserWorld) {
    const asked = await askedGroup(this);
    const group = (await seedGroups(this))[asked - 1];
    assert.ok(group);
    await typeInGroupField(this, group.toLowerCase().replaceAll("0", "O").replaceAll("1", "L"));
  },
);

Then("the page asks for one group of the 13 by its number", async function (this: BrowserWorld) {
  await askedGroup(this);
});

Then("the group's field is described by {string}", async function (this: BrowserWorld, description: string) {
  const field = this.page.getByRole("textbox", { name: GROUP_FIELD });
  await expect(field).toHaveAccessibleDescription(literally(description));
});

Then("the page offers the textbox {string} apart from the group's field", async function (this: BrowserWorld, name: string) {
  const password = this.page.getByRole("textbox", { name: namePattern(name) });
  await expect(password).toHaveCount(1);
  const group = this.page.getByRole("textbox", { name: GROUP_FIELD });
  await expect(group).toHaveCount(1);
  assert.notEqual(await password.getAttribute("id"), await group.getAttribute("id"));
});

Then("the group's field shows the error {string}", async function (this: BrowserWorld, error: string) {
  const field = this.page.getByRole("textbox", { name: GROUP_FIELD });
  await expect(field).toHaveAccessibleDescription(literally(error));
  await expect(field).toHaveAttribute("aria-invalid", "true");
});

Then("the hub still holds its recovery seed", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "no Given started a hub of the scenario's own");
  await stat(path.join(this.ownServer.scratch, "data", "hub-recovery-seed"));
});

Then("the hub no longer holds its recovery seed", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "no Given started a hub of the scenario's own");
  const file = path.join(this.ownServer.scratch, "data", "hub-recovery-seed");
  await expect
    .poll(
      () =>
        stat(file).then(
          () => true,
          () => false,
        ),
      { timeout: patienceMs(), message: "the hub still holds its recovery seed" },
    )
    .toBe(false);
});

// A screen reader finds the seed's list, one item per group named by its
// number, and in each group one image per character named by it; the hyphens
// between the groups are hidden from it (decision 121, "Accessibility").
Then(
  "the kit shows the hub's recovery seed in 13 groups of four, each group named by its number, a name for each character and none for the hyphens",
  async function (this: BrowserWorld) {
    const groups = await seedGroups(this);
    const list = this.page.getByRole("list", { name: namePattern("Recovery seed") });
    await list.waitFor({ timeout: patienceMs() });
    await expect(list.getByRole("listitem")).toHaveCount(GROUPS);
    for (const [index, group] of groups.entries()) {
      const shown = list.getByRole("group", { name: namePattern(`Group ${index + 1} of ${GROUPS}`) });
      assert.deepEqual(imageNames(await shown.ariaSnapshot()), [...group], `group ${index + 1}`);
    }
    const snapshot = await list.ariaSnapshot();
    assert.ok(!snapshot.includes('"-"') && !/text: -/.test(snapshot), `a screen reader finds a hyphen:\n${snapshot}`);
  },
);

// In any language: the seed's characters are images named by themselves.
Then("the kit shows the hub's recovery seed", async function (this: BrowserWorld) {
  const seed = await seedText(this);
  await expect
    .poll(async () => imageNames(await this.page.getByRole("main").ariaSnapshot()).join(""), { timeout: patienceMs() })
    .toContain(seed);
});

Then("the kit shows the recovery key's fingerprint and the hub key's fingerprint in full", async function (this: BrowserWorld) {
  const recovery = await recoveryKeyFingerprint(this);
  // With the page's session: the hub answers no one else with sign-in on.
  const answer = await this.page.context().request.get(`${ownBase(this)}/api/v1/hub`);
  const { fingerprint } = (await answer.json()) as { fingerprint: string };
  for (const [name, value] of [
    ["Recovery key fingerprint", recovery],
    ["Fingerprint of the hub's key when this kit was made", fingerprint],
  ] as const) {
    const group = this.page.getByRole("group", { name: namePattern(name) });
    assert.deepEqual(imageNames(await group.ariaSnapshot()), [...value.replaceAll("-", "")], name);
  }
});

/** The words of the kit's line whose term is `term`: a definition takes no
 *  name (ARIA), so it is the one in the place of its term, each term of the
 *  kit having one definition. */
async function definition(world: BrowserWorld, term: string): Promise<string> {
  const terms = world.page.getByRole("term");
  await terms.first().waitFor({ timeout: patienceMs() });
  const names = (await terms.allTextContents()).map((name) => name.replace(/\p{Cf}/gu, "").trim());
  const place = names.indexOf(term);
  assert.ok(place >= 0, `the kit has no line "${term}": ${names.join(", ")}`);
  const shown = world.page.getByRole("definition").nth(place);
  return ((await shown.textContent()) ?? "").replace(/\p{Cf}/gu, "").trim();
}

Then(
  "the kit shows the hub's address, today's date and the recovery number {int}",
  async function (this: BrowserWorld, number: number) {
    assert.equal(await definition(this, "Address of the hub when this kit was made"), new URL(ownBase(this)).origin);
    const today = await this.page.evaluate(() => {
      const now = new Date();
      const two = (value: number) => String(value).padStart(2, "0");
      return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
    });
    assert.equal(await definition(this, "Made on"), today);
    assert.equal(await definition(this, "Recovery number"), String(number));
  },
);

Then("the kit lists three numbered steps for recovering the hub", async function (this: BrowserWorld) {
  const steps = this.page.getByRole("list", { name: namePattern("How to recover the hub") });
  await expect(steps.getByRole("listitem")).toHaveCount(3);
  assert.equal(await steps.evaluate((element) => element.localName), "ol");
  await expect(steps.getByRole("listitem").first()).toContainText("ladderback hub-recover");
});

/** The answers of the hub to the page's asks for the kit itself. */
function kitAnswers(world: BrowserWorld): Answer[] {
  return (answers.get(world) ?? []).filter((answer) => answer.method === "POST" && new URL(answer.url).pathname === KIT_PATH);
}

Then("the hub sent the kit with {string}", function (this: BrowserWorld, header: string) {
  const [name, value] = header.split(": ");
  assert.equal(name, "Cache-Control");
  const sent = kitAnswers(this).filter((answer) => answer.status === 200);
  assert.equal(sent.length, 1, `the hub sent the kit ${sent.length} times`);
  assert.equal(sent[0]?.cacheControl, value);
});

Then("the page sent the hub no ask for the Recovery Kit", function (this: BrowserWorld) {
  assert.deepEqual(kitAnswers(this), []);
});

// The address's host and port are the test hub's, not the page's writing, and
// a port's digits can spell a group of four made only of digits: only the
// path, the query and the fragment are checked.
Then("neither the page's title nor its address holds any of the hub's recovery seed", async function (this: BrowserWorld) {
  const groups = await seedGroups(this);
  const address = new URL(this.page.url());
  for (const [place, text] of [
    ["the title", await this.page.title()],
    ["the address", `${address.pathname}${address.search}${address.hash}`],
  ] as const) {
    for (const group of groups) assert.ok(!text.includes(group), `${place} holds a group of the seed: ${text}`);
  }
});

// Its words, its fields and what a screen reader finds hold no group of it.
Then("the page holds none of the hub's recovery seed", async function (this: BrowserWorld) {
  const groups = await seedGroups(this);
  await this.page.getByRole("heading", { level: 1 }).waitFor({ timeout: patienceMs() });
  const shown = await this.page.evaluate(() =>
    [
      document.body.innerText,
      ...[...document.querySelectorAll("input, textarea")].map((field) => (field as HTMLInputElement).value),
    ].join("\n"),
  );
  const heard = imageNames(await this.page.getByRole("main").ariaSnapshot()).join("");
  for (const group of groups) {
    assert.ok(!shown.includes(group), `the page shows the group ${group} of the seed`);
    assert.ok(!heard.includes(group), `a screen reader finds the group ${group} of the seed`);
  }
});

// Hidden or not: the document's text, its fields and the names its elements
// are given, each character's image being named by it, hold no group. The
// text of `script` and `style` elements is left out: the page never writes
// into them, and the loader's script names the build's hashed file names,
// whose hex digits can spell a group of four made only of digits (WebKit,
// main's 198d387e3: the group 4833 inside `web-448334a34637da99_bg.wasm`).
Then("no group of the hub's recovery seed is left in the page's document", async function (this: BrowserWorld) {
  const groups = await seedGroups(this);
  const [text, names] = await this.page.evaluate(() => {
    const written = document.documentElement.cloneNode(true) as HTMLElement;
    for (const element of written.querySelectorAll("script, style")) element.remove();
    return [
      [
        written.textContent ?? "",
        ...[...document.querySelectorAll("input, textarea")].map((field) => (field as HTMLInputElement).value),
      ].join("\n"),
      [...document.querySelectorAll("[aria-label], [alt], [title]")]
        .map((element) => element.getAttribute("aria-label") ?? element.getAttribute("alt") ?? element.getAttribute("title"))
        .join(""),
    ];
  });
  for (const group of groups) {
    assert.ok(!text.includes(group), `the page's document holds the group ${group} of the seed`);
    assert.ok(!names.includes(group), `the names in the page's document spell the group ${group} of the seed`);
  }
});

// The browser's `pagehide` as it puts the page in that cache, which
// Playwright's Chromium keeps off (support/back-forward-cache.ts).
When("the browser puts the page in its back\\/forward cache", async function (this: BrowserWorld) {
  await putInBackForwardCache(this.page);
});

Then("the printout holds the hub's recovery seed and the warning of where a kit can leak", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("list", { name: namePattern("Recovery seed") })).toBeVisible();
  await expect(this.page.getByText(/^Print this kit and keep the paper somewhere safe/)).toBeVisible();
});

Then("the printout holds no navigation, banner, button or link", async function (this: BrowserWorld) {
  for (const role of ["navigation", "banner", "button", "link"] as const) {
    const shown = this.page.getByRole(role);
    const count = await shown.count();
    for (let index = 0; index < count; index += 1) {
      assert.ok(!(await shown.nth(index).isVisible()), `the printout holds a ${role}: ${await shown.nth(index).textContent()}`);
    }
  }
  await expect(this.page.getByRole("contentinfo")).toBeHidden();
});

/** The banners at the top of the hub's pages that say `words`: a banner has
 *  no role, so it is found by its class (`components/banner.rs`). */
function bannersSaying(world: BrowserWorld, words: string) {
  return world.page.locator(".banner").filter({ hasText: literally(words) });
}

Then("the page shows a banner saying {string}", async function (this: BrowserWorld, words: string) {
  await expect(bannersSaying(this, words)).toBeVisible({ timeout: patienceMs() });
});

// The page is read again, and the banner looked for once the hub has said
// how the kit stands and the page has drawn that: before, no banner shows on
// any page.
Then("the page shows no banner saying {string}", async function (this: BrowserWorld, words: string) {
  const stood = this.page.waitForResponse(
    (response) => response.request().method() === "GET" && new URL(response.url()).pathname === KIT_PATH,
    { timeout: patienceMs() },
  );
  await this.page.reload();
  assert.equal((await stood).status(), 200, "the hub didn't say how the kit stands");
  await this.page.getByRole("heading", { level: 1 }).waitFor({ timeout: patienceMs() });
  await this.page.evaluate(() => {
    const { promise, resolve } = Promise.withResolvers<void>();
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    return promise;
  });
  await expect(bannersSaying(this, words)).toHaveCount(0);
});

Then("the link {string} in that banner leads to {string}", async function (this: BrowserWorld, name: string, to: string) {
  const link = this.page.locator(".banner").getByRole("link", { name: namePattern(name) });
  await expect(link).toHaveCount(1);
  await expect(link).toHaveAttribute("href", to);
});

Then("the section {string} says {string}", async function (this: BrowserWorld, name: string, words: string) {
  await expect(this.page.getByRole("region", { name: namePattern(name) })).toContainText(words, { timeout: patienceMs() });
});

Then(
  "the webhook is told {string} once, naming the way {string}",
  stepLimit(TOLD_WITHIN_MS + 5_000),
  async function (this: BrowserWorld, event: string, way: string) {
    const webhook = webhooks.get(this);
    assert.ok(webhook, "no Given started a webhook");
    await expect
      .poll(() => webhook.bodies.length, { timeout: TOLD_WITHIN_MS, message: "the webhook was told nothing" })
      .toBeGreaterThan(0);
    assert.equal(webhook.bodies.length, 1, webhook.bodies.join("\n"));
    const told = JSON.parse(webhook.bodies[0] ?? "{}") as { event?: string; way?: string };
    assert.equal(told.event, event);
    assert.equal(told.way, way);
  },
);

Then(
  "the hub's recovery seed is in none of the hub's log, the webhook's requests, the page's address, title or storage, or any answer the hub sent the page but the kit's",
  async function (this: BrowserWorld) {
    const seed = await seedText(this);
    const hex = (await keyFile(this, "hub-recovery-seed")).toString("hex");
    // With the page's session: the hub answers no one else with sign-in on.
    // On a connection of its own: the hub's 30 s watch puts this read at the
    // daemon's 30 s close of an idle connection (hyper's header read
    // timeout), so the sign-in's pooled one can be reset under it (#2361).
    const fresh = await request.newContext({ storageState: await this.page.context().storageState() });
    let log: { text: string };
    try {
      const read = await fresh.get(`${ownBase(this)}/api/v1/log`);
      assert.equal(read.status(), 200, "the hub's recent log could not be read");
      log = { text: await read.text() };
    } finally {
      await fresh.dispose();
    }
    const storage = await this.page.evaluate(() =>
      [window.localStorage, window.sessionStorage]
        .flatMap((store) => Object.keys(store).map((key) => `${key}=${store.getItem(key) ?? ""}`))
        .join("\n"),
    );
    const others = (answers.get(this) ?? []).filter(
      (answer) => !(answer.method === "POST" && new URL(answer.url).pathname === KIT_PATH),
    );
    const places: Array<[string, string]> = [
      ["the hub's standard error", (hubLogs.get(this) ?? []).join("")],
      ["the hub's recent log", log.text],
      ...(webhooks.get(this)?.bodies ?? []).map((body): [string, string] => ["the webhook's requests", body]),
      ["the page's address", this.page.url()],
      ["the page's title", await this.page.title()],
      ["the page's storage", storage],
      ...others.map((answer): [string, string] => [`the answer to ${answer.method} ${answer.url}`, `${answer.url}\n${answer.body}`]),
    ];
    assert.ok(kitAnswers(this).length > 0, "the page asked for no kit");
    for (const [place, text] of places) assert.ok(!holdsSeed(text, seed, hex), `${place} holds the seed`);
  },
);

// §8.4, as `pseudolocales.ts`'s step, but for the characters of the seed and
// of the fingerprints, which are data the catalog didn't write.
Then("every visible text but the characters of the seed and the fingerprints is transformed", async function (this: BrowserWorld) {
  const { inspected, plain } = await untransformed(this.page, '[role="group"] [role="img"], bdi[translate="no"]');
  assert.ok(inspected > 0, "the page shows no text to check");
  assert.deepEqual(plain, [], "visible text that the pseudolocale did not transform");
});

// The kit's Download (decision 121, "The Recovery Kit"): the page makes the
// file once the hub has recorded the Download, and saves it from memory.

/** Where the kit's page asks the hub to record its Download. */
const DOWNLOAD_PATH = "/api/v1/hub/recovery-kit/download";

/** Each scenario's console messages, from every page of its context. */
const consoles = new WeakMap<BrowserWorld, string[]>();

/** The downloaded kit's HTML, per scenario. */
const files = new WeakMap<BrowserWorld, string>();

/** What the page did with object URLs: each made and each revoked, kept by
 *  a script that runs before the page's own. */
interface ObjectUrls {
  made: string[];
  revoked: string[];
}

Before(function (this: BrowserWorld, { pickle }) {
  if (!pickle.uri.endsWith(FEATURE)) return;
  const kept: string[] = [];
  consoles.set(this, kept);
  this.contextRoutes.push(async (context: BrowserContext) => {
    context.on("console", (message) => kept.push(message.text()));
    await context.addInitScript(() => {
      const urls = { made: [] as string[], revoked: [] as string[] };
      Object.defineProperty(window, "__kitObjectUrls", { value: urls });
      const make = URL.createObjectURL.bind(URL);
      const revoke = URL.revokeObjectURL.bind(URL);
      URL.createObjectURL = (object: Blob | MediaSource) => {
        const url = make(object);
        urls.made.push(url);
        return url;
      };
      URL.revokeObjectURL = (url: string) => {
        urls.revoked.push(url);
        revoke(url);
      };
    });
  });
});

/** Today's date in the page's own time zone, as `2026-11-18`. */
async function pageToday(world: BrowserWorld): Promise<string> {
  return world.page.evaluate(() => {
    const now = new Date();
    const two = (value: number) => String(value).padStart(2, "0");
    return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
  });
}

Then(
  "the browser saves the kit as {string} with today's date and {string}",
  async function (this: BrowserWorld, start: string, end: string) {
    await expect.poll(() => this.downloads.length, { timeout: patienceMs() }).toBeGreaterThan(0);
    assert.equal(this.downloads.length, 1, "the browser saved more than one file");
    const download = this.downloads[0];
    assert.ok(download);
    assert.equal(download.suggestedFilename(), `${start}${await pageToday(this)}${end}`);
    const saved = await download.path();
    files.set(this, await readFile(saved, "utf8"));
  },
);

/** The downloaded kit, which a step before this one saved. */
function kitFile(world: BrowserWorld): string {
  const file = files.get(world);
  assert.ok(file !== undefined, "no step saved the kit's file");
  return file;
}

Then(
  "the file holds the hub's recovery seed in 13 groups and as a QR code, with no script and no external reference",
  async function (this: BrowserWorld) {
    const file = kitFile(this);
    const seed = await seedText(this);
    const hex = (await keyFile(this, "hub-recovery-seed")).toString("hex");
    // Its text, as the file reads once opened: the groups and their hyphens.
    assert.ok(holdsSeed(file.replace(/<[^>]*>/g, ""), seed, hex), "the file holds no seed");
    const groups = await seedGroups(this);
    // Each group a group of its own, spoken a character at a time as on the
    // page: one image per character, named by that character alone.
    const list = /<ol class="seed"[^>]*>(.*?)<\/ol>/s.exec(file)?.[1] ?? "";
    const shown = [...list.matchAll(/<li>(.*?)<\/li>/g)].map((match) => {
      const characters = [...(match[1] ?? "").matchAll(/<span role="img" aria-label="([0-9A-Z])">\1<\/span>/g)];
      return characters.map((character) => character[1]).join("");
    });
    assert.deepEqual(shown, groups, "the file's groups, spoken a character at a time");
    assert.match(file, /<svg [^>]*role="img"[^>]*>.*<path fill="#000" d="M4 4h7v1h-7z/s, "the file has no QR code");
    assert.match(
      file,
      /<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">/,
    );
    for (const banned of [/<script/i, /\ssrc=/i, /\shref=/i, /@import/i, /url\(/i, /<link/i, /\son[a-z]+=/i]) {
      assert.ok(!banned.test(file), `the file holds ${banned}`);
    }
  },
);

Then("neither the file's title nor any name in it holds any of the hub's recovery seed", async function (this: BrowserWorld) {
  const file = kitFile(this);
  const seed = await seedText(this);
  const hex = (await keyFile(this, "hub-recovery-seed")).toString("hex");
  const groups = await seedGroups(this);
  const title = /<title>([^<]*)<\/title>/.exec(file)?.[1];
  assert.ok(title !== undefined, "the file has no title");
  const names = [...file.matchAll(/(?:aria-label|alt|title)="([^"]*)"/g)].map((match) => match[1] ?? "");
  assert.ok(names.length > 0, "the file names nothing");
  for (const text of [title, ...names]) {
    assert.ok(!holdsSeed(text, seed, hex), `a name in the file holds the seed: ${text}`);
    for (const group of groups) assert.ok(!text.includes(group), `a name in the file holds the group ${group}: ${text}`);
  }
});

Then("the page kept no object URL of the file and no link to it", async function (this: BrowserWorld) {
  const { urls, links } = await this.page.evaluate(() => ({
    urls: (window as unknown as { __kitObjectUrls: ObjectUrls }).__kitObjectUrls,
    links: document.querySelectorAll("a[download], a[href^='blob:']").length,
  }));
  assert.deepEqual([...urls.revoked].sort(), [...urls.made].sort(), "an object URL the page made is left unrevoked");
  assert.equal(links, 0, "the page kept a link to the file");
});

Then(
  "the webhook is told {string} naming the way {string}",
  stepLimit(TOLD_WITHIN_MS + 5_000),
  async function (this: BrowserWorld, event: string, way: string) {
    const webhook = webhooks.get(this);
    assert.ok(webhook, "no Given started a webhook");
    const told = () =>
      webhook.bodies
        .map((body) => JSON.parse(body) as { event?: string; way?: string })
        .filter((body) => body.event === event && body.way === way).length;
    await expect.poll(told, { timeout: TOLD_WITHIN_MS, message: `the webhook wasn't told of a ${way}` }).toBe(1);
  },
);

Then("the page's console holds none of the hub's recovery seed", async function (this: BrowserWorld) {
  const seed = await seedText(this);
  const hex = (await keyFile(this, "hub-recovery-seed")).toString("hex");
  const said = (consoles.get(this) ?? []).join("\n");
  assert.ok(!holdsSeed(said, seed, hex), "the console holds the seed");
});

Then(
  "the kit shows the image {string}, whose name holds none of the hub's recovery seed",
  async function (this: BrowserWorld, name: string) {
    const image = this.page.getByRole("img", { name: namePattern(name) });
    await expect(image).toBeVisible({ timeout: patienceMs() });
    assert.equal(await image.evaluate((element) => element.localName), "svg");
    const label = (await image.getAttribute("aria-label")) ?? "";
    const seed = await seedText(this);
    const hex = (await keyFile(this, "hub-recovery-seed")).toString("hex");
    assert.ok(!holdsSeed(label, seed, hex), `the QR code's name holds the seed: ${label}`);
    for (const group of await seedGroups(this)) assert.ok(!label.includes(group), `the QR code's name holds ${group}`);
  },
);

Then("the printout holds the QR code of the hub's recovery seed", async function (this: BrowserWorld) {
  await expect(
    this.page.getByRole("img", { name: namePattern("QR code of the recovery seed above, for a phone's camera") }),
  ).toBeVisible();
});

/** Each scenario's Downloads the page asked the hub for, and how many of
 *  them the hub answered. */
const downloadAsks = new WeakMap<BrowserWorld, { asked: number; answered: number }>();

/** How long the hub takes to record a Download pressed twice. */
const RECORDING_MS = 1_000;

When("I press Enter twice while the hub records the Download", async function (this: BrowserWorld) {
  const asks = { asked: 0, answered: 0 };
  downloadAsks.set(this, asks);
  await this.page.route(`**${DOWNLOAD_PATH}`, async (route) => {
    asks.asked += 1;
    await sleep(RECORDING_MS);
    await route.continue();
    asks.answered += 1;
  });
  await this.page.keyboard.press("Enter");
  await this.page.keyboard.press("Enter");
});

Then("the page asked the hub for the Download once", async function (this: BrowserWorld) {
  const asks = downloadAsks.get(this);
  assert.ok(asks, "no step pressed the Download");
  await expect.poll(() => asks.answered, { timeout: patienceMs() + RECORDING_MS }).toBeGreaterThan(0);
  assert.equal(asks.asked, 1, "the page asked for the Download more than once");
});

When("the hub refuses the kit's Download as past the 10 minutes its password covers", async function (this: BrowserWorld) {
  await refuseDownload(this, "recovery-kit-not-open", 403);
});

When(
  "the hub refuses the kit's Download with {string} and the status {int}",
  async function (this: BrowserWorld, code: string, status: number) {
    await refuseDownload(this, code, status);
  },
);

/** Has the hub refuse the page's Download with `code` and `status`. */
async function refuseDownload(world: BrowserWorld, code: string, status: number): Promise<void> {
  await world.page.route(`**${DOWNLOAD_PATH}`, async (route) => {
    await route.fulfill({ status, json: { code }, headers: { "cache-control": "no-store" } });
  });
}

Then("the browser saved no file", async function (this: BrowserWorld) {
  assert.equal(this.downloads.length, 0, "the browser saved a file");
});

Then("the page asks for the admin password again", async function (this: BrowserWorld) {
  await expect(this.page.getByRole("textbox", { name: namePattern("Admin password") })).toBeVisible({ timeout: patienceMs() });
  await expect(this.page.getByRole("list", { name: namePattern("Recovery seed") })).toHaveCount(0);
});

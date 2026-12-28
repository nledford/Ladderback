// The journeys of the Snapshots page's maintenance (features/ui/maintenance.feature):
// history grouped by owner, and a forget, an adoption, a prune and a check
// that are reviewed in a dialog before they run. Their Givens prepare the
// scenario's own daemon through its HTTP API, which is not a pointer action;
// everything the journeys do to the page is a key press, and every element is
// found by role and accessible name.

import assert from "node:assert/strict";
import { copyFile, cp, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";

import { Given, Then, When } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { ISOLATION, journey, namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { patienceMs, untilStepLimit } from "../support/patience.ts";
import { stopDaemon } from "../support/teardown.ts";
import { type BrowserWorld, startServer } from "../support/world.ts";
import { PASSWORD, rowNamed, serveDemoPlans, table, untilCellLists } from "./live.ts";

// The alias of the scratch repository every demo plan backs up to.
const ALIAS = "demo";

// The ID the stray pack is given: one no index lists.
const STRAY_PACK = "5ca1ab1e".repeat(8);

// A backup, a forget or a prune of the tiny source ends in a moment, even in
// a debug build, and the page shows what came of it a moment later: the
// steps wait for both until the step's limit (#1104).

const ISOLATION_MARKS = /[\u2066-\u2069]/g;

const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** What these steps read of the daemon's answers: a started operation's id,
 *  or an operation with its status and, when it failed, its code. */
export interface Answer {
  status: number;
  json: { operation?: string | { status?: string; "failure-code"?: string } } | null;
}

/** How an operation ended: its status and, when it failed, its code. */
export interface Ended {
  status: string;
  failureCode: string | undefined;
}

/** One request to the scenario's daemon, as its own page would send it. */
export async function api(world: Pick<BrowserWorld, "baseUrl">, method: string, route: string, body?: unknown): Promise<Answer> {
  assert.ok(world.baseUrl, "this scenario's daemon was never started");
  const headers: Record<string, string> = { Origin: new URL(world.baseUrl).origin };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(new URL(route, world.baseUrl), {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  // The daemon's own JSON, trusted to have the shape `Answer` reads.
  return { status: response.status, json: text === "" ? null : (JSON.parse(text) as Answer["json"]) };
}

/** Waits for the started operation to end and says how it ended. */
export async function ended(world: Pick<BrowserWorld, "baseUrl">, started: Answer, what: string): Promise<Ended> {
  assert.equal(started.status, 202, `${what} was refused: ${JSON.stringify(started.json)}`);
  const id = started.json?.operation;
  assert.ok(typeof id === "string", `${what} was started with no operation id: ${JSON.stringify(started.json)}`);
  const { status, failureCode } = await untilStepLimit(
    `${what} ends`,
    async () => {
      const operation = (await api(world, "GET", `/api/v1/operations/${id}`)).json?.operation;
      return {
        status: (typeof operation === "object" ? operation.status : undefined) ?? "queued",
        failureCode: typeof operation === "object" ? operation["failure-code"] : undefined,
      };
    },
    ({ status }) => !["queued", "running"].includes(status),
  );
  return { status, failureCode };
}

/** Waits for the operation to end and asserts that it succeeded. */
async function succeeds(world: Pick<BrowserWorld, "baseUrl">, started: Answer, what: string): Promise<void> {
  const { status } = await ended(world, started, what);
  assert.ok(status.startsWith("succeeded"), `${what} ended as ${status}`);
}

async function backUp(world: Pick<BrowserWorld, "baseUrl">, plan: string): Promise<void> {
  await succeeds(world, await api(world, "POST", "/api/v1/operations", { plan }), `the backup of ${plan}`);
}

/** The scenario's own config.toml. */
function configPath(world: BrowserWorld): string {
  assert.ok(world.ownServer, "this scenario's daemon was never started");
  return path.join(world.ownServer.scratch, "config", "config.toml");
}

/** The source folder serveDemoPlans filled. */
export function sourcePath(world: BrowserWorld): string {
  assert.ok(world.ownServer, "this scenario's daemon was never started");
  return path.join(world.ownServer.scratch, "source");
}

/** The id of the one plan the config names. */
async function planOf(world: BrowserWorld): Promise<string> {
  const found = (await readFile(configPath(world), "utf8")).match(/^id = ("(?:[^"\\]|\\.)*")$/m)?.[1];
  assert.ok(found, "the config names no plan");
  // A TOML basic string the config was written with, which is JSON too.
  return JSON.parse(found) as string;
}

/** Gives the plan, which must be the config's last, a retention policy of its own.
 *  The daemon reads its configuration afresh for every request. */
async function keepLast(world: BrowserWorld, plan: string, count: number): Promise<void> {
  const file = configPath(world);
  const config = await readFile(file, "utf8");
  assert.ok(config.includes(`id = ${JSON.stringify(plan)}`), `the config has no plan ${plan}`);
  const without = config.replace(/\n?\[plans\.retention\]\n(?:[a-z-]+ = .*\n)*/, "\n");
  await writeFile(file, `${without.trimEnd()}\n\n[plans.retention]\nkeep-last = ${count}\n`);
}

/** The dialog of this name, by role and accessible name. */
function dialogOf(world: BrowserWorld, name: string): Locator {
  return world.page.getByRole("dialog", { name: namePattern(name) });
}

/** What a reader gets from a dialog: its text without bidi isolation marks. */
async function textOfDialog(world: BrowserWorld, name: string): Promise<string> {
  const dialog = dialogOf(world, name);
  await dialog.waitFor({ state: "visible", timeout: patienceMs() });
  return (await dialog.innerText()).replace(ISOLATION_MARKS, "");
}

Given("a demo plan {string} with a tiny scratch repository", async function (this: BrowserWorld, plan: string) {
  await serveDemoPlans(this, [plan], "tiny");
});

// The daemon's machine keeps its clock in `zone`, so each snapshot its backups
// take records that clock's offset (§16, decision 56).
Given(
  "a demo plan {string} with a tiny scratch repository on a machine whose clock runs in {string}",
  async function (this: BrowserWorld, plan: string, zone: string) {
    await serveDemoPlans(this, [plan], "tiny", { TZ: zone });
  },
);

// A second repository beside `demo`, holding the same snapshots, so a picker
// of two shows which one the page has.
Given(
  "the repository {string} is also configured with a tiny scratch repository",
  async function (this: BrowserWorld, alias: string) {
    const own = this.ownServer;
    assert.ok(own, "this scenario's daemon was never started");
    const folder = path.join(own.scratch, alias);
    await cp(path.join(own.scratch, "repo"), folder, { recursive: true });
    const file = configPath(this);
    const config = await readFile(file, "utf8");
    await writeFile(
      file,
      `${config.trimEnd()}\n\n[repositories.${alias}]\nrepository = ${JSON.stringify(folder)}\npassword = ${JSON.stringify(PASSWORD)}\nmaintenance = "local"\n`,
    );
  },
);

Given("the plan {string} has been backed up {int} times", async function (this: BrowserWorld, plan: string, times: number) {
  for (let done = 0; done < times; done += 1) {
    await backUp(this, plan);
  }
});

Given("the plan {string} keeps the last {int} snapshots", async function (this: BrowserWorld, plan: string, count: number) {
  await keepLast(this, plan, count);
});

// The repository keeps its own password; the configuration now gives another,
// so the engine can't open it. The daemon reads its configuration afresh for
// every request.
Given(
  "the configuration has the password {string} for the repository {string}, which isn't its own",
  async function (this: BrowserWorld, password: string, alias: string) {
    const file = configPath(this);
    const config = await readFile(file, "utf8");
    const heading = `[repositories.${alias}]\n`;
    const own = 'password = "demo-password"';
    const at = config.indexOf(heading);
    assert.ok(at >= 0, `the config has no repository ${alias}`);
    const from = config.indexOf(own, at);
    assert.ok(from >= 0, `the repository ${alias} has no password of its own`);
    await writeFile(file, `${config.slice(0, from)}password = ${JSON.stringify(password)}${config.slice(from + own.length)}`);
  },
);

// The configuration now names a folder that isn't there for the repository,
// so the engine fails before it asks for any key, in its own words.
Given(
  "the configuration has the repository {string} at a folder that isn't there",
  async function (this: BrowserWorld, alias: string) {
    const file = configPath(this);
    const config = await readFile(file, "utf8");
    const heading = `[repositories.${alias}]\n`;
    const key = 'repository = "';
    const at = config.indexOf(heading);
    assert.ok(at >= 0, `the config has no repository ${alias}`);
    const from = config.indexOf(key, at);
    assert.ok(from >= 0, `the repository ${alias} has no location`);
    const end = config.indexOf('"', from + key.length);
    await writeFile(file, `${config.slice(0, end)}-not-there${config.slice(end)}`);
  },
);

Given("a backup of the plan {string} has failed", async function (this: BrowserWorld, plan: string) {
  const { status } = await ended(this, await api(this, "POST", "/api/v1/operations", { plan }), `the backup of ${plan}`);
  assert.equal(status, "failed", `the backup of ${plan} ended as ${status}`);
});

// The engine's own words are English whatever the language of the page, and
// the row marks them so (WCAG 3.1.2, §4.5).
Then(
  "the row {string} of the table {string} gives the engine's own words in English in its {string} column",
  async function (this: BrowserWorld, row: string, name: string, column: string) {
    const header = table(this, name).getByRole("columnheader", { name: new RegExp(`^${escapeRegExp(column)}`) });
    const index = await header.evaluate((cell: HTMLTableCellElement) => cell.cellIndex);
    const found = rowNamed(this, name, row).first();
    await found.waitFor({ state: "visible", timeout: patienceMs() });
    // A cell's role leaves the row header out, so the cells count from after it.
    const words = found
      .getByRole("cell")
      .nth(index - 1)
      .locator('[lang="en"]');
    await words.first().waitFor({ state: "visible", timeout: patienceMs() });
    assert.notEqual(
      (await words.first().innerText()).replace(ISOLATION_MARKS, "").trim(),
      "",
      `the engine's words in the ${column} of the row ${row}`,
    );
  },
);

// Another machine's agent: a daemon of its own, whose own data folder gives it
// its own agent ID, and whose plan of the same name, recording the host `host`
// (§7.3), backs the same source up into the same repository. It maintains
// nothing, and stops once its backup is done.
Given(
  "another machine called {string} has backed up the plan {string} once",
  async function (this: BrowserWorld, host: string, plan: string) {
    assert.ok(this.ownServer, "this scenario's daemon was never started");
    const config = await readFile(configPath(this), "utf8");
    const id = `id = ${JSON.stringify(plan)}`;
    assert.ok(config.includes(id), `the config has no plan ${plan}`);
    const local = 'maintenance = "local"';
    assert.ok(config.includes(local), "the config's repository is not maintained here");
    const machine = path.join(this.ownServer.scratch, "other-machine");
    const configDir = path.join(machine, "config");
    await mkdir(configDir, { recursive: true });
    await writeFile(
      path.join(configDir, "config.toml"),
      config.replace(local, 'maintenance = "none"').replace(id, `${id}\nhost = ${JSON.stringify(host)}`),
    );
    const { child, url } = await startServer(machine, {
      LADDERBACK_CONFIG_DIR: configDir,
      LADDERBACK_DATA_DIR: path.join(machine, "data"),
      LADDERBACK_CACHE_DIR: path.join(machine, "cache"),
    });
    try {
      await backUp({ baseUrl: url }, plan);
    } finally {
      await stopDaemon(child);
    }
  },
);

// The history the plan made is now tagged with a plan this configuration
// does not have: orphaned.
Given("the plan {string} is now called {string}", async function (this: BrowserWorld, plan: string, renamed: string) {
  const file = configPath(this);
  const config = await readFile(file, "utf8");
  const before = `id = ${JSON.stringify(plan)}`;
  assert.ok(config.includes(before), `the config has no plan ${plan}`);
  await writeFile(file, config.replace(before, `id = ${JSON.stringify(renamed)}`));
});

// Two snapshots, the second without a file the first has, then a forget of
// the first: the repository keeps that file's data, and no snapshot uses it.
Given("the repository holds data no snapshot uses", async function (this: BrowserWorld) {
  const plan = await planOf(this);
  await backUp(this, plan);
  await rm(path.join(sourcePath(this), "demo-1.txt"));
  await backUp(this, plan);
  await keepLast(this, plan, 1);
  await succeeds(this, await api(this, "POST", `/api/v1/repositories/${ALIAS}/maintenance`, { kind: "forget" }), "the forget");
});

// A check the API starts, as the Snapshots page's review would: it runs to
// its end before the scenario goes on.
Given("the repository {string} has been checked", async function (this: BrowserWorld, alias: string) {
  assert.equal(alias, ALIAS, `only the repository ${ALIAS} is served`);
  await succeeds(this, await api(this, "POST", `/api/v1/repositories/${ALIAS}/maintenance`, { kind: "check" }), "the check");
});

/** The ID of the newest snapshot of `plan` in the scenario's repository, as
 *  the daemon lists the repository: newest first, each tagged with its plan. */
export async function latestSnapshotOf(world: BrowserWorld, plan: string): Promise<string> {
  assert.ok(world.baseUrl, "this scenario's daemon was never started");
  const response = await fetch(new URL(`/api/v1/repositories/${ALIAS}/snapshots`, world.baseUrl), {
    headers: { Origin: new URL(world.baseUrl).origin },
  });
  const listing: unknown = await response.json();
  assert.equal(response.status, 200, `the snapshots of ${ALIAS} could not be listed: ${JSON.stringify(listing)}`);
  const snapshots = listing !== null && typeof listing === "object" && "snapshots" in listing ? listing.snapshots : null;
  assert.ok(Array.isArray(snapshots), `the listing of ${ALIAS} holds no snapshots: ${JSON.stringify(listing)}`);
  for (const snapshot of snapshots) {
    if (snapshot === null || typeof snapshot !== "object" || !("id" in snapshot) || !("tags" in snapshot)) continue;
    const { id, tags } = snapshot;
    if (typeof id === "string" && Array.isArray(tags) && tags.some((tag) => typeof tag === "string" && tag.includes(plan))) {
      return id;
    }
  }
  assert.fail(`the repository ${ALIAS} holds no snapshot of the plan ${plan}`);
}

// The snapshot is read from the repository, through the daemon's listing of
// it, not from the operation the row shows. A row names a snapshot by the
// first 8 hex digits of its ID, as rustic does.
Then(
  "the row {string} of the table {string} lists the latest snapshot of the plan {string} in its {string} column",
  async function (this: BrowserWorld, row: string, name: string, plan: string, column: string) {
    const latest = await latestSnapshotOf(this, plan);
    await untilCellLists(this, name, row, column, latest.slice(0, 8));
  },
);

// The daemon asks the engine for the repository's folder, which is gone, and
// says so with the engine's own words.
Given("the repository has been removed", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "this scenario's daemon was never started");
  await rm(path.join(this.ownServer.scratch, "repo"), { recursive: true, force: true });
});

// A backup killed before it saved its index has written packs that no index
// lists. A copy of a pack of the repository, under an ID of its own, is one.
Given(
  "a backup killed before it saved its index left a pack in the repository that no index lists",
  async function (this: BrowserWorld) {
    assert.ok(this.ownServer, "this scenario's daemon was never started");
    const data = path.join(this.ownServer.scratch, "repo", "data");
    const pack = (await readdir(data, { recursive: true, withFileTypes: true })).find((entry) => entry.isFile());
    assert.ok(pack, "the repository holds no pack to copy");
    const folder = path.join(data, STRAY_PACK.slice(0, 2));
    await mkdir(folder, { recursive: true });
    await copyFile(path.join(pack.parentPath, pack.name), path.join(folder, STRAY_PACK));
  },
);

// A pack the storage holds at another size than the index lists: one of the
// repository's packs, with 7 bytes more at its end.
Given("a pack of the repository is 7 bytes longer than the index lists it", async function (this: BrowserWorld) {
  assert.ok(this.ownServer, "this scenario's daemon was never started");
  const data = path.join(this.ownServer.scratch, "repo", "data");
  const pack = (await readdir(data, { recursive: true, withFileTypes: true })).find((entry) => entry.isFile());
  assert.ok(pack, "the repository holds no pack");
  const file = path.join(pack.parentPath, pack.name);
  await writeFile(file, Buffer.concat([await readFile(file), Buffer.from("7 bytes")]));
});

// The demo plan is the config's last table: cut it off, and the repository is
// one no plan backs up to.
Given("the config names no plan", async function (this: BrowserWorld) {
  const file = configPath(this);
  const config = await readFile(file, "utf8");
  const at = config.indexOf("[[plans]]");
  assert.ok(at >= 0, "the config names no plan to cut off");
  await writeFile(file, config.slice(0, at));
});

// A repository with no `maintenance` key asks this agent for no maintenance
// (§7.3). The daemon reads its configuration afresh for every request.
Given("the repository {string} has no maintenance setting", async function (this: BrowserWorld, alias: string) {
  assert.equal(alias, ALIAS, `only the repository ${ALIAS} is served`);
  const file = configPath(this);
  const config = await readFile(file, "utf8");
  const setting = /^maintenance = .*\n/m;
  assert.match(config, setting, "the config sets no maintenance to take away");
  await writeFile(file, config.replace(setting, ""));
});

// A repository whose entry asks the hub to maintain it (§7.3): this machine
// doesn't, and the hub will once it maintains repositories itself.
Given("the repository {string} is left to the hub to maintain", async function (this: BrowserWorld, alias: string) {
  assert.equal(alias, ALIAS, `only the repository ${ALIAS} is served`);
  const file = configPath(this);
  const config = await readFile(file, "utf8");
  const setting = /^maintenance = .*$/m;
  assert.match(config, setting, "the config sets no maintenance to replace");
  await writeFile(file, config.replace(setting, 'maintenance = "hub"'));
});

/** Presses Tab until the button the locator finds, once, has focus. The
 *  page reads the history it lists from the daemon, so a button made from it
 *  is not there when the presses would begin: they begin when it is. */
async function tabUntilFocused(world: BrowserWorld, target: Locator, description: string): Promise<void> {
  await target.waitFor({ state: "attached", timeout: patienceMs() });
  await pressUntilFocused(world.page, "Tab", target, description);
}

/** Reads the repository's history afresh, as a person does: back to the
 *  repository's button, and Enter on it. */
async function readAgain(world: BrowserWorld): Promise<void> {
  const keys = journey(world.page);
  const picker = keys.byRole("button", { name: namePattern(ALIAS) });
  await pressUntilFocused(world.page, "Shift+Tab", picker, "the repository's button");
  await keys.press("Enter");
}

// An adoption button names the machine too, which a journey cannot know.
function adoptionButton(world: BrowserWorld, plan: string): Locator {
  return journey(world.page).byRole("button", {
    name: new RegExp(`^Adopt history of plan .+ from machine .+ into plan ${ISOLATION}${escapeRegExp(plan)}${ISOLATION}$`),
  });
}

When("I press Tab until focus is on the adoption button into the plan {string}", async function (this: BrowserWorld, plan: string) {
  await tabUntilFocused(this, adoptionButton(this, plan), `the button that adopts history into the plan "${plan}"`);
});

// The button of a repository by the repository it picks. Its name is a
// sentence of the catalog around the alias, so in a pseudolocale the alias is
// what is left to find it by.
When("I press Tab until focus is on the button of the repository {string}", async function (this: BrowserWorld, alias: string) {
  const target = journey(this.page).byRole("button", { name: new RegExp(escapeRegExp(alias)) });
  await tabUntilFocused(this, target, `the button of the repository "${alias}"`);
});

// Every snapshot row of the page together, in whatever language it is in: the
// headings that name the sections are the catalog's words then.
Then("the page lists {int} snapshots", async function (this: BrowserWorld, count: number) {
  const rows = this.page.getByRole("main").locator("tbody tr");
  await untilStepLimit(
    `the page lists ${count} snapshot rows`,
    () => rows.count(),
    (found) => found === count,
  );
});

// The widest hex digits in DejaVu Sans Bold, Linux CI's font for a table's
// bold row header: "b" and "d" are 11.45 px at 16 px, every other digit
// 11.13 px or less. rustic picks a snapshot's ID at random, so it is this wide
// only by chance, and a check of a table's words would pass or fail with the
// IDs a run happens to get (#1129).
const WIDEST_HEX = ["b", "d"] as const;

// Every snapshot's ID in the daemon's answers to the page, the `id` of each
// snapshot listed, 64 hex digits, is given to the page in the widest digits
// alone: the first 8, its short ID, count the IDs seen so far in "b" and "d",
// so no two IDs read alike, and the rest are all "d". Only an `id` is
// rewritten, never another string of 64 hex digits such as a session's
// token, and in place, so an answer keeps its length. A run that sent an ID
// back would name no snapshot, so the journeys that take this step only look.
Given("each snapshot's ID reaches the page in the widest hex digits", function (this: BrowserWorld) {
  const widest = new Map<string, string>();
  const widen = (id: string): string => {
    const known = widest.get(id);
    if (known !== undefined) return known;
    const count = widest.size;
    assert.ok(count < 2 ** 8, "more snapshot IDs than 8 widest digits can tell apart");
    const wide = Array.from({ length: 64 }, (_, at) => WIDEST_HEX[at < 8 ? (count >> at) & 1 : 1]).join("");
    widest.set(id, wide);
    return wide;
  };
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/**", async (route) => {
      const response = await route.fetch();
      if (!response.headers()["content-type"]?.startsWith("application/json")) {
        await route.fulfill({ response });
        return;
      }
      const body = (await response.text()).replace(/"id":"([0-9a-f]{64})"/g, (_, id: string) => `"id":"${widen(id)}"`);
      await route.fulfill({ response, body });
    });
  });
});

// A header or an ID that breaks in the middle of a word, with room beside it,
// is a layout that squeezed its column. A table's words stay whole: each is
// laid out on one line.
Then("no word of a table is broken across lines", async function (this: BrowserWorld) {
  const broken = await this.page.evaluate(async () => {
    await document.fonts.ready;
    // Let layout settle after injected styles.
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const found: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const cell = node.parentElement?.closest("th, td");
      const text = node.textContent ?? "";
      if (!cell?.checkVisibility() || !text.trim()) continue;
      for (const word of text.matchAll(/\S+/g)) {
        const range = document.createRange();
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        const lines = new Set([...range.getClientRects()].filter((rect) => rect.width > 0).map((rect) => Math.round(rect.top)));
        if (lines.size > 1) found.push(`"${word[0]}" in <${cell.localName}> is broken across ${lines.size} lines`);
      }
    }
    return found;
  });
  assert.deepEqual(broken, [], "words of tables broken across lines");
});

// The review opens once the preview has come back, and focus moves into it a
// moment later.
Then("the dialog {string} opens with focus inside it", async function (this: BrowserWorld, name: string) {
  const dialog = dialogOf(this, name);
  await dialog.waitFor({ state: "visible", timeout: patienceMs() });
  await untilStepLimit(
    `focus comes inside the dialog "${name}"`,
    () => dialog.evaluate((el) => el.contains(document.activeElement)),
    (inside) => inside,
  );
});

// What the page does on its own while the dialog is open, such as hearing a
// request refused, lands a moment after the step that caused it: the dialog
// stays open, with focus inside it, the whole second after.
Then("the dialog {string} stays open with focus inside it", async function (this: BrowserWorld, name: string) {
  const dialog = dialogOf(this, name);
  const end = Date.now() + 1_000;
  while (Date.now() < end) {
    assert.ok(await dialog.isVisible(), `the dialog "${name}" closed`);
    assert.ok(await dialog.evaluate((el) => el.contains(document.activeElement)), `focus left the dialog "${name}"`);
    await sleep(100);
  }
});

// What the dialog says after a request, such as a refused step-up, lands once
// the daemon answers, so the step waits for it rather than reading the dialog
// while it still says "Approving…".
Then("the dialog {string} says {string}", async function (this: BrowserWorld, name: string, text: string) {
  const wanted = text.toLowerCase();
  const end = Date.now() + patienceMs();
  let read = await textOfDialog(this, name);
  while (!read.toLowerCase().includes(wanted) && Date.now() < end) {
    await sleep(100);
    read = await textOfDialog(this, name);
  }
  assert.ok(read.toLowerCase().includes(wanted), `the dialog "${name}" does not say "${text}" (it reads ${JSON.stringify(read)})`);
});

// A section of a dialog is found inside it by a reader who goes by headings.
Then(
  "the dialog {string} has the heading {string} one level under its title",
  async function (this: BrowserWorld, name: string, heading: string) {
    const dialog = dialogOf(this, name);
    const level = async (named: string) =>
      dialog
        .getByRole("heading", { name: namePattern(named) })
        .evaluate((element) => Number(element.tagName.slice(1)), undefined, { timeout: patienceMs() });
    assert.equal(await level(heading), (await level(name)) + 1, `"${heading}" under "${name}"`);
  },
);

// What a screen reader reads as the dialog opens, after its name: the text of
// the elements its aria-describedby names, without bidi isolation marks.
Then("the dialog {string} is described as saying {string}", async function (this: BrowserWorld, name: string, text: string) {
  const dialog = dialogOf(this, name);
  await dialog.waitFor({ state: "visible", timeout: patienceMs() });
  const described = await dialog.evaluate((el) =>
    (el.getAttribute("aria-describedby") ?? "")
      .split(/\s+/)
      .map((id) => document.getElementById(id)?.textContent ?? "")
      .join(" "),
  );
  const read = described.replace(ISOLATION_MARKS, "").replace(/\s+/g, " ");
  assert.ok(
    read.includes(text),
    `the dialog "${name}" is not described as saying "${text}" (its description reads ${JSON.stringify(read)})`,
  );
});

Then("the dialog {string} offers the button {string}", async function (this: BrowserWorld, name: string, button: string) {
  await dialogOf(this, name)
    .getByRole("button", { name: namePattern(button) })
    .waitFor({ state: "visible", timeout: patienceMs() });
});

Then("the dialog {string} offers only the button {string}", async function (this: BrowserWorld, name: string, button: string) {
  const dialog = dialogOf(this, name);
  await dialog.waitFor({ state: "visible", timeout: patienceMs() });
  const texts = await dialog.getByRole("button").evaluateAll((buttons) => buttons.map((b) => b.textContent ?? ""));
  const names = texts.map((text) => text.replace(ISOLATION_MARKS, "").trim());
  assert.deepEqual(names, [button], `the buttons of the dialog "${name}"`);
});

// The step before closed it, so it goes as soon as the page has handled that.
Then("the dialog {string} is closed", async function (this: BrowserWorld, name: string) {
  await dialogOf(this, name).waitFor({ state: "hidden", timeout: patienceMs() });
});

// What the page does on its own after the dialog closed, such as hearing a
// request refused, lands a moment after the step that caused it: the dialog
// stays closed the whole second after.
Then("the dialog {string} stays closed", async function (this: BrowserWorld, name: string) {
  const dialog = dialogOf(this, name);
  const end = Date.now() + 1_000;
  while (Date.now() < end) {
    assert.ok(await dialog.isHidden(), `the dialog "${name}" opened again`);
    await sleep(100);
  }
});

// A control that cannot be used for now is still on the page, and says so
// with `aria-disabled`, which keeps it where a keyboard and a screen reader
// find it.
Then("the dialog {string} has its button {string} unavailable", async function (this: BrowserWorld, name: string, button: string) {
  const found = dialogOf(this, name).getByRole("button", { name: namePattern(button) });
  await found.waitFor({ state: "visible", timeout: patienceMs() });
  assert.equal(await found.getAttribute("aria-disabled"), "true", `the button "${button}" of the dialog "${name}" can be used`);
});

// Silence is shown by waiting: a dialog that was going to close has done so
// by the end of a beat.
Then("the dialog {string} stays open", async function (this: BrowserWorld, name: string) {
  await sleep(1_000);
  assert.ok(await dialogOf(this, name).isVisible(), `the dialog "${name}" was dismissed`);
});

// A review is read as a column of sentences and a short table: a dialog that
// takes the whole of a wide screen puts the table's two columns a screen apart.
Then("the dialog {string} is no wider than {int} pixels", async function (this: BrowserWorld, name: string, limit: number) {
  const box = await dialogOf(this, name).boundingBox();
  assert.ok(box, `the dialog "${name}" is not on the page`);
  assert.ok(box.width <= limit, `the dialog "${name}" is ${Math.round(box.width)} pixels wide, wider than ${limit}`);
});

Then("the page shows the button {string}", async function (this: BrowserWorld, name: string) {
  await this.page
    .getByRole("button", { name: namePattern(name) })
    .first()
    .waitFor({ state: "visible", timeout: patienceMs() });
});

// Any level: the groups' headings are not the page's main heading.
Then("the page shows the section heading {string}", async function (this: BrowserWorld, name: string) {
  await this.page
    .getByRole("heading", { name: namePattern(name) })
    .first()
    .waitFor({ state: "visible", timeout: patienceMs() });
});

// A heading that goes because the step before changed the history (an
// adoption): the page drops it as soon as it has read the history again.
Then("the page shows no section heading {string}", async function (this: BrowserWorld, name: string) {
  await this.page
    .getByRole("heading", { name: namePattern(name) })
    .first()
    .waitFor({ state: "hidden", timeout: patienceMs() });
});

// The plan's table is named after the plan; what the page fills in carries
// bidi isolation marks, which the name pattern allows for.
async function waitForRows(world: BrowserWorld, plan: string, count: number): Promise<void> {
  const rows = world.page.getByRole("table", { name: namePattern(`Snapshots of plan ${plan}`) }).locator("tbody tr");
  await untilStepLimit(
    `the plan ${plan} shows ${count} snapshot rows`,
    () => rows.count(),
    (found) => found === count,
  );
}

// What the page drew is not what the repository holds: once the table shows
// the count, the history is read again, and the count must hold.
Then("the plan {string} shows {int} snapshot rows", async function (this: BrowserWorld, plan: string, count: number) {
  await waitForRows(this, plan, count);
  await readAgain(this);
  await waitForRows(this, plan, count);
});

// The live regions repeat what the page says, so a line of the page is looked
// for in its main content.
Then("the main content shows the line {string}", async function (this: BrowserWorld, text: string) {
  await this.page.getByRole("main").getByText(text, { exact: true }).first().waitFor({ state: "visible", timeout: patienceMs() });
});

// Reopening the dialog clears the line, so this waits for it to go until the
// step's limit, as for anything the step caused.
Then("the main content shows no line {string}", async function (this: BrowserWorld, text: string) {
  await this.page.getByRole("main").getByText(text, { exact: true }).first().waitFor({ state: "hidden", timeout: patienceMs() });
});

// A warning is a line of the main content, its data set apart by bidi
// isolation marks.
Then("the main content warns {string}", async function (this: BrowserWorld, text: string) {
  await this.page.getByRole("main").getByText(namePattern(text)).first().waitFor({ state: "visible", timeout: patienceMs() });
});

// Asked once the page has drawn what it waits for, such as a plan's rows: a
// button that was never drawn is not one still on its way.
Then("the page offers no button {string}", async function (this: BrowserWorld, name: string) {
  const buttons = this.page.getByRole("button", { name: namePattern(name) });
  assert.equal(await buttons.count(), 0, `the page offers the button "${name}"`);
});

// Asked, like the step above, once the page has drawn the history.
Then("the page offers no adoption button into the plan {string}", async function (this: BrowserWorld, plan: string) {
  const buttons = adoptionButton(this, plan);
  assert.equal(await buttons.count(), 0, `the page offers a button that adopts history into the plan "${plan}"`);
});

// Waits, as a page draws its buttons once its reads come back.
Then("the page offers the button {string}", async function (this: BrowserWorld, name: string) {
  await this.page
    .getByRole("button", { name: namePattern(name) })
    .first()
    .waitFor({ state: "visible", timeout: patienceMs() });
});

// A line of the page that says more than the words a scenario names.
Then("the main content shows a line containing {string}", async function (this: BrowserWorld, text: string) {
  await this.page.getByRole("main").getByText(text).first().waitFor({ state: "visible", timeout: patienceMs() });
});

// No finding the check lists sends the person to another program, or to a
// command that repairs or prunes the repository from outside Ladderback (I5,
// #2180). The page's own note on who maintains the repository names restic,
// so only the findings, the main content's list items, are read; the steps
// before it waited for them to be shown.
Then("the main content names no other program and no repair command", async function (this: BrowserWorld) {
  const findings = await this.page.getByRole("main").getByRole("listitem").allInnerTexts();
  assert.ok(findings.length > 0, "the check lists no finding");
  for (const finding of findings.map((text) => text.toLowerCase())) {
    for (const named of ["rustic", "restic", "repair index", "run prune", "to repair"]) {
      assert.ok(!finding.includes(named), `a finding names "${named}": ${finding}`);
    }
  }
});

// What the sender of a refusal says in its own words, the engine's or the
// daemon's, is English whatever the language of the page, and the page marks
// it so (§4.5, §8.4). A page draws it as an Error alert, which has no role;
// a dialog's stands inside the dialog's own `role="alert"`.
Then("the alert marks the sender's words as English", async function (this: BrowserWorld) {
  const words = this.page.locator("[role~='alert'], .alert.tone-error").locator('[lang="en"]');
  await words.first().waitFor({ state: "visible", timeout: patienceMs() });
  assert.notEqual((await words.first().innerText()).trim(), "", "the sender's words in the alert");
});

// A change of who maintains a repository is refused as a list's is when the
// daemon can't read its configuration file.
Given("the daemon refuses each change of who maintains a repository", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => /^\/api\/v1\/repositories\/[^/]+\/maintainer$/.test(url.pathname),
      async (route) => {
        if (route.request().method() !== "PUT") return route.continue();
        await route.fulfill({
          status: 503,
          contentType: "application/json",
          body: JSON.stringify({
            code: "config-unavailable",
            args: { file: { type: "text", value: "/etc/ladderback/config.toml" } },
          }),
        });
      },
    );
  });
});

// The daemon answers a maintenance start as a run that waits for its turn
// (decision 75, point 8). A real wait needs another repository's run to hold
// the one slot through the whole journey, which a tiny scratch repository's
// can't; the run still runs, and the page reads it as it is from then on.
// Each read of an operation comes 4 seconds late, so what the start's answer
// said stays on the page long enough to be read before the run is.
Given("the daemon answers each maintenance start as waiting for its turn", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => /^\/api\/v1\/repositories\/[^/]+\/maintenance$/.test(url.pathname),
      async (route) => {
        if (route.request().method() !== "POST") return route.fallback();
        const response = await route.fetch();
        if (response.status() !== 202) return route.fulfill({ response });
        const body = (await response.json()) as { operation: string; status: string };
        await route.fulfill({ response, json: { ...body, status: "queued" } });
      },
    );
    await context.route(
      (url) => /^\/api\/v1\/operations\/[^/]+$/.test(url.pathname),
      async (route) => {
        await sleep(4_000);
        await route.fallback();
      },
    );
  });
});

// Each read of a maintenance run says it runs, 4 seconds late: with the step
// above, the page shows the run waiting, then its turn come, while the real
// run of a tiny scratch repository has long ended.
Given("each read of a maintenance run says it is running", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => /^\/api\/v1\/operations\/[^/]+$/.test(url.pathname),
      async (route) => {
        await sleep(4_000);
        const response = await route.fetch();
        if (response.status() !== 200) return route.fulfill({ response });
        const body = (await response.json()) as { operation: { status: string } };
        await route.fulfill({ response, json: { ...body, operation: { ...body.operation, status: "running" } } });
      },
    );
  });
});

// Nothing on the page says it as a live alert now: an alert drawn with the
// page is there at once. A shared Error alert, no live region, may show it.
Then("no live alert on the page contains {string}", async function (this: BrowserWorld, needle: string) {
  const heard = [...needle].map(escapeRegExp).join(ISOLATION);
  const alerts = this.page.getByRole("alert").filter({ hasText: new RegExp(heard) });
  assert.equal(await alerts.count(), 0, `a live alert on the page contains "${needle}"`);
});

// The daemon says where this paired machine stands on maintaining each
// repository of `standings`, by alias (§7.3, decision 210): each value is the
// row's `maintenance-standing`. A paired machine would need a hub of its own,
// so the list of repositories says it in the daemon's stead, as the daemon
// writes it: on every read, or, as the daemon does, only once the row says
// this machine maintains it. One route serves every row: of several routes on
// one address Playwright runs only the newest, which answers alone.
function saysStanding(world: BrowserWorld, standings: Map<string, Record<string, string | boolean>>, onceMaintained: boolean) {
  world.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/repositories",
      async (route) => {
        if (route.request().method() !== "GET") return route.continue();
        const response = await route.fetch();
        const body = (await response.json()) as {
          repositories: { alias: string; "maintained-here"?: boolean; "maintenance-standing"?: Record<string, string | boolean> }[];
        };
        for (const row of body.repositories) {
          const standing = standings.get(row.alias);
          if (standing !== undefined && (!onceMaintained || row["maintained-here"] === true)) {
            row["maintenance-standing"] = standing;
          }
        }
        await route.fulfill({ response, json: body });
      },
    );
  });
}

// Paused since `since`, its hub having granted no lease yet.
function awaitingGrant(since: string): Record<string, string> {
  return { state: "paused", reason: "awaiting-grant", since };
}

Given(
  "the daemon says maintenance of {string} from this machine is paused since {string}",
  function (this: BrowserWorld, alias: string, since: string) {
    saysStanding(this, new Map([[alias, awaitingGrant(since)]]), false);
  },
);

// #1671: the page that turned maintenance on learns of the pause the daemon
// notes at once, without being opened again.
Given(
  "the daemon says maintenance of {string} from this machine is paused since {string} once it maintains it",
  function (this: BrowserWorld, alias: string, since: string) {
    saysStanding(this, new Map([[alias, awaitingGrant(since)]]), true);
  },
);

Given(
  "the daemon says the hub refused this machine's claim of {string} on {string}, paused since {string}, as {string} maintains it",
  function (this: BrowserWorld, alias: string, refusedAt: string, since: string, holder: string) {
    const standing = { state: "paused", reason: "refused", "held-by": holder, "refused-at": refusedAt, since };
    saysStanding(this, new Map([[alias, standing]]), false);
  },
);

// #2046: each repository's maintenance is paused for the reason its row
// names, as `PauseReasonDto` writes it, with no time noted.
Given(
  "the daemon says maintenance of these repositories from this machine is paused:",
  function (this: BrowserWorld, rows: { hashes(): Record<string, string>[] }) {
    const standings = new Map<string, Record<string, string | boolean>>();
    for (const row of rows.hashes()) {
      const { repository, reason } = row;
      assert.ok(repository !== undefined && reason !== undefined, "each row names a repository and a reason");
      standings.set(repository, { state: "paused", reason });
    }
    saysStanding(this, standings, false);
  },
);

// #2211: the repository's entry doesn't ask this machine to maintain it,
// and the machine's report to its hub leaves it out.
Given(
  "the daemon says this machine's report to its hub leaves out {string} and {string}",
  function (this: BrowserWorld, first: string, second: string) {
    const leftOut = { state: "not-ours", "left-out": true };
    saysStanding(
      this,
      new Map([
        [first, leftOut],
        [second, leftOut],
      ]),
      false,
    );
  },
);

// The daemon says a repository's scheduled runs of one kind were skipped
// three times in a row (decision 184, point 6). Skipping three runs would
// take three of their occurrences, so the status summary says it in the
// daemon's stead, as the daemon writes it, the last skipped on
// 2026-11-28 at noon UTC; the use case's scenarios try the rule itself
// (features/maintenance/last_check.feature).
Given(
  "the daemon says the scheduled {word} of {string} were skipped three times in a row, the last because {string}",
  function (this: BrowserWorld, kinds: string, alias: string, reason: string) {
    const kind = kinds.replace(/s$/, "");
    this.contextRoutes.push(async (context) => {
      await context.route(
        (url) => url.pathname === "/api/v1/status",
        async (route) => {
          if (route.request().method() !== "GET") return route.continue();
          const response = await route.fetch();
          const body = (await response.json()) as {
            maintained?: { repository: string; "skipped-in-a-row"?: unknown[] }[];
            coverage?: { attention?: unknown };
          };
          for (const row of body.maintained ?? []) {
            if (row.repository === alias) {
              row["skipped-in-a-row"] = [{ kind, reason, "skipped-at": "2026-11-28T12:00:00Z" }];
            }
          }
          // The verdict names the skips as the daemon would (decision 198):
          // last of the reasons, so only where nothing else needs attention.
          if (body.coverage && body.coverage.attention == null) {
            body.coverage.attention = { reason: "skipped", repository: alias, kind };
          }
          await route.fulfill({ response, json: body });
        },
      );
    });
  },
);

// The daemon says the index of a repository it maintains is incomplete
// (#2232; §16, decisions 223 and 231), and, where `plan` is given, that the
// plan's last run failed. Damaging a repository and having an operation
// meet it takes the engine, which the e2e scenario does
// (features/maintenance/incomplete_index_attention.feature) and the use
// case's scenarios try the rule over (features/execution/incomplete_index.feature);
// here the status summary says it in the daemon's stead, as the daemon
// writes it: the repository's condition beside the machine's coverage,
// until a later step has it stop, as a check that finds the index whole
// would. Whether a check here ends it follows the repository's entry when
// the status is read, as `RepositoryAttention::of` writes it: only one this
// machine maintains (`maintenance = "local"`).
const indexSaidIncomplete = new WeakMap<BrowserWorld, { said: boolean }>();

function sayIndexIncomplete(world: BrowserWorld, alias: string, plan?: string): void {
  sayCondition(world, alias, ["index-incomplete"], plan);
}

function sayCondition(
  world: BrowserWorld,
  alias: string,
  conditions: string[],
  plan?: string,
  facts: Record<string, unknown> = {},
): void {
  const saying = { said: true };
  indexSaidIncomplete.set(world, saying);
  world.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/status",
      async (route) => {
        if (route.request().method() !== "GET" || !saying.said) return route.continue();
        const response = await route.fetch();
        const body = (await response.json()) as {
          "repository-attention"?: unknown[];
          coverage?: { attention?: unknown };
        };
        const clearsHere = /^maintenance = "local"$/m.test(await readFile(configPath(world), "utf8"));
        body["repository-attention"] = conditions.map((condition) => ({
          repository: alias,
          condition,
          "clears-here": clearsHere,
          ...facts,
        }));
        if (plan !== undefined && body.coverage) {
          body.coverage.attention = { reason: "failed", plan };
        }
        await route.fulfill({ response, json: body });
      },
    );
  });
}

Given("the daemon says the index of {string} is incomplete", function (this: BrowserWorld, alias: string) {
  sayIndexIncomplete(this, alias);
});

Given("the daemon says packs of {string} are missing", function (this: BrowserWorld, alias: string) {
  sayCondition(this, alias, ["packs-missing"]);
});

Given("the daemon says the index of {string} is incomplete and packs of it are missing", function (this: BrowserWorld, alias: string) {
  sayCondition(this, alias, ["index-incomplete", "packs-missing"]);
});

// Restic writing is judged by the scheduled prunes the daemon runs, which the
// use case's scenarios try over (features/maintenance/restic_writing_attention.feature).
Given("the daemon says restic is writing to {string}", function (this: BrowserWorld, alias: string) {
  sayCondition(this, alias, ["restic-writing"]);
});

Given("the daemon says restic was writing to {string}, whose locks can't be seen now", function (this: BrowserWorld, alias: string) {
  sayCondition(this, alias, ["restic-writing"], undefined, { "restic-locks-unseen": true });
});

Then("the page offers exactly one button {string}", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("button", { name: namePattern(name) })).toHaveCount(1);
});

When("the daemon no longer says the index of {string} is incomplete", function (this: BrowserWorld, alias: string) {
  const saying = indexSaidIncomplete.get(this);
  assert.ok(saying, `the daemon never said the index of ${alias} is incomplete`);
  saying.said = false;
});

// The Snapshots page reads the status summary and the repository's history
// together, and either answer may come first. This step has every read of
// the status wait for the read of the history sent with it to be answered
// and drawn, so a change the status brings (an alert that goes, with the
// control that held focus) comes last. On `/snapshots` only the page of a
// repository reads the status, and each of its reads goes with one of the
// history. Given after the steps that change the status, it runs before
// them, and passes each read on to them.
Given("the daemon answers each read of its status only after the history read with it", function (this: BrowserWorld) {
  const world = this;
  let historyAnswered = 0;
  let statusAsked = 0;
  const waiting: Array<() => void> = [];
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => /^\/api\/v1\/repositories\/[^/]+\/groups$/.test(url.pathname),
      async (route) => {
        if (route.request().method() !== "GET") return route.fallback();
        const response = await route.fetch();
        await route.fulfill({ response });
        historyAnswered += 1;
        for (const wake of waiting.splice(0)) wake();
      },
    );
    await context.route(
      (url) => url.pathname === "/api/v1/status",
      async (route) => {
        if (route.request().method() !== "GET") return route.fallback();
        statusAsked += 1;
        const mine = statusAsked;
        while (historyAnswered < mine) {
          const { promise, resolve } = Promise.withResolvers<void>();
          waiting.push(resolve);
          await promise;
        }
        // Two frames, so the page has drawn the history it got.
        await world.page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        return route.fallback();
      },
    );
  });
});

Given(
  "the daemon says the index of {string} is incomplete and the last run of {string} failed",
  function (this: BrowserWorld, alias: string, plan: string) {
    sayIndexIncomplete(this, alias, plan);
  },
);

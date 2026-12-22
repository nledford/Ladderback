// Steps of the hub's dashboard (features/ui/hub_dashboard.feature; #569):
// reports the hub took of its machines, written into the hub's database as
// its sync session writes them, since a scenario's machines run no
// operations, and what the page shows of them. Elements are found by role
// and accessible name, as in every journey.

import assert from "node:assert/strict";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as sleep } from "node:timers/promises";

import { type DataTable, Given, Then, When } from "@cucumber/cucumber";
import type { BrowserContext, Locator, Request, WebSocketRoute } from "playwright";

import { expect } from "../support/expect.ts";
import { focusComesTo, ISOLATION, journey, namePattern } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { pressUntilFocusIsOn } from "./accessibility.ts";
import { askHub, listedMachine } from "./approving_machines.ts";
import { menuLiesInsideWindow, menuOf } from "./disclosure_menu.ts";
import {
  attentionMark,
  badgesAtOneHeight,
  markedWith,
  markedWithEach,
  menuEnds,
  onlyTitleLinks,
  statusComesFirst,
  statusOf,
  titleLinks,
} from "./card.ts";
import { cardIn, factOf, saysOnce, standInOneColumn, standSideBySide } from "./machine_card.ts";
import { runningBuild } from "./start_page.ts";
import { pointer } from "../support/pointer.ts";

/** The outbox epoch every report of a scenario's machine is under. */
const EPOCH = "018f0000-0000-7000-8000-0000000000e1";

// Layout rounds to fractions of a pixel; anything within this is one place.
const ROUNDING_PX = 1;

/** Opens the hub's database, which its daemon has open too (WAL). */
function hubDatabase(world: BrowserWorld): DatabaseSync {
  assert.ok(world.ownServer, "no Given started a hub of the scenario's own");
  const database = new DatabaseSync(path.join(world.ownServer.scratch, "data", "ladderback.db"));
  database.exec("PRAGMA busy_timeout = 5000");
  return database;
}

/** The operation numbered `n` in a scenario, as an operation ID. */
function operationId(n: number): string {
  return `018f0000-0000-7000-8000-${n.toString().padStart(12, "0")}`;
}

/** The scenario's one clock, in whole seconds, so the reports and plans it
 * sets "minutes ago" agree to the second, as a machine's run and its plan's
 * last run do. */
const scenarioNow = new WeakMap<BrowserWorld, number>();
function nowOf(world: BrowserWorld): number {
  const now = scenarioNow.get(world) ?? Math.floor(Date.now() / 1000);
  scenarioNow.set(world, now);
  return now;
}

/** A failure's arguments as the hub's store keeps them (decision 187), from
 * a scenario's `name=value, name=value`: each a text, as the machine typed
 * them; none for an empty cell. */
function failureArgs(cell: string): string | null {
  if (cell.trim() === "") return null;
  const args: Record<string, { type: "text"; value: string }> = {};
  for (const pair of cell.split(",")) {
    const [name, value] = pair.split("=").map((part) => part.trim());
    args[name ?? ""] = { type: "text", value: value ?? "" };
  }
  return JSON.stringify(args);
}

/** An end's warnings as the hub's store keeps them (decision 187), from a
 * scenario's `code count, code count`; none for an empty cell. */
function warningCounts(cell: string): string | null {
  if (cell.trim() === "") return null;
  return JSON.stringify(
    cell.split(",").map((pair) => {
      const [code, count] = pair.trim().split(/\s+/);
      return { code, count: Number(count) };
    }),
  );
}

Given("the hub took these reports of {string}:", async function (this: BrowserWorld, hostname: string, table: DataTable) {
  const agent = (await listedMachine(this, hostname))["machine-id"];
  const now = nowOf(this);
  const database = hubDatabase(this);
  try {
    const take = database.prepare(
      "INSERT INTO sync_reports (machine_id, epoch, seq, op_id, happening, code, args, detail, warnings, at) " +
        "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    );
    const rows = table.hashes();
    rows.forEach((row, place) => {
      take.run(
        agent,
        EPOCH,
        place + 1,
        operationId(Number(row.operation)),
        row.happening ?? "",
        row.code ? row.code : null,
        failureArgs(row.arguments ?? ""),
        row["engine's words"] ? row["engine's words"] : null,
        warningCounts(row.warnings ?? ""),
        now - Number(row["minutes ago"]) * 60,
      );
    });
    database
      .prepare(
        "INSERT INTO sync_report_tallies (machine_id, held, dropped) VALUES (?, ?, 0) " +
          "ON CONFLICT (machine_id) DO UPDATE SET held = held + excluded.held",
      )
      .run(agent, rows.length);
  } finally {
    database.close();
  }
});

Given("the hub let go of {int} of the reports of {string}", async function (this: BrowserWorld, count: number, hostname: string) {
  const agent = (await listedMachine(this, hostname))["machine-id"];
  const database = hubDatabase(this);
  try {
    database
      .prepare(
        "INSERT INTO sync_report_tallies (machine_id, held, dropped) VALUES (?, 0, ?) " +
          "ON CONFLICT (machine_id) DO UPDATE SET dropped = excluded.dropped",
      )
      .run(agent, count);
  } finally {
    database.close();
  }
});

// A claim the hub refused, kept with the machine's last report as the hub's
// sync keeps it (decision 210), under the next refusal number, as its store
// takes one: the repository's ID is its digit 64 times, so the hub, which
// keeps no entry for it, names it by its first 8.
function refuseClaim(world: BrowserWorld, agent: string, digit: string, refused: string, holder: string | null): void {
  const database = hubDatabase(world);
  try {
    const { last } = database.prepare("UPDATE ownership_refusal_numbers SET last = last + 1 WHERE id = 1 RETURNING last").get() as {
      last: number;
    };
    database
      .prepare(
        "INSERT INTO ownership_reports (machine_id, repo_id, reported_at, refused, held_by, told, refusal) " +
          "VALUES (?, ?, ?, ?, ?, 1, ?)",
      )
      .run(agent, digit.repeat(64), Date.now(), refused, holder, last);
  } finally {
    database.close();
  }
}

Given(
  "the hub refused the claim of {string} on the repository {string}, held by {string}",
  async function (this: BrowserWorld, hostname: string, digit: string, holder: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    const held = (await listedMachine(this, holder))["machine-id"];
    refuseClaim(this, agent, digit, "held", held);
  },
);

// The holder's machine ID names no machine the hub keeps, as after its
// removal, and the hub keeps no lease of it: the page gives no date.
Given(
  "the hub refused the claim of {string} on the repository {string}, held by a machine removed since",
  async function (this: BrowserWorld, hostname: string, digit: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    refuseClaim(this, agent, digit, "held", "00000000-0000-4000-8000-00000000dead");
  },
);

Given(
  "the hub refused the claim of {string} on the repository {string}, which another machine uses",
  async function (this: BrowserWorld, hostname: string, digit: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    refuseClaim(this, agent, digit, "shared", null);
  },
);

Given("the machine {string} runs in the time zone {string}", async function (this: BrowserWorld, hostname: string, zone: string) {
  const agent = (await listedMachine(this, hostname))["machine-id"];
  const database = hubDatabase(this);
  try {
    const changed = database.prepare("UPDATE machines SET zone = ? WHERE id = ?").run(zone, agent);
    assert.equal(changed.changes, 1, `the hub has no machine ${agent}`);
  } finally {
    database.close();
  }
});

// The version a machine's latest `Hello` gave, written where the hub's sync
// session keeps it, since a scenario's machines paired from their terminals
// and never connected (#1707).
Given(
  "the machine {string} last said it runs Ladderback {string}",
  async function (this: BrowserWorld, hostname: string, version: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    const database = hubDatabase(this);
    try {
      const changed = database.prepare("UPDATE machines SET version = ? WHERE id = ?").run(version, agent);
      assert.equal(changed.changes, 1, `the hub has no machine ${agent}`);
    } finally {
      database.close();
    }
  },
);

// The page's first two reads of the hub's machines, the dashboard's and the
// Machines tab's each, fail as a hub that can't read them (503
// hub-unavailable): the read on opening and the one the events stream's
// opening asks for. Each read after them reaches the hub.
Given("the hub fails its first two answers about its machines", function (this: BrowserWorld) {
  for (const where of ["**/api/v1/hub/dashboard", "**/api/v1/hub/machines"]) {
    let reads = 0;
    this.contextRoutes.push(async (context) => {
      await context.route(where, async (route) => {
        if (route.request().method() !== "GET" || reads >= 2) {
          await route.fallback();
          return;
        }
        reads += 1;
        await route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ code: "hub-unavailable" }) });
      });
    });
  }
});

/** Lets the hub answer, from now on, when the page asks which machine it
 *  is, per scenario: set by the step that holds those reads. */
const answerIdentity = new WeakMap<BrowserWorld, () => void>();

// The hub never answers the page's reads of which machine it is (`GET
// /api/v1/machine`): each is held, never fulfilled, as from a daemon that
// hangs, until a later step lets the hub answer; each read after that
// reaches the hub (#1692).
Given("the hub doesn't answer when asked which machine it is", function (this: BrowserWorld) {
  let answering = false;
  answerIdentity.set(this, () => {
    answering = true;
  });
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/machine", async (route) => {
      if (route.request().method() !== "GET" || answering) {
        await route.fallback();
      }
    });
  });
});

// The hub never answers the page's reads of its own machine's status (`GET
// /api/v1/status`): each is held, never fulfilled, as from a daemon that
// hangs.
Given("the hub doesn't answer when asked for its own machine's status", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/status", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
      }
    });
  });
});

When("the hub answers when asked which machine it is", function (this: BrowserWorld) {
  const answer = answerIdentity.get(this);
  assert.ok(answer, "no Given held the hub's answers about which machine it is");
  answer();
});

// The hub never answers the page's request to start a backup (`POST
// /api/v1/operations`): it is held, never fulfilled, as from a daemon that
// hangs (#1690).
Given("the hub doesn't answer a request to start a backup", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
      }
    });
  });
});

/** When the hub got the page's first request to start a backup, per
 *  scenario: set by the steps that refuse its token. */
const startGot = new WeakMap<BrowserWorld, number>();

/** A refusal of the request's CSRF token, as the daemon's request checks
 *  answer one sent with a token the session no longer has. */
const TOKEN_REFUSED = { status: 403, contentType: "application/json", body: JSON.stringify({ code: "csrf-token-invalid" }) };

// The hub holds the page's first request to start a backup for `seconds`,
// then refuses it for its CSRF token, as after signing in again in another
// tab, and never answers the page's read of its session for a fresh token:
// each read after the refusal is held, never fulfilled, as from a daemon
// that hangs (#1718). The read then has only what is left of the start's
// patience, never one of its own.
Given(
  "the hub refuses the token of a request to start a backup after {int} seconds, then doesn't answer the page's read of its session",
  function (this: BrowserWorld, seconds: number) {
    let got = false;
    let refused = false;
    this.contextRoutes.push(async (context) => {
      await context.route("**/api/v1/operations", async (route) => {
        if (route.request().method() !== "POST" || got) {
          await route.fallback();
          return;
        }
        got = true;
        startGot.set(this, Date.now());
        await sleep(seconds * 1000);
        refused = true;
        await route.fulfill(TOKEN_REFUSED).catch(() => {});
      });
      await context.route("**/api/v1/session", async (route) => {
        if (!refused) {
          await route.fallback();
        }
      });
    });
  },
);

// The hub holds the page's first request to start a backup for `seconds`,
// then refuses it for its CSRF token; it answers the page's read of its
// session, and never answers the start sent again with the fresh token,
// which is held, as from a daemon that hangs (#1718).
Given(
  "the hub refuses the token of a request to start a backup after {int} seconds, then doesn't answer the start sent again",
  function (this: BrowserWorld, seconds: number) {
    let got = false;
    this.contextRoutes.push(async (context) => {
      await context.route("**/api/v1/operations", async (route) => {
        if (route.request().method() !== "POST") {
          await route.fallback();
          return;
        }
        if (got) return;
        got = true;
        startGot.set(this, Date.now());
        await sleep(seconds * 1000);
        await route.fulfill(TOKEN_REFUSED).catch(() => {});
      });
    });
  },
);

// The page gave up on the start no later than `seconds` after the hub got
// it: one patience covers the start, the read of a fresh token and the
// start sent again, never one for each (#1718).
Then("the page said so within {int} seconds of the hub getting the start", function (this: BrowserWorld, seconds: number) {
  const got = startGot.get(this);
  assert.ok(got !== undefined, "the hub never got a request to start a backup");
  const took = Date.now() - got;
  assert.ok(took <= seconds * 1000, `the page said so ${took} ms after the hub got the start`);
});

// A sentence the page showed is gone.
Then("the page no longer says {string}", async function (this: BrowserWorld, text: string) {
  await expect(this.page.getByRole("main").getByText(namePattern(text))).toHaveCount(0);
});

// A button the page made busy while its request was on its way is no
// longer busy, so it can be pressed again (#1690): enabled, which neither a
// `disabled` button nor an `aria-disabled` one is.
Then("the button {string} can be pressed again", async function (this: BrowserWorld, name: string) {
  const button = this.page.getByRole("button", { name: namePattern(name) });
  await expect(button).toHaveCount(1);
  await expect(button).toBeEnabled();
});

// Each row by its result's badge and its error code, in the order the
// table shows them.
Then("the table {string} lists, newest first:", async function (this: BrowserWorld, name: string, expected: DataTable) {
  const rows = this.page.getByRole("table", { name: namePattern(name) }).getByRole("row");
  const wanted = expected.hashes();
  // The header's row, then one row for each operation.
  await expect(rows).toHaveCount(wanted.length + 1);
  for (const [place, row] of wanted.entries()) {
    const shown = rows.nth(place + 1);
    const details = row.details ?? "";
    await expect(shown).toContainText(row.result ?? "");
    // The catalog isolates each placeable with bidi marks, which a reader
    // never sees.
    if (details !== "") {
      await expect.poll(async () => (await shown.innerText()).replace(/[\u2068\u2069]/g, "")).toContain(details);
    }
  }
});

Then("the page shows no machine named {string}", async function (this: BrowserWorld, hostname: string) {
  await expect(this.page.getByRole("main")).not.toContainText(hostname);
});

Then("the page shows the machine {string}", async function (this: BrowserWorld, hostname: string) {
  await expect(this.page.getByRole("heading", { level: 2, name: namePattern(hostname) })).toBeVisible();
});

// The start page's notices come before a hub's cards in the page's order,
// as a screen reader and the keyboard walk it (§16, decision 173).
Then("the region {string} comes before the cards", async function (this: BrowserWorld, name: string) {
  const region = this.page.getByRole("region", { name: namePattern(name) });
  await expect(region).toHaveCount(1);
  const first = cards(this).first();
  await expect(first).toBeVisible();
  const before = await region.evaluate(
    (earlier, card) => card !== null && (earlier.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
    await first.elementHandle(),
  );
  assert.ok(before, `the region "${name}" doesn't come before the cards`);
});

/** Whether `earlier` comes before `later` in the page's order, as a screen
 * reader and the keyboard walk it. */
async function comesBefore(earlier: Locator, later: Locator, what: string): Promise<void> {
  await expect(earlier).toHaveCount(1);
  await expect(later.first()).toBeVisible();
  const before = await earlier.evaluate(
    (first, next) => next !== null && (first.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
    await later.first().elementHandle(),
  );
  assert.ok(before, `${what} are out of order`);
}

/** The sentence of the page that reads `words`, whole. */
function sentence(world: BrowserWorld, words: string): Locator {
  return world.page
    .getByRole("main")
    .getByRole("paragraph")
    .filter({ hasText: namePattern(words) });
}

/** The paragraph of the page whose words start with `words`. */
function paragraphStarting(world: BrowserWorld, words: string): Locator {
  const starting = new RegExp(namePattern(words).source.replace(/\$$/, ""));
  return world.page.getByRole("main").getByRole("paragraph").filter({ hasText: starting });
}

// The page's notices are banners (`.banner`) and regions (start_page.rs),
// so its first paragraph after them is the first one outside a notice, a
// banner and a card.
Then("the first paragraph after the page's notices says {string}", async function (this: BrowserWorld, words: string) {
  await expect(sentence(this, words)).toHaveCount(1);
  const paragraphs = await this.page.getByRole("main").getByRole("paragraph").all();
  const outside = [];
  for (const paragraph of paragraphs) {
    const inNotice = await paragraph.evaluate(
      (el) => el.closest(".banner, section, aside, article, [role=region], [role=alert], [role=status], [role=note]") !== null,
    );
    if (!inNotice) outside.push(paragraph);
  }
  const first = outside[0];
  assert.ok(first, "the page has no paragraph outside its notices");
  await expect(first).toHaveText(namePattern(words));
});

// The Label weight (DESIGN.md, Typography): a change of weight alone, in the
// size of the text around it, never a hero number (The Flat Ledger Rule).
Then("the sentence {string} stands at the label's weight, in the text's own size", async function (this: BrowserWorld, words: string) {
  const drawn = await sentence(this, words).evaluate((el) => {
    const main = el.closest("main");
    return {
      weight: Number(getComputedStyle(el).fontWeight),
      size: getComputedStyle(el).fontSize,
      text: main ? getComputedStyle(main).fontSize : "",
    };
  });
  assert.equal(drawn.weight, 600, `the sentence "${words}" is drawn at weight ${drawn.weight}`);
  assert.equal(drawn.size, drawn.text, `the sentence "${words}" is drawn at ${drawn.size}, the text at ${drawn.text}`);
});

Then("the button {string} comes before the sentence {string}", async function (this: BrowserWorld, name: string, words: string) {
  const button = this.page.getByRole("main").getByRole("button", { name: namePattern(name) });
  await comesBefore(button, sentence(this, words), `the button "${name}" and the sentence "${words}"`);
});

Then(
  "the sentence {string} comes before the paragraph starting {string}",
  async function (this: BrowserWorld, words: string, start: string) {
    await comesBefore(sentence(this, words), paragraphStarting(this, start), `the sentence "${words}" and the paragraph "${start}…"`);
  },
);

Then("the button {string} comes before the cards", async function (this: BrowserWorld, name: string) {
  const button = this.page.getByRole("main").getByRole("button", { name: namePattern(name) });
  await comesBefore(button, cards(this), `the button "${name}" and the cards`);
});

// Each character's box tells the line it stands on: a box that starts below
// the last one's middle starts a new line. A space the line wraps at draws
// no box and counts on no line.
Then(
  "no line of the paragraph starting {string} runs past {int} characters",
  async function (this: BrowserWorld, start: string, most: number) {
    const paragraph = paragraphStarting(this, start);
    await expect(paragraph).toHaveCount(1);
    const lines = await paragraph.evaluate((el) => {
      const counted: number[] = [];
      let lastMiddle = Number.NEGATIVE_INFINITY;
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const range = document.createRange();
      for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
        const length = node.textContent?.length ?? 0;
        for (let at = 0; at < length; at += 1) {
          range.setStart(node, at);
          range.setEnd(node, at + 1);
          const box = [...range.getClientRects()].find((rect) => rect.width > 0);
          if (box === undefined) continue;
          if (box.top > lastMiddle) counted.push(0);
          lastMiddle = box.top + box.height / 2;
          counted[counted.length - 1] = (counted.at(-1) ?? 0) + 1;
        }
      }
      return counted;
    });
    const longest = Math.max(...lines);
    assert.ok(longest <= most, `a line of the paragraph "${start}…" runs ${longest} characters: ${JSON.stringify(lines)}`);
  },
);

/** That all of `part` stands within the window's height with the page at
 * its top, wherever the page is scrolled now. */
async function onFirstScreen(part: Locator, what: string): Promise<void> {
  await expect(part).toBeVisible();
  const drawn = await part.evaluate((el) => ({
    bottom: el.getBoundingClientRect().bottom + window.scrollY,
    height: window.innerHeight,
  }));
  assert.ok(
    drawn.bottom <= drawn.height + 0.5,
    `with the page at its top ${what} ends at ${Math.round(drawn.bottom)}px, past the window's ${drawn.height}px`,
  );
}

Then("the sentence {string} stands on the first screen", async function (this: BrowserWorld, words: string) {
  await onFirstScreen(sentence(this, words), `the sentence "${words}"`);
});

Then("the hub's own Back up button stands on the first screen", async function (this: BrowserWorld) {
  const name = await backUpName(this);
  await onFirstScreen((await hubsCard(this)).getByRole("button", { name: namePattern(name) }), `the button "${name}"`);
});

// On the machine's page, named by its hostname: the viewer's time, then the
// machine's in parentheses with its zone named, the zone isolated as
// fetched text is (§4.5).
Then(
  "the time {string} last connected reads in the zone {string} too",
  async function (this: BrowserWorld, hostname: string, zone: string) {
    await expect(this.page.getByRole("heading", { level: 1, name: namePattern(hostname) })).toBeVisible();
    const named = zone.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
    await expect(this.page.getByRole("main").getByText(/^Last connected /)).toContainText(
      new RegExp(`\\(.+ ${ISOLATION}${named}${ISOLATION}\\)`),
    );
  },
);

// The machine's snapshot of its plans as the hub keeps it (migration
// 0025): each row in its place, a last run `minutes ago` with its status,
// a last success `minutes ago`, a next run `in minutes` and, as a release
// of decision 198 tells it, when the plan becomes overdue `in minutes`, or
// `in seconds` for a scenario that waits for it, past when negative
// (migration 0013), each left out when its cell is
// empty, and how many more plans the machine left out of it.
Given(
  "{string} reported these plans to the hub, and {int} more it left out:",
  async function (this: BrowserWorld, hostname: string, leftOut: number, table: DataTable) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    const now = nowOf(this);
    const database = hubDatabase(this);
    // A plan falling overdue while the scenario runs: what the page reads
    // of the machines is kept from its first read, for a step to wait for.
    if (table.hashes().some((row) => row["overdue in seconds"])) recordMachinesReads(this);
    try {
      const take = database.prepare(
        "INSERT INTO sync_plans (machine_id, place, plan_id, last_at, last_outcome, last_success_at, next_run, overdue_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
      );
      const minutes = (cell: string | undefined, sign: number) =>
        cell === undefined || cell === "" ? null : Math.round(now + sign * Number(cell) * 60);
      table.hashes().forEach((row, place) => {
        take.run(
          agent,
          place,
          row.plan ?? "",
          minutes(row["last run minutes ago"], -1),
          row["last run"] ? row["last run"] : null,
          minutes(row["last success minutes ago"], -1),
          minutes(row["next run in minutes"], 1),
          row["overdue in seconds"] ? now + Number(row["overdue in seconds"]) : minutes(row["overdue in minutes"], 1),
        );
      });
      database.prepare("INSERT INTO sync_plan_snapshots (machine_id, left_out) VALUES (?, ?)").run(agent, leftOut);
    } finally {
      database.close();
    }
  },
);

/** The body of each answer the page had to its reads of the hub's
 * machines, from the first, in the order they came. */
const machinesReads = new WeakMap<BrowserWorld, Promise<unknown>[]>();

/** Keeps each answer to the page's reads of the hub's machines in
 * `machinesReads`, from the browser context the scenario opens. */
function recordMachinesReads(world: BrowserWorld): void {
  if (machinesReads.has(world)) return;
  const reads: Promise<unknown>[] = [];
  machinesReads.set(world, reads);
  const record = (context: BrowserContext) =>
    context.on("response", (response) => {
      if (response.ok() && new URL(response.url()).pathname === "/api/v1/hub/dashboard") {
        reads.push(response.json().catch(() => null));
      }
    });
  world.contextRoutes.push(async (context) => {
    record(context);
  });
  if ((world.context as BrowserContext | undefined) !== undefined) record(world.context);
}

// Waits until the page has read the hub's machines and the hub's answer
// says `hostname` needs attention: the read again its plan falling
// overdue asks for has landed, so a step after it checks what the page
// did with it, never what it hasn't read yet. The page has drawn it by
// the next frame.
When("the page has read that {string} needs attention", async function (this: BrowserWorld, hostname: string) {
  const reads = machinesReads.get(this);
  assert.ok(reads, "no plan of this scenario falls overdue in seconds, so its reads aren't kept");
  type Read = { machines?: Array<{ hostname?: string; coverage?: { attention?: unknown } | null }> } | null;
  const read = async () => {
    for (const answer of [...reads]) {
      const machines = ((await answer) as Read)?.machines ?? [];
      if (machines.some((machine) => machine.hostname === hostname && machine.coverage?.attention != null)) return true;
    }
    return false;
  };
  await expect.poll(read, { timeout: patienceMs() }).toBe(true);
  await this.page.evaluate(() => {
    const { promise, resolve } = Promise.withResolvers<void>();
    requestAnimationFrame(() => setTimeout(resolve, 0));
    return promise;
  });
});

// The machine's snapshot of its plans as the hub keeps it when the machine
// reported none (migration 0025): no plan, and none left out.
Given("{string} reported no plans to the hub", async function (this: BrowserWorld, hostname: string) {
  const agent = (await listedMachine(this, hostname))["machine-id"];
  const database = hubDatabase(this);
  try {
    database.prepare("INSERT INTO sync_plan_snapshots (machine_id, left_out) VALUES (?, 0)").run(agent);
  } finally {
    database.close();
  }
});

// The machine's repository whose scheduled runs of one kind were skipped
// three times in a row, as the hub keeps it from the machine's snapshot of
// its plans (migration 0009; decision 184, point 6): after any it told
// before, the last skipped an hour ago. The plans' Given writes the
// snapshot itself.
Given(
  "{string} reported the scheduled {word} of {string} skipped three times in a row, the last because {string}",
  async function (this: BrowserWorld, hostname: string, kinds: string, alias: string, reason: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    const kind = kinds.replace(/s$/, "");
    const database = hubDatabase(this);
    try {
      const { told } = database.prepare("SELECT COUNT(*) AS told FROM sync_skipped_maintenance WHERE machine_id = ?").get(agent) as {
        told: number;
      };
      database
        .prepare("INSERT INTO sync_skipped_maintenance (machine_id, place, alias, kind, reason, skipped_at) VALUES (?, ?, ?, ?, ?, ?)")
        .run(agent, told, alias, kind, reason, nowOf(this) - 3600);
    } finally {
      database.close();
    }
  },
);

/** Has the hub count `total` repository conditions in the machine's
 *  snapshot of its plans (migration 0029), which a step before this one
 *  wrote. */
function countConditions(database: DatabaseSync, machine: string, total: number): void {
  const counted = database.prepare("UPDATE sync_plan_snapshots SET conditions_total = ? WHERE machine_id = ?").run(total, machine);
  assert.equal(counted.changes, 1, `the machine ${machine} reported no plans to the hub`);
}

// The conditions of the machine's repositories that its snapshot of its
// plans names, as the hub keeps them (migration 0029; decision 231), in
// their order, each recorded ID its digit 64 times and none where its cell
// is empty, and how many more the snapshot counts.
Given(
  "{string} reported these repository conditions to the hub, and {int} more it left out:",
  async function (this: BrowserWorld, hostname: string, leftOut: number, table: DataTable) {
    const machine = (await listedMachine(this, hostname))["machine-id"];
    const database = hubDatabase(this);
    try {
      const take = database.prepare(
        "INSERT INTO sync_repository_conditions (machine_id, place, alias, repo_uuid, condition, clears_here) VALUES (?, ?, ?, ?, ?, ?)",
      );
      const rows = table.hashes();
      rows.forEach((row, place) => {
        const id = row["recorded ID"] ? row["recorded ID"].repeat(64) : null;
        take.run(machine, place, row.repository ?? "", id, row.condition ?? "", row["ended by a check there"] === "yes" ? 1 : 0);
      });
      countConditions(database, machine, rows.length + leftOut);
    } finally {
      database.close();
    }
  },
);

Given(
  "{string} reported {int} repository conditions to the hub and named none",
  async function (this: BrowserWorld, hostname: string, total: number) {
    const machine = (await listedMachine(this, hostname))["machine-id"];
    const database = hubDatabase(this);
    try {
      countConditions(database, machine, total);
    } finally {
      database.close();
    }
  },
);

// The latest progress of the machine's operation numbered `n`, as the hub
// keeps it (migration 0025): a backup's bytes at the instant `at`.
Given(
  "{string} reported operation {int} backing up {int} of {int} bytes at {string}",
  async function (this: BrowserWorld, hostname: string, n: number, current: number, total: number, at: string) {
    const agent = (await listedMachine(this, hostname))["machine-id"];
    const database = hubDatabase(this);
    try {
      database
        .prepare("INSERT INTO sync_progress (machine_id, op_id, step, unit, current, total, at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .run(agent, operationId(n), "backing-up", "bytes", current, total, Math.floor(Date.parse(at) / 1000));
    } finally {
      database.close();
    }
  },
);

// Each row by its plan, its last run's badge and, when the cell names one,
// its next run's words, in the order the table shows them.
Then("the table {string} lists, in order:", async function (this: BrowserWorld, name: string, expected: DataTable) {
  const rows = this.page.getByRole("table", { name: namePattern(name) }).getByRole("row");
  const wanted = expected.hashes();
  // The header's row, then one row for each plan.
  await expect(rows).toHaveCount(wanted.length + 1);
  for (const [place, row] of wanted.entries()) {
    const shown = rows.nth(place + 1);
    await expect(shown.getByRole("rowheader")).toHaveText(namePattern(row.plan ?? ""));
    await expect(shown).toContainText(row["last run"] ?? "");
    const next = row["next run"] ?? "";
    if (next !== "") await expect(shown).toContainText(next);
  }
});

/** The machines' cards on the page, in its order. */
function cards(world: BrowserWorld): Locator {
  return world.page.getByRole("main").getByRole("article");
}

/** Who the hub's own machine is, as the hub tells its page. */
async function hubItself(world: BrowserWorld): Promise<{ hostname: string; machineId: string }> {
  const answer = await askHub(world, "/api/v1/machine");
  assert.equal(answer.status, 200, `the hub didn't say who it is: ${answer.text}`);
  const { hostname, "machine-id": machineId } = JSON.parse(answer.text) as { hostname?: string; "machine-id"?: string };
  assert.ok(hostname && machineId, `the hub names no hostname or machine ID: ${answer.text}`);
  return { hostname, machineId };
}

/** The hub's own card, named by its hostname and the words "This hub". */
async function hubsCard(world: BrowserWorld): Promise<Locator> {
  const { hostname } = await hubItself(world);
  return cardIn(world.page.getByRole("main"), `${hostname} This hub`);
}

/** The card of the approved machine named `hostname`. */
function machineCard(world: BrowserWorld, hostname: string): Locator {
  return cardIn(world.page.getByRole("main"), hostname);
}

When("I open the page of the machine {string}", async function (this: BrowserWorld, hostname: string) {
  const { "machine-id": id } = await listedMachine(this, hostname);
  await this.open(`/machines/${id}`);
});

Then("the first card is the hub's own, marked {string}", async function (this: BrowserWorld, mark: string) {
  const { hostname } = await hubItself(this);
  await expect(cards(this).first()).toHaveAccessibleName(namePattern(`${hostname} ${mark}`));
});

Then("the cards after it are, in order:", async function (this: BrowserWorld, expected: DataTable) {
  const wanted = expected.hashes().map((row) => row.machine ?? "");
  await expect(cards(this)).toHaveCount(wanted.length + 1);
  for (const [place, hostname] of wanted.entries()) {
    await expect(cards(this).nth(place + 1)).toHaveAccessibleName(namePattern(hostname));
  }
});

Then("the card {string} tells its status {string}", async function (this: BrowserWorld, hostname: string, status: string) {
  await expect(statusOf(machineCard(this, hostname), status)).toBeVisible();
});

Then("the hub's own card tells its status {string}", async function (this: BrowserWorld, status: string) {
  await expect(statusOf(await hubsCard(this), status)).toBeVisible();
});

// A machine's page is titled by its hostname once its read answers (WCAG
// 2.4.2), the name isolated as fetched text is (§4.5).
Then("the page is titled after the machine: {string}", async function (this: BrowserWorld, title: string) {
  await expect(this.page).toHaveTitle(namePattern(title));
});

Then("the card {string} tells {string}: {string}", async function (this: BrowserWorld, hostname: string, term: string, value: string) {
  await expect(await factOf(machineCard(this, hostname), term)).toHaveText(namePattern(value));
});

// The card has no term `term`: a fact it leaves out, by its term's name.
Then("the card {string} doesn't tell {string}", async function (this: BrowserWorld, hostname: string, term: string) {
  const card = machineCard(this, hostname);
  await expect(card).toBeVisible();
  await expect(card.getByRole("term").filter({ hasText: namePattern(term) })).toHaveCount(0);
});

// The hub's own card tells the build the daemon runs, as the footer does.
Then("the hub's own card tells {string}: the running version", async function (this: BrowserWorld, term: string) {
  await expect(await factOf(await hubsCard(this), term)).toHaveText(namePattern(await runningBuild()));
});

// Each a time element whose `datetime` a machine can read (#115).
Then(
  "the card {string} tells its {string} and {string} as times",
  async function (this: BrowserWorld, hostname: string, first: string, second: string) {
    for (const term of [first, second]) {
      const time = (await factOf(machineCard(this, hostname), term)).getByRole("time");
      await expect(time).toHaveCount(1);
      await expect(time).toHaveAttribute("datetime", /\S/);
    }
  },
);

// Its time element reads the instant `minutes` ago, give or take the
// minutes the scenario takes.
Then(
  "the card {string} tells its {string} as {int} minutes ago",
  async function (this: BrowserWorld, hostname: string, term: string, minutes: number) {
    const time = (await factOf(machineCard(this, hostname), term)).getByRole("time");
    await expect(time).toHaveCount(1);
    const at = Date.parse((await time.first().getAttribute("datetime")) ?? "");
    const ago = (Date.now() - at) / 60_000;
    assert.ok(Math.abs(ago - minutes) <= 2, `"${term}" reads ${ago} minutes ago, not ${minutes}`);
  },
);

// Its facts' terms, each in its place and none else.
Then("the card {string} tells, in order:", async function (this: BrowserWorld, hostname: string, expected: DataTable) {
  const terms = machineCard(this, hostname).getByRole("term");
  await expect(terms).toHaveText(expected.hashes().map((row) => namePattern(row.term ?? "")));
});

Then("the card {string} says {string} once in words", async function (this: BrowserWorld, hostname: string, word: string) {
  await saysOnce(machineCard(this, hostname), word);
});

// Waited on: a read that lands after the step begins takes the words away.
Then("the card {string} no longer says {string}", async function (this: BrowserWorld, hostname: string, words: string) {
  const card = machineCard(this, hostname);
  await expect(card).toHaveCount(1);
  await expect(card.getByText(namePattern(words))).toHaveCount(0);
});

Then("the card {string} has no attention mark", async function (this: BrowserWorld, hostname: string) {
  const card = machineCard(this, hostname);
  await expect(card).toHaveCount(1);
  await expect(attentionMark(card)).toHaveCount(0);
});

Then("the hub's own card has no attention mark", async function (this: BrowserWorld) {
  const card = await hubsCard(this);
  await expect(card).toHaveCount(1);
  await expect(attentionMark(card)).toHaveCount(0);
});

Then(
  "the card {string} is marked as needing attention, its words starting {string}",
  async function (this: BrowserWorld, hostname: string, words: string) {
    await markedWith(machineCard(this, hostname), words);
  },
);

// Each row an attention mark of the card, in the card's order, and no other.
Then(
  "the card {string} is marked as needing attention for each of these, in order:",
  async function (this: BrowserWorld, hostname: string, table: DataTable) {
    await markedWithEach(
      machineCard(this, hostname),
      table.hashes().map((row) => row["words starting"] ?? ""),
    );
  },
);

Then(
  "the hub's own card is marked as needing attention, its words starting {string}",
  async function (this: BrowserWorld, words: string) {
    await markedWith(await hubsCard(this), words);
  },
);

Then(
  "the hub's own card is marked as needing attention twice, its words starting {string} and {string}",
  async function (this: BrowserWorld, first: string, second: string) {
    await markedWithEach(await hubsCard(this), [first, second]);
  },
);

/** That the page's sentence links to the page of the machine `id` with
 *  words that start with `words`. */
async function linksWithWordsStarting(world: BrowserWorld, id: string, words: string): Promise<void> {
  const start = [...words].map((ch) => ch.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(ISOLATION);
  const link = world.page.getByRole("main").getByRole("link", { name: new RegExp(`^${ISOLATION}${start}`) });
  await expect(link).toHaveCount(1);
  await expect(link).toHaveAttribute("href", `/machines/${id}`);
}

// The sentence's link to a machine that needs attention: words that start
// with its hostname, leading to its page.
Then(
  "the page links to the page of the machine {string} with words starting {string}",
  async function (this: BrowserWorld, hostname: string, words: string) {
    const { "machine-id": id } = await listedMachine(this, hostname);
    await linksWithWordsStarting(this, id, words);
  },
);

// The sentence's link to the hub's own machine when it needs attention:
// words that start with `words`, leading to its page.
Then("the page links to the hub's own page with words starting {string}", async function (this: BrowserWorld, words: string) {
  const { machineId } = await hubItself(this);
  await linksWithWordsStarting(this, machineId, words);
});

Then("the page's address is the page of the machine {string}", async function (this: BrowserWorld, hostname: string) {
  const { "machine-id": id } = await listedMachine(this, hostname);
  await expect(this.page).toHaveURL((url) => url.pathname === `/machines/${id}`);
});

Then("the cards stand in one column, each inside the page", async function (this: BrowserWorld) {
  await standInOneColumn(cards(this));
});

Then("the card {string} stands beside the hub's own", async function (this: BrowserWorld, hostname: string) {
  await standSideBySide(await hubsCard(this), machineCard(this, hostname));
});

// Until the hub can ask a paired machine to back up (#1464), its card holds
// no Back up menu, not even one shown unavailable.
Then("the card {string} has the link {string} and no button", async function (this: BrowserWorld, hostname: string, link: string) {
  const card = machineCard(this, hostname);
  await expect(card.getByRole("link")).toHaveCount(1);
  await expect(card.getByRole("link", { name: namePattern(link) })).toHaveCount(1);
  await expect(card.getByRole("button")).toHaveCount(0);
});

// A hub with no plan has nothing to back up: its card offers no menu, and
// its one link is its title's (§16, decision 189).
// With no button, its actions are empty, and an empty part takes no room,
// so the cards beside it keep no space at their foot (§16, decision 189).
Then("the hub's own card has no link but its title's, and no button", async function (this: BrowserWorld) {
  const card = await hubsCard(this);
  await onlyTitleLinks(card);
  await expect(card.getByRole("button")).toHaveCount(0);
  const roomy = await card.evaluate((article) =>
    [...article.querySelectorAll<HTMLElement>("div, p, span")]
      .filter((part) => part.childElementCount === 0 && (part.textContent ?? "").trim() === "")
      .filter((part) => {
        const drawn = getComputedStyle(part);
        const margins = Number.parseFloat(drawn.marginBlockStart) + Number.parseFloat(drawn.marginBlockEnd);
        return drawn.display !== "none" && part.getBoundingClientRect().height + margins > 0;
      })
      .map((part) => part.outerHTML.slice(0, 80)),
  );
  assert.deepEqual(roomy, [], "an empty part of the hub's own card takes room");
});

// A card's hostname is its link to the machine's page (§16, decision 189).
Then(
  "the link {string} is the title of the card {string}, its first stop for Tab",
  async function (this: BrowserWorld, link: string, hostname: string) {
    const { "machine-id": id } = await listedMachine(this, hostname);
    await titleLinks(machineCard(this, hostname), link, `/machines/${id}`);
  },
);

// "This hub" stands in the heading, so in the card's name, but outside the
// link, whose name is the hostname alone (2.5.3).
Then("the hub's own card is titled by a link to its page named by its hostname alone", async function (this: BrowserWorld) {
  const { hostname, machineId } = await hubItself(this);
  await titleLinks(await hubsCard(this), hostname, `/machines/${machineId}`);
});

Then(
  "the hub's own card tells its status {string} first after its heading, then the words {string}",
  async function (this: BrowserWorld, status: string, mark: string) {
    await statusComesFirst(await hubsCard(this), status, mark);
  },
);

Then(
  "the card {string} tells its status {string} first after its heading, then the words {string}",
  async function (this: BrowserWorld, hostname: string, status: string, mark: string) {
    await statusComesFirst(machineCard(this, hostname), status, mark);
  },
);

Then(
  "the hub's own status badge {string} and the status badge {string} of the card {string} stand at one height",
  async function (this: BrowserWorld, own: string, status: string, hostname: string) {
    await badgesAtOneHeight([
      { card: await hubsCard(this), status: own },
      { card: machineCard(this, hostname), status },
    ]);
  },
);

// The hub's own Back up menu is named by the machine it backs up, as its
// title is (The Summary Card Rule, DESIGN.md).
async function backUpName(world: BrowserWorld): Promise<string> {
  const { hostname } = await hubItself(world);
  return `Back up ${hostname}`;
}

When("I press Tab until focus is on the hub's own Back up button", async function (this: BrowserWorld) {
  await pressUntilFocusIsOn(this, "Tab", "button", await backUpName(this));
});

Then("focus is on the hub's own Back up button", async function (this: BrowserWorld) {
  const name = await backUpName(this);
  await focusComesTo(this.page, journey(this.page).byRole("button", { name: namePattern(name) }), `the button "${name}"`);
});

Then("the hub's own Back up button is collapsed", async function (this: BrowserWorld) {
  const button = this.page.getByRole("button", { name: namePattern(await backUpName(this)) });
  await expect(button).toHaveAttribute("aria-expanded", "false");
});

Then("the menu of the hub's own Back up button lies inside the window", async function (this: BrowserWorld) {
  await menuLiesInsideWindow(this.page, await backUpName(this));
});

// The menu ends the card's actions (§16, decision 189).
Then("the hub's own Back up button is the last control of its card", async function (this: BrowserWorld) {
  await menuEnds(await hubsCard(this), await backUpName(this));
});

// The card's title, its hostname, is the link before its Back up menu.
When("I press Shift+Tab until focus is on the hub's own title link", async function (this: BrowserWorld) {
  const { hostname } = await hubItself(this);
  await pressUntilFocusIsOn(this, "Shift+Tab", "link", hostname);
});

Then("focus is on the hub's own main heading", async function (this: BrowserWorld) {
  const { hostname, machineId } = await hubItself(this);
  const keys = journey(this.page);
  await keys.assertFocused(keys.byRole("heading", { level: 1, name: namePattern(hostname) }), `the main heading "${hostname}"`);
  await expect(this.page).toHaveURL((url) => url.pathname === `/machines/${machineId}`);
});

Then(
  "the hub's own table of plans lists {string} with its last run {string}",
  async function (this: BrowserWorld, plan: string, lastRun: string) {
    const { hostname } = await hubItself(this);
    const table = this.page.getByRole("table", { name: namePattern(`Plans of ${hostname}`) });
    const row = table.getByRole("row").filter({ has: this.page.getByRole("rowheader", { name: namePattern(plan) }) });
    await expect(row).toHaveCount(1);
    await expect(row).toContainText(lastRun);
  },
);

Then("the hub's own table of latest operations lists one, {string}", async function (this: BrowserWorld, outcome: string) {
  const { hostname } = await hubItself(this);
  const rows = this.page.getByRole("table", { name: namePattern(`Latest operations of ${hostname}`) }).getByRole("row");
  // The header's row, then the one operation.
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(1)).toContainText(outcome);
});

/** Lets the hub answer the dashboard's readings it holds back, per
 *  scenario: set by the step that holds them. */
const answerReadings = new WeakMap<BrowserWorld, () => void>();

// From now on the hub holds back every reading of its machines (`GET
// /api/v1/hub/dashboard`) until a later step lets them through, so a step
// between sees what the page shows while it waits, however long its checks
// take; each reading after that reaches the hub at once.
When("the hub holds back its answers to the dashboard's readings of the hub's machines", async function (this: BrowserWorld) {
  const { promise: through, resolve } = Promise.withResolvers<void>();
  answerReadings.set(this, resolve);
  await this.page.context().route("**/api/v1/hub/dashboard", async (route) => {
    if (route.request().method() === "GET") {
      await through;
    }
    await route.fallback();
  });
});

// As the step above, from the page's first reading on: the hold is set
// before the page opens.
Given("the hub holds back its answers to the dashboard's first readings of the hub's machines", function (this: BrowserWorld) {
  const { promise: through, resolve } = Promise.withResolvers<void>();
  answerReadings.set(this, resolve);
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/dashboard", async (route) => {
      if (route.request().method() === "GET") {
        await through;
      }
      await route.fallback();
    });
  });
});

When("the hub gives the answers it held back to the dashboard's readings of the hub's machines", function (this: BrowserWorld) {
  const answer = answerReadings.get(this);
  assert.ok(answer, "no step held back the dashboard's readings of the hub's machines");
  answer();
});

/** What a scenario's hub says of its machines' connections, by hostname,
 *  and the page's events streams, each relayed to the hub, once a Given has
 *  set one machine online. */
type Relay = { online: Map<string, boolean>; streams: Set<WebSocketRoute>; told: number };
const relays = new WeakMap<BrowserWorld, Relay>();

/** The scenario's relay, set up the first time it is asked for, before the
 *  page opens: the page's events streams reach the hub through it, so a step
 *  can tell the page what the hub heard, and the hub's answers about its
 *  machines say each machine online or not as the scenario has it. Whether
 *  a machine is online is what the hub holds in memory while the machine
 *  holds its connection, which a scenario's machines, paired from their
 *  terminals, never hold; `features/fleet/staying_connected.feature` runs
 *  the hub's side of it. */
function relay(world: BrowserWorld): Relay {
  const known = relays.get(world);
  if (known !== undefined) return known;
  const made: Relay = { online: new Map(), streams: new Set(), told: 0 };
  relays.set(world, made);
  world.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/hub/dashboard", async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      const response = await route.fetch();
      const json = (await response.json()) as { machines?: Array<{ hostname: string; online?: boolean }> };
      for (const machine of json.machines ?? []) {
        const online = made.online.get(machine.hostname);
        if (online !== undefined) machine.online = online;
      }
      await route.fulfill({ response, json });
    });
    await context.routeWebSocket(
      (url) => url.pathname === "/api/v1/events",
      (stream) => {
        const hub = stream.connectToServer();
        made.streams.add(stream);
        stream.onClose((code, reason) => {
          made.streams.delete(stream);
          void hub.close({ code, reason });
        });
      },
    );
  });
  return made;
}

Given("{string} is online on the hub", function (this: BrowserWorld, hostname: string) {
  relay(this).online.set(hostname, true);
});

/** One thing the hub hears of a machine, as a scenario words it: "went
 *  offline", "came online", "backup of <plan> failed" or "succeeded", or
 *  "operation <n> backing up <current> of <total> bytes at <instant>",
 *  "operation <n> again", or "<n> repository conditions unnamed". */
type Heard = { hostname: string; news: string };

/** The hub hears each of `heard` at once, as one machine's report and
 *  another's connection closing land between two of the page's reads: it
 *  holds what each says (its database, or its memory of connections), and
 *  then tells the page, over each of its events streams, that a machine
 *  changed, which reads the machines again. The events are numbered in an
 *  epoch of the scenario's own, which no read of the page resumes from.
 *  With `untilRead`, it then waits until a read of the machines the page
 *  asked for after hearing them has come back and the page has drawn it, so
 *  the steps after it, which may move the page's clock on, find what the
 *  page made of it. */
async function hear(world: BrowserWorld, heard: Heard[], untilRead = false): Promise<void> {
  const { online, streams } = relay(world);
  const at = Math.floor(Date.now() / 1000);
  const told: Array<Record<string, unknown>> = [];
  for (const { hostname, news } of heard) {
    const machine = (await listedMachine(world, hostname))["machine-id"];
    const backup = /^backup of (.+) (failed|succeeded)$/.exec(news);
    const unnamed = /^(\d+) repository conditions unnamed$/.exec(news);
    const progress = /^operation (\d+) (?:backing up (\d+) of (\d+) bytes at (.+)|again)$/.exec(news);
    if (news === "went offline" || news === "came online") {
      online.set(hostname, news === "came online");
      told.push({
        type: news === "came online" ? "machine-online" : "machine-offline",
        machine,
        at: new Date(at * 1000).toISOString(),
      });
    } else if (backup !== null) {
      const [, plan, outcome] = backup;
      const database = hubDatabase(world);
      try {
        const changed = database
          .prepare(
            "UPDATE sync_plans SET last_at = ?, last_outcome = ?, last_success_at = CASE WHEN ? THEN ? ELSE last_success_at END WHERE machine_id = ? AND plan_id = ?",
          )
          .run(at, outcome ?? "", outcome === "succeeded" ? 1 : 0, at, machine, plan ?? "");
        assert.equal(changed.changes, 1, `"${hostname}" reported no plan "${plan}" to the hub`);
      } finally {
        database.close();
      }
      told.push({ type: "machine-plans", machine });
    } else if (unnamed !== null) {
      const database = hubDatabase(world);
      try {
        countConditions(database, machine, Number(unnamed[1]));
      } finally {
        database.close();
      }
      told.push({ type: "machine-plans", machine });
    } else if (progress !== null) {
      const [, n, current, total, reportedAt] = progress;
      const operation = operationId(Number(n));
      const database = hubDatabase(world);
      try {
        if (reportedAt !== undefined) {
          // The hub keeps the latest progress of any of the machine's
          // operations (`KEEP_PROGRESS`), so another operation's takes the
          // place of the one before it.
          const changed = database
            .prepare("UPDATE sync_progress SET op_id = ?, current = ?, total = ?, at = ? WHERE machine_id = ?")
            .run(operation, Number(current), Number(total), Math.floor(Date.parse(reportedAt) / 1000), machine);
          assert.equal(changed.changes, 1, `"${hostname}" reported no progress to the hub`);
        }
        const held = database
          .prepare("SELECT step, unit, current, total, at FROM sync_progress WHERE machine_id = ? AND op_id = ?")
          .get(machine, operation) as { step: string; unit: string; current: number; total: number; at: number } | undefined;
        assert.ok(held, `the hub holds no progress of operation ${n} of "${hostname}"`);
        told.push({
          type: "machine-progress",
          machine,
          progress: { ...held, operation, at: new Date(held.at * 1000).toISOString() },
        });
      } finally {
        database.close();
      }
    } else {
      assert.fail(`the hub can't hear that "${hostname}" ${news}`);
    }
  }
  await expect.poll(() => streams.size, { timeout: patienceMs() }).toBeGreaterThan(0);
  const { page } = world;
  const asked = new Set<Request>();
  const ask = (request: Request) => {
    if (request.method() === "GET" && new URL(request.url()).pathname === "/api/v1/hub/dashboard") asked.add(request);
  };
  const read = untilRead
    ? page.waitForEvent("requestfinished", { predicate: (request) => asked.has(request), timeout: patienceMs() })
    : undefined;
  if (untilRead) page.on("request", ask);
  try {
    const state = relay(world);
    for (const event of told) {
      state.told += 1;
      const frame = JSON.stringify({ ...event, epoch: "scenario", seq: state.told });
      for (const stream of streams) stream.send(frame);
    }
    await read;
  } finally {
    page.off("request", ask);
  }
  if (untilRead) {
    await page.evaluate(() => {
      const { promise, resolve } = Promise.withResolvers<void>();
      requestAnimationFrame(() => setTimeout(resolve, 0));
      return promise;
    });
  }
}

When("the hub hears that {string} went offline", async function (this: BrowserWorld, hostname: string) {
  await hear(this, [{ hostname, news: "went offline" }]);
});

When(
  "the hub hears that the backup of {string} on {string} {word}",
  async function (this: BrowserWorld, plan: string, hostname: string, outcome: string) {
    await hear(this, [{ hostname, news: `backup of ${plan} ${outcome}` }]);
  },
);

// The machine's next report of its plans counts repository conditions and
// names none of them.
When(
  "the hub hears that {string} has {int} repository conditions its report doesn't name",
  async function (this: BrowserWorld, hostname: string, total: number) {
    await hear(this, [{ hostname, news: `${total} repository conditions unnamed` }]);
  },
);

// The machine's operation numbered `n` reports progress, which the hub keeps
// as the operation's latest and tells the page of: a backup's bytes at the
// instant `at`, by the machine's clock.
When(
  "the hub hears that {string} reported operation {int} backing up {int} of {int} bytes at {string}",
  async function (this: BrowserWorld, hostname: string, n: number, current: number, total: number, at: string) {
    await hear(this, [{ hostname, news: `operation ${n} backing up ${current} of ${total} bytes at ${at}` }], true);
  },
);

// The hub tells the page again of the progress it holds of the machine's
// operation numbered `n`, unchanged, as it does when the machine sends the
// same reading again: the page reads the machines again and hears it again.
When(
  "the hub hears again the progress of operation {int} on {string}",
  async function (this: BrowserWorld, n: number, hostname: string) {
    await hear(this, [{ hostname, news: `operation ${n} again` }], true);
  },
);

// Each row a machine and what the hub heard of it, all heard before the
// page reads the machines again.
When("the hub hears at once:", async function (this: BrowserWorld, table: DataTable) {
  await hear(
    this,
    table.hashes().map((row) => ({ hostname: row.machine ?? "", news: row.news ?? "" })),
  );
});

// The hub queues the page's request to start a backup, as far as the page
// can tell: it answers it at once, as it does once the operation log holds
// the backup queued, but runs nothing, so the card never shows a run of
// the plan and what it says of the start stays (#1953).
Given("the hub accepts a request to start a backup but runs nothing", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      await route.fulfill({ status: 202, contentType: "application/json", body: "{}" }).catch(() => {});
    });
  });
});

// As above, after holding the request for `seconds`, so the page waits on
// the hub's answer meanwhile (#1953).
Given(
  "the hub holds a request to start a backup for {int} seconds, then accepts it but runs nothing",
  function (this: BrowserWorld, seconds: number) {
    this.contextRoutes.push(async (context) => {
      await context.route("**/api/v1/operations", async (route) => {
        if (route.request().method() !== "POST") {
          await route.fallback();
          return;
        }
        await sleep(seconds * 1000);
        await route.fulfill({ status: 202, contentType: "application/json", body: "{}" }).catch(() => {});
      });
    });
  },
);

/** What queues the start the hub holds, per scenario, once a step lets it
 *  go: it resolves once the hub holds the backup queued. */
const heldStarts = new WeakMap<BrowserWorld, () => Promise<void>>();

/** Sends the page's start `body` on to the hub, which queues it. */
async function queueOnHub(world: BrowserWorld, body: unknown): Promise<void> {
  const answer = await askHub(world, "/api/v1/operations", body);
  assert.ok(answer.status < 300, `the hub refused the start sent on: ${answer.status} ${answer.text}`);
}

// The hub holds the page's request to start a backup, past the page's
// patience, until a step lets it go, then queues it all the same, as a hub
// that answers late does (decision 175's known limits; #1954): the request
// goes on to the hub, which runs the backup, whatever became of the page's
// wait. Held by a step, not a time, so the steps between see the page's
// wait end however long they take.
Given("the hub holds a request to start a backup until a step lets it go, then queues it all the same", function (this: BrowserWorld) {
  const world = this;
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      const body: unknown = route.request().postDataJSON();
      const { promise: queued, resolve } = Promise.withResolvers<void>();
      heldStarts.set(world, async () => {
        await queueOnHub(world, body);
        resolve();
      });
      await queued;
      await route.abort().catch(() => {});
    });
  });
});

// The hub answers the page's request to start a backup at once, as one
// that holds it queued does, but queues it only once a step lets it go, so
// the steps between see what the card says of the start before the plan's
// run shows (#1953).
Given("the hub accepts a request to start a backup at once, but queues it only once a step lets it go", function (this: BrowserWorld) {
  const world = this;
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      const body: unknown = route.request().postDataJSON();
      heldStarts.set(world, () => queueOnHub(world, body));
      await route.fulfill({ status: 202, contentType: "application/json", body: "{}" }).catch(() => {});
    });
  });
});

When("the hub queues the held start", async function (this: BrowserWorld) {
  const queue = heldStarts.get(this);
  assert.ok(queue, "the hub holds no start: the page sent none, or a step queued it already");
  heldStarts.delete(this);
  await queue();
});

// The hub plans the next run of its own plan `plan` `first` minutes from
// when the scenario starts, and, once the page's clock has passed it, as
// when that run was skipped, `then` minutes after it (#1689): each read of
// the hub's status says the next run as it stands on the page's clock
// then, and only a read tells the page it moved on.
Given(
  "the hub plans the next run of its plan {string} in {int} minutes, and once that has passed, {int} minutes after it",
  function (this: BrowserWorld, plan: string, first: number, then: number) {
    const world = this;
    const firstAt = Date.now() + first * 60_000;
    const thenAt = firstAt + then * 60_000;
    this.contextRoutes.push(async (context) => {
      await context.route(
        (url) => url.pathname === "/api/v1/status",
        async (route) => {
          if (route.request().method() !== "GET") return route.fallback();
          const response = await route.fetch();
          const body = (await response.json()) as { plans?: { id: string; "next-run"?: string | null }[] };
          const now = await world.page.evaluate(() => Date.now());
          const next = new Date(now < firstAt ? firstAt : thenAt).toISOString();
          const planned = body.plans?.find((listed) => listed.id === plan);
          assert.ok(planned, `the hub's status lists no plan "${plan}"`);
          planned["next-run"] = next;
          await route.fulfill({ response, json: body });
        },
      );
    });
  },
);

Then("the hub's own card tells {string}: {string}", async function (this: BrowserWorld, term: string, value: string) {
  await expect(await factOf(await hubsCard(this), term)).toHaveText(namePattern(value));
});

// The hub refuses the page's request to start a backup, as one does while
// a backup of the plan already waits for its turn (409).
Given("the hub refuses a request to start a backup of {string}, one already waiting", function (this: BrowserWorld, plan: string) {
  const refusal = { code: "plan-run-waiting", args: { plan: { type: "text", value: plan } } };
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      await route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify(refusal) }).catch(() => {});
    });
  });
});

/** The hub's own Back up button, named by its hostname. */
async function backUpButton(world: BrowserWorld): Promise<Locator> {
  return (await hubsCard(world)).getByRole("button", { name: namePattern(await backUpName(world)) });
}

const ISOLATION_MARKS = /[\u2066-\u2069]/g;

/** The paragraphs of the hub's own card a screen reader is given as
 *  `words`, read from the accessibility tree: the room the line beside the
 *  Back up button keeps for longer lines is hidden from it, so it never
 *  counts. A paragraph gone meanwhile says nothing. */
async function cardLinesSaying(world: BrowserWorld, words: string): Promise<Locator[]> {
  const saying: Locator[] = [];
  for (const paragraph of await (await hubsCard(world)).getByRole("paragraph").all()) {
    const snapshot = await paragraph.ariaSnapshot({ timeout: 1_000 }).catch(() => "");
    const said = snapshot
      .trim()
      .replace(ISOLATION_MARKS, "")
      .replace(/^- paragraph:\s*/, "")
      .replace(/^"(.*)"$/, "$1");
    if (said === words) saying.push(paragraph);
  }
  return saying;
}

// The line beside the Back up button (#1953), as a screen reader is given
// it, and as a reader sees it: before the button on its row, or, where the
// row has no room for it, on a line of its own just above the button.
Then("the hub's own card says {string} beside its Back up button", async function (this: BrowserWorld, words: string) {
  await expect.poll(async () => (await cardLinesSaying(this, words)).length).toBe(1);
  const [line] = await cardLinesSaying(this, words);
  assert.ok(line, `the hub's own card no longer says "${words}"`);
  const [lineBox, buttonBox] = [await line.boundingBox(), await (await backUpButton(this)).boundingBox()];
  assert.ok(lineBox && buttonBox, `"${words}" or the hub's own Back up button isn't shown`);
  const lineEnd = lineBox.y + lineBox.height;
  const onItsRow = lineBox.y < buttonBox.y + buttonBox.height && buttonBox.y < lineEnd;
  const before = lineBox.x + lineBox.width <= buttonBox.x + ROUNDING_PX;
  const justAbove = lineEnd <= buttonBox.y + ROUNDING_PX && buttonBox.y - lineEnd <= buttonBox.height;
  assert.ok(
    (onItsRow && before) || justAbove,
    `"${words}" stands at ${JSON.stringify(lineBox)}, not beside the hub's own Back up button at ${JSON.stringify(buttonBox)}`,
  );
});

Then("the hub's own card no longer says {string}", async function (this: BrowserWorld, words: string) {
  await expect.poll(async () => (await cardLinesSaying(this, words)).length).toBe(0);
});

/** Where the hub's own Back up button stood, per scenario, on the page. */
const backUpStood = new WeakMap<BrowserWorld, { x: number; y: number }>();

async function backUpAt(world: BrowserWorld): Promise<{ x: number; y: number }> {
  return (await backUpButton(world)).evaluate((element) => {
    const box = element.getBoundingClientRect();
    return { x: box.left + window.scrollX, y: box.top + window.scrollY };
  });
}

When("I note where the hub's own Back up button stands", async function (this: BrowserWorld) {
  backUpStood.set(this, await backUpAt(this));
});

// Nothing the card says of a start moves the button (#1953): its line
// keeps its room before it shows.
Then("the hub's own Back up button stands where it stood", async function (this: BrowserWorld) {
  const stood = backUpStood.get(this);
  assert.ok(stood, "no step noted where the button stood");
  const now = await backUpAt(this);
  assert.ok(
    Math.abs(now.x - stood.x) <= ROUNDING_PX && Math.abs(now.y - stood.y) <= ROUNDING_PX,
    `the button moved from ${JSON.stringify(stood)} to ${JSON.stringify(now)}`,
  );
});

// Busy as a busy button is (§4.5): unavailable, still named by its words,
// a spinner a screen reader skips where its chevron was. The spinner and
// the chevron are hidden from the accessibility tree, so no role finds
// them: their classes do, to tell which one the button shows.
Then(
  "the hub's own Back up button is busy, a spinner a screen reader skips in its chevron's place",
  async function (this: BrowserWorld) {
    const button = await backUpButton(this);
    await expect(button).toHaveAttribute("aria-disabled", "true");
    await expect(button).not.toHaveAttribute("disabled");
    await expect(button).toHaveAccessibleName(namePattern(await backUpName(this)));
    await expect(button.locator(".spinner-graphic")).toHaveCount(1);
    await expect(button.locator(".icon")).toHaveCount(0);
    await expect(button.getByRole("img")).toHaveCount(0);
  },
);

// As above: the spinner and the chevron have no role to find them by.
Then("the hub's own Back up button is not busy, its chevron back in its place", async function (this: BrowserWorld) {
  const button = await backUpButton(this);
  await expect(button).not.toHaveAttribute("aria-disabled");
  await expect(button.locator(".spinner-graphic")).toHaveCount(0);
  await expect(button.locator(".icon")).toHaveCount(1);
});

// The alert of a start (#1954): in the hub's own card, below its facts and
// above its Back up button, which it describes as the alert reads: the
// word its icon is named by for its tone ("Warning"), then its words. An
// alert is no live region and has no role (the page says it through the
// announcer), so its class finds it, as `alert.ts`'s steps do.
Then(
  "the hub's own card shows a(n) {word} alert {string} between its facts and its Back up button",
  async function (this: BrowserWorld, tone: string, words: string) {
    const card = await hubsCard(this);
    const alert = card.locator(".alert").filter({ hasText: namePattern(words) });
    await expect(alert).toHaveCount(1);
    await expect(alert).toBeVisible();
    const button = await backUpButton(this);
    const iconName = `${tone.charAt(0).toUpperCase()}${tone.slice(1)}`;
    const described = [...words].map((ch) => ch.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(ISOLATION);
    await expect(button).toHaveAccessibleDescription(new RegExp(`^${iconName} ${ISOLATION}${described}${ISOLATION}$`));
    const factsEnd = await card
      .getByRole("definition")
      .evaluateAll((facts) => Math.max(...facts.map((fact) => fact.getBoundingClientRect().bottom)));
    const [alertBox, buttonBox] = [await alert.boundingBox(), await button.boundingBox()];
    assert.ok(alertBox && buttonBox, "the alert or the hub's own Back up button isn't shown");
    assert.ok(
      alertBox.y >= factsEnd - ROUNDING_PX,
      `the alert at ${alertBox.y}px isn't below the card's facts, which end at ${factsEnd}px`,
    );
    assert.ok(
      alertBox.y + alertBox.height <= buttonBox.y + ROUNDING_PX,
      `the alert, ending at ${alertBox.y + alertBox.height}px, isn't above the Back up button at ${buttonBox.y}px`,
    );
  },
);

// The card's alert has no role to find it by (see above), so its class does.
Then("the hub's own card shows no alert, and its Back up button no description", async function (this: BrowserWorld) {
  await expect((await hubsCard(this)).locator(".alert")).toHaveCount(0);
  await expect(await backUpButton(this)).toHaveAccessibleDescription("");
});

// Nothing of a start shows above the cards (#1954): every alert in the
// page's main content is in a card. Found by its class, as above.
Then("no alert stands above the cards", async function (this: BrowserWorld) {
  const main = this.page.getByRole("main");
  await expect(main.locator(".alert")).toHaveCount(await cards(this).locator(".alert").count());
});

// A pointer's press, for the Back up menu's journey by pointer (#1953):
// the same rows the keyboard's journey reaches.
When("I press the pointer on the hub's own Back up button", async function (this: BrowserWorld) {
  await pointer(this.page).holdOn(await backUpButton(this));
  await pointer(this.page).letGo();
});

When("I press the pointer on the button {string}", async function (this: BrowserWorld, name: string) {
  await pointer(this.page).holdOn(this.page.getByRole("button", { name: namePattern(name) }));
  await pointer(this.page).letGo();
});

// The page scrolls itself until the hub's own Back up button's foot is the
// window's, as a reader's scrolling to the card's end leaves it (#1956).
// Focus stays where it was.
When("the page scrolls until the hub's own Back up button stands at the window's foot", async function (this: BrowserWorld) {
  const room = await (await backUpButton(this)).evaluate(async (el) => {
    el.scrollIntoView({ block: "end", behavior: "instant" });
    for (let frames = 0; frames < 2; frames += 1) await new Promise(requestAnimationFrame);
    return document.documentElement.clientHeight - el.getBoundingClientRect().bottom;
  });
  assert.ok(Math.abs(room) <= ROUNDING_PX, `the hub's own Back up button ends ${Math.round(room)}px above the window's foot`);
});

// The whole open panel in the window, on both axes, so the reader sees
// every row of it without scrolling (#1956). The panel has no role, so it
// is the one the button's `aria-controls` names, as `menuOf` finds it.
Then("the whole menu of the hub's own Back up button lies inside the window", async function (this: BrowserWorld) {
  const panel = await menuOf(this.page, await backUpName(this));
  await expect(panel).toBeVisible();
  // The panel opens under its button and takes its side a frame later, so
  // its box is read until it settles there.
  const read = () =>
    panel.evaluate((el) => {
      const box = el.getBoundingClientRect();
      const { clientWidth, clientHeight } = document.documentElement;
      return [-box.left, box.right - clientWidth, -box.top, box.bottom - clientHeight];
    });
  await expect
    .poll(async () => (await read()).every((by) => by <= ROUNDING_PX))
    .toBe(true)
    .catch(() => {});
  const past = await read();
  const [left, right, top, bottom] = past.map(Math.round);
  assert.ok(
    past.every((by) => by <= ROUNDING_PX),
    `the menu lies ${left}px past the window's left edge, ${right}px past its right, ${top}px above its top and ${bottom}px below its foot`,
  );
});

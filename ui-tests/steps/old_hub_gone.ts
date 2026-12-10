// Steps of a machine whose person said, at its terminal, that the hub it
// left is gone (features/ui/old_hub_gone.feature; #2078): the hub's list of
// machines, given that statement or a hold after leaving for some of them,
// and what each machine's row on the Machines tab says, with the note under
// it. A machine that left
// another hub can't be staged from the one computer a journey runs on, so
// the hub's own answer is given the statement on its way to the page, as a
// refused second computer is (second_computer_refused.ts), and the hub's
// events stream is relayed, so a step can tell the page the hub kept a new
// statement. Rows are found by role and accessible name.

import { Given, Then, When } from "@cucumber/cucumber";
import type { WebSocketRoute } from "playwright";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";
import { listedMachine } from "./approving_machines.ts";
import { ISOLATION_MARKS } from "./pairing_dialog.ts";

/** What the hub heard a machine's person say, as its list gives it. */
interface Said {
  fingerprint?: string;
  "stated-at": string;
  "hold-until"?: string;
  "shown-for": number;
}

/** A hold after leaving as the hub's list gives it. */
interface Held {
  until: string;
  "held-for": number;
}

/** What the hub lists of each machine's person and each machine's hold
 *  after leaving, by hostname, and the page's events streams, for one
 *  journey. */
interface Hub {
  given: Map<string, Said>;
  held: Map<string, Held>;
  streams: Set<WebSocketRoute>;
  told: number;
}

// One route gives every statement: a second route would answer the page in
// the first one's place.
const hubs = new WeakMap<BrowserWorld, Hub>();

/** How long the hub shows a statement a scenario gives no length to. */
const AN_HOUR = 3_600;

function say(world: BrowserWorld, hostname: string, said: Said): void {
  hub(world).given.set(hostname, said);
}

function hub(world: BrowserWorld): Hub {
  const known = hubs.get(world);
  if (known !== undefined) return known;
  const made: Hub = { given: new Map(), held: new Map(), streams: new Set(), told: 0 };
  const { given, held, streams } = made;
  hubs.set(world, made);
  world.contextRoutes.push(async (context) => {
    await context.routeWebSocket(
      (url) => url.pathname === "/api/v1/events",
      (stream) => {
        const server = stream.connectToServer();
        streams.add(stream);
        stream.onClose((code, reason) => {
          streams.delete(stream);
          void server.close({ code, reason });
        });
      },
    );
    await context.route("**/api/v1/hub/machines", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
        return;
      }
      const answer = await route.fetch();
      const body = (await answer.json()) as {
        machines?: Array<{ hostname: string; "old-hub-gone"?: Said; "held-after-leaving"?: Held }>;
      };
      for (const agent of body.machines ?? []) {
        const statement = given.get(agent.hostname);
        if (statement !== undefined) agent["old-hub-gone"] = statement;
        const hold = held.get(agent.hostname);
        if (hold !== undefined) agent["held-after-leaving"] = hold;
      }
      await route.fulfill({ response: answer, json: body });
    });
  });
  return made;
}

Given(
  "the person at {string} said on {string} that its previous hub {string} is gone, ending a hold until {string}",
  function (this: BrowserWorld, hostname: string, at: string, fingerprint: string, until: string) {
    say(this, hostname, { fingerprint, "stated-at": at, "hold-until": until, "shown-for": AN_HOUR });
  },
);

Given(
  "the person at {string} said on {string} that a hold that couldn't be read is gone, which the hub shows for {int} seconds more",
  function (this: BrowserWorld, hostname: string, at: string, seconds: number) {
    say(this, hostname, { "stated-at": at, "shown-for": seconds });
  },
);

// The hub keeps the hold after leaving the machine told it of, which it
// lists for an hour more.
Given(
  "the hub holds {string} after leaving its previous hub until {string}",
  function (this: BrowserWorld, hostname: string, until: string) {
    hub(this).held.set(hostname, { until, "held-for": AN_HOUR });
  },
);

// The hub lists what each machine's person said as it hears it, and may be
// told nothing yet.
Given("the hub can hear what each machine's person says of its old hub", function (this: BrowserWorld) {
  hub(this);
});

// The hub keeps a new statement and tells the page over each of its events
// streams that the machine's note changed, numbered in an epoch of the
// scenario's own, as `hub_dashboard.ts` tells it of a machine.
When(
  "the hub hears that the person at {string} said on {string} that a hold that couldn't be read is gone",
  async function (this: BrowserWorld, hostname: string, at: string) {
    const known = hub(this);
    known.given.set(hostname, { "stated-at": at, "shown-for": AN_HOUR });
    const machine = (await listedMachine(this, hostname))["machine-id"];
    await expect.poll(() => known.streams.size, { timeout: patienceMs() }).toBeGreaterThan(0);
    known.told += 1;
    const frame = JSON.stringify({ type: "machine-noted", machine, epoch: "scenario", seq: known.told });
    for (const stream of known.streams) stream.send(frame);
  },
);

// The hub's clock passed the statement's end: it lists it no more, and
// tells the page nothing.
When("the hub no longer shows what the person at {string} said", function (this: BrowserWorld, hostname: string) {
  hub(this).given.delete(hostname);
});

Given(
  "the person at {string} said on {string} that a hold that couldn't be read is gone",
  function (this: BrowserWorld, hostname: string, at: string) {
    say(this, hostname, { "stated-at": at, "shown-for": AN_HOUR });
  },
);

/** What the row of the table `table` whose header is the machine
 *  `hostname` says, with the note under it: a row of its own after it, with
 *  no header, where the machine has one. Empty while no such row shows.
 *  Each read takes the rows as they stand and never waits for one, since a
 *  read of the list can take the note away between two reads. */
async function rowText(world: BrowserWorld, table: string, hostname: string): Promise<string> {
  const rows = world.page.getByRole("table", { name: namePattern(table) }).getByRole("row");
  const texts = await rows.allTextContents();
  const headed = new Set(await rows.filter({ has: world.page.getByRole("rowheader") }).allTextContents());
  const machine = new Set(
    await rows.filter({ has: world.page.getByRole("rowheader", { name: namePattern(hostname) }) }).allTextContents(),
  );
  const at = texts.findIndex((text) => machine.has(text));
  if (at < 0) return "";
  const next = texts[at + 1];
  return `${texts[at] ?? ""} ${next !== undefined && !headed.has(next) ? next : ""}`;
}

// The row's text as a reader hears it, its note's with it: without the
// isolation marks around fetched text, and with the narrow and no-break
// spaces browsers put in times folded to plain ones.
Then(
  "the row of {string} in the table {string} reads {string}",
  async function (this: BrowserWorld, hostname: string, table: string, words: string) {
    await expect
      .poll(async () => (await rowText(this, table, hostname)).replace(ISOLATION_MARKS, "").replace(/[\u202f\u00a0]/g, " "))
      .toContain(words);
  },
);

Then(
  "the row of {string} in the table {string} says nothing of an old hub",
  async function (this: BrowserWorld, hostname: string, table: string) {
    await expect.poll(() => rowText(this, table, hostname)).not.toBe("");
    await expect.poll(() => rowText(this, table, hostname)).not.toContain("is gone for good");
  },
);

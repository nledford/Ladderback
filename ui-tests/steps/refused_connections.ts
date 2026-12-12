// Steps of a machine whose connection the hub refused because their builds
// don't read each other's frames (features/ui/refused_connections.feature;
// #2031). The hub keeps the refusal in memory, from a handshake no journey
// can make with an older build, so the hub's own answers are given the
// refusal on their way to the page, as second_computer_refused.ts gives its
// refusals.

import { Given } from "@cucumber/cucumber";

import type { BrowserWorld } from "../support/world.ts";

/** A refused connection, as the hub's answers carry it. */
interface Refused {
  at: string;
  "hub-version": string;
  "machine-version": string;
  older: "machine" | "hub";
}

// The refusals each journey gives, by hostname. One route per answer gives
// them all: a second route would answer the page in the first one's place.
const given = new WeakMap<BrowserWorld, Map<string, Refused>>();

const ANSWERS = ["**/api/v1/hub/dashboard", "**/api/v1/hub/machines", "**/api/v1/hub/machines/*"];

function refuse(world: BrowserWorld, hostname: string, refused: Refused): void {
  const known = given.get(world);
  if (known !== undefined) {
    known.set(hostname, refused);
    return;
  }
  const refusals = new Map([[hostname, refused]]);
  given.set(world, refusals);
  world.contextRoutes.push(async (context) => {
    for (const pattern of ANSWERS) {
      await context.route(pattern, async (route) => {
        if (route.request().method() !== "GET") {
          await route.fallback();
          return;
        }
        const answer = await route.fetch();
        const body = (await answer.json()) as { hostname?: string; machines?: { hostname: string }[] };
        const rows = body.machines ?? (body.hostname === undefined ? [] : [body as { hostname: string }]);
        for (const row of rows) {
          const shown = refusals.get(row.hostname);
          if (shown !== undefined) Object.assign(row, { "refused-connection": shown });
        }
        await route.fulfill({ response: answer, json: body });
      });
    }
  });
}

Given(
  "the hub refused the connection of {string}, which runs {string}, older than the hub's {string}",
  function (this: BrowserWorld, hostname: string, machine: string, hub: string) {
    refuse(this, hostname, { at: new Date().toISOString(), "hub-version": hub, "machine-version": machine, older: "machine" });
  },
);

Given(
  "the hub refused the connection of {string}, which runs {string}, newer than the hub's {string}",
  function (this: BrowserWorld, hostname: string, machine: string, hub: string) {
    refuse(this, hostname, { at: new Date().toISOString(), "hub-version": hub, "machine-version": machine, older: "hub" });
  },
);

// Steps of adding a machine from the hub's page
// (features/ui/adding_a_machine.feature; §16, decision 193): the page the
// browser opens at an address of the scenario's choosing, which the hub
// serves, and where the Machines tab's first action stands. Elements are
// found by role and accessible name, as in every journey.

import assert from "node:assert/strict";
import http from "node:http";
import https from "node:https";

import { Given, Then } from "@cucumber/cucumber";
import type { BrowserContext, Route } from "playwright";

import { expect } from "../support/expect.ts";
import { journey, namePattern } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import type { BrowserWorld } from "../support/world.ts";

/** A request's headers that belong to its own connection, which the hop to
 *  the hub makes anew. */
const HOP_HEADERS: Record<string, true> = {
  host: true,
  connection: true,
  "keep-alive": true,
  "transfer-encoding": true,
  "content-length": true,
};

/** An answer of the hub's, as it came. */
interface Answer {
  status: number;
  headers: Record<string, string>;
  body: Buffer;
}

/** Sends the page's request `route` on to the hub at `hub`, at the same
 *  path: over the hub's built-in TLS for an `https:` hub, whose certificate
 *  isn't checked, and plain for an `http:` one. The hub sees a request from
 *  its own computer that names the page's address in its `Host` and
 *  `Origin`, as a proxy passing them on sends, or a browser the network
 *  takes to the hub straight. */
async function forward(route: Route, hub: URL): Promise<void> {
  const request = route.request();
  const asked = new URL(request.url());
  const target = new URL(`${asked.pathname}${asked.search}`, hub);
  const headers: Record<string, string> = {};
  for (const [name, value] of Object.entries(await request.allHeaders())) {
    if (!name.startsWith(":") && !HOP_HEADERS[name]) headers[name] = value;
  }
  headers.host = asked.host;
  delete headers.referer;
  headers["accept-encoding"] = "identity";
  const body = request.postDataBuffer();
  const { promise, resolve, reject } = Promise.withResolvers<Answer>();
  const options = { method: request.method(), headers, rejectUnauthorized: false };
  const reply = (incoming: http.IncomingMessage): void => {
    const chunks: Buffer[] = [];
    incoming.on("data", (chunk: Buffer) => chunks.push(chunk));
    incoming.on("error", reject);
    incoming.on("end", () => {
      const kept: Record<string, string> = {};
      for (const [name, value] of Object.entries(incoming.headers)) {
        if (value === undefined || HOP_HEADERS[name]) continue;
        kept[name] = Array.isArray(value) ? value.join("\n") : value;
      }
      resolve({ status: incoming.statusCode ?? 502, headers: kept, body: Buffer.concat(chunks) });
    });
  };
  const outgoing = target.protocol === "https:" ? https.request(target, options, reply) : http.request(target, options, reply);
  outgoing.on("error", reject);
  if (body) outgoing.write(body);
  outgoing.end();
  try {
    await route.fulfill(await promise);
  } catch (error) {
    // The page's request fails at once, rather than waiting out the step.
    console.error(`the hub didn't answer ${request.method()} ${target.href}: ${String(error)}`);
    await route.abort("failed");
  }
}

/** Opens the hub at `page` for `world`, as a person whose network names the
 *  hub so, or a proxy at that address does: each request of the page goes
 *  on to the scenario's hub, over its built-in TLS for an https address,
 *  and the events stream opens and stays quiet. The address's host never
 *  reaches a resolver. */
function reach(world: BrowserWorld, page: URL): void {
  assert.ok(world.baseUrl, "no Given started a hub of the scenario's own");
  const own = new URL(world.baseUrl);
  const hub = new URL(`${page.protocol}//${own.host}`);
  world.baseUrl = page.origin;
  world.contextRoutes.push(async (context: BrowserContext) => {
    await context.route(
      (url) => url.origin === page.origin,
      (route) => forward(route, hub),
    );
    await context.routeWebSocket(
      (url) => url.host === page.host,
      () => {},
    );
  });
}

Given("the browser reaches the hub at {string}", function (this: BrowserWorld, address: string) {
  reach(this, new URL(address));
});

// The hub's own address: a name its certificate carries, at the port its
// built-in TLS listens on, which the system chose.
Given("the browser reaches the hub at its own port under the name {string}", function (this: BrowserWorld, name: string) {
  assert.ok(this.baseUrl, "no Given started a hub of the scenario's own");
  reach(this, new URL(`https://${name}:${new URL(this.baseUrl).port}`));
});

// The panel is found by its role and the name its tab gives it
// (`aria-labelledby`); its first button is the first a keyboard reaches in it.
Then("the first button of the tab panel {string} is {string}", async function (this: BrowserWorld, tab: string, name: string) {
  const first = journey(this.page)
    .byRole("tabpanel", { name: namePattern(tab) })
    .getByRole("button")
    .first();
  await first.waitFor({ state: "visible", timeout: patienceMs() });
  await expect(first).toHaveAccessibleName(namePattern(name));
});

// Asked once the page has drawn what it waits for, such as focus on the
// control before: a field that was never drawn is not one on its way.
Then("the page offers no textbox {string}", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("textbox", { name: namePattern(name) })).toHaveCount(0);
});

// Asked once the page has drawn what it waits for, such as the cards: a link
// that was never drawn is not one on its way.
Then("the page offers no link {string}", async function (this: BrowserWorld, name: string) {
  await expect(this.page.getByRole("link", { name: namePattern(name) })).toHaveCount(0);
});

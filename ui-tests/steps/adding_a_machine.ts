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
 *  names only the hub's own computer, so it isn't checked, and plain for an
 *  `http:` one. The hub sees a request from its own computer. */
async function forward(route: Route, hub: URL): Promise<void> {
  const request = route.request();
  const asked = new URL(request.url());
  const target = new URL(`${asked.pathname}${asked.search}`, hub);
  const headers: Record<string, string> = {};
  for (const [name, value] of Object.entries(await request.allHeaders())) {
    if (!name.startsWith(":") && !HOP_HEADERS[name]) headers[name] = value;
  }
  // The hub admits a request that names its own origin, as one the page at
  // its own address sends.
  if (headers.origin) headers.origin = hub.origin;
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

// The browser opens the hub at `address`, as a person whose network names the
// hub so: each request of the page goes on to the scenario's hub, over its
// built-in TLS for an https address, and the events stream opens and stays
// quiet. The address's host never reaches a resolver.
Given("the browser reaches the hub at {string}", function (this: BrowserWorld, address: string) {
  assert.ok(this.baseUrl, "no Given started a hub of the scenario's own");
  const own = new URL(this.baseUrl);
  const page = new URL(address);
  const hub = new URL(`${page.protocol}//${own.host}`);
  this.baseUrl = page.origin;
  this.contextRoutes.push(async (context: BrowserContext) => {
    await context.route(
      (url) => url.origin === page.origin,
      (route) => forward(route, hub),
    );
    await context.routeWebSocket(
      (url) => url.host === page.host,
      () => {},
    );
  });
});

// The panel is the element its tab's `aria-controls` names, the relation a
// screen reader follows from the tab to it; its first button is the first a
// keyboard reaches in it.
Then("the first button of the tab panel {string} is {string}", async function (this: BrowserWorld, tab: string, name: string) {
  const id = await journey(this.page)
    .byRole("tab", { name: namePattern(tab) })
    .getAttribute("aria-controls");
  assert.ok(id, `the tab "${tab}" names no panel it controls`);
  const first = this.page.locator(`[id="${id}"]`).getByRole("button").first();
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

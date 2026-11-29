// Steps of the API token journeys in Settings (features/security/api_tokens.feature):
// the admin signed in and tokens created before the page opens, through the
// browser context's own requests, which share its cookies; the secret the
// dialog shows once, and where it must not stay. Elements are found by role
// and accessible name, as in every journey.

import assert from "node:assert/strict";

import { Given, Then, When } from "@cucumber/cucumber";
import type { BrowserContext, Locator, Page, Request } from "playwright";

import { expect } from "../support/expect.ts";
import { namePattern, pressUntilFocused } from "../support/keyboard.ts";
import { untilSettled } from "../support/patience.ts";
import { type BrowserWorld, type Engine, engine } from "../support/world.ts";

// How long the page may still hold the token once the dialog is left: a
// check that it doesn't stay, so a window of its own rather than the step's
// limit (#1104).
const TOKEN_GONE_MS = 10_000;

/** The secret of each token a Given created, by its label, per scenario. */
const secrets = new WeakMap<BrowserWorld, Map<string, string>>();

/** The token the dialog showed, per scenario. */
const shown = new WeakMap<BrowserWorld, string>();

/** The text field `name` of a JSON answer, when it has one. */
function textField(answer: unknown, name: string): string | undefined {
  if (typeof answer !== "object" || answer === null || !(name in answer)) return undefined;
  const value: unknown = Reflect.get(answer, name);
  return typeof value === "string" ? value : undefined;
}

/** Where the scenario's own daemon listens: these steps need one with
 *  sign-in on, which only a scenario's own daemon has. */
export function ownBase(world: BrowserWorld): string {
  assert.ok(world.baseUrl, "no Given started a daemon of the scenario's own with sign-in on");
  return world.baseUrl;
}

/** The headers a changed request of the page carries: its own origin, which
 *  the request checks admit, and the session's CSRF token. */
export async function changeHeaders(context: BrowserContext, base: string): Promise<Record<string, string>> {
  const session = await context.request.get(`${base}/api/v1/session`);
  assert.equal(session.status(), 200, "the session could not be read");
  const token = textField(await session.json(), "csrf-token");
  assert.ok(token, "the session has no CSRF token: the admin is not signed in");
  return { Origin: base, "X-CSRF-Token": token };
}

/** The permissions on the wire `named` gives: `name: level` pairs, as
 *  "backups: read, daemon-log: read"; every other permission is `none`. */
function permissionsOf(named: string): Record<string, string> {
  const permissions: Record<string, string> = {};
  for (const pair of named.split(",").map((part) => part.trim())) {
    const [permission, level] = pair.split(":").map((part) => part.trim());
    assert.ok(permission && level, `a permission as "name: level": ${pair}`);
    permissions[permission] = level;
  }
  return permissions;
}

/** Creates a token through the token route with `permissions`, as Settings
 *  does, and keeps its secret by its label. */
async function createToken(
  world: BrowserWorld,
  context: BrowserContext,
  label: string,
  permissions: Record<string, string>,
): Promise<void> {
  const base = ownBase(world);
  const answer = await context.request.post(`${base}/api/v1/tokens`, {
    data: { label, permissions },
    headers: await changeHeaders(context, base),
  });
  assert.equal(answer.status(), 201, `the token ${label} was not created: ${await answer.text()}`);
  const secret = textField(await answer.json(), "secret");
  assert.ok(secret, `the answer that created the token ${label} holds no secret`);
  const kept = secrets.get(world) ?? new Map<string, string>();
  kept.set(label, secret);
  secrets.set(world, kept);
}

Given("the admin is signed in with {string}", function (this: BrowserWorld, password: string) {
  const base = ownBase(this);
  this.contextRoutes.push(async (context) => {
    const answer = await context.request.post(`${base}/api/v1/session`, {
      data: { password },
      headers: { Origin: base },
    });
    assert.equal(answer.status(), 200, `the sign-in was refused: ${await answer.text()}`);
  });
});

Given(
  "the admin has created the API token {string} with the permissions {string}",
  function (this: BrowserWorld, label: string, named: string) {
    const permissions = permissionsOf(named);
    this.contextRoutes.push(async (context) => createToken(this, context, label, permissions));
  },
);

Given("the admin has created {int} API tokens", function (this: BrowserWorld, count: number) {
  this.contextRoutes.push(async (context) => {
    for (let n = 1; n <= count; n += 1) await createToken(this, context, `token-${n}`, { backups: "read" });
  });
});

/** The page's next creation of a token the daemon holds, per scenario: the
 *  request once the page has sent it, and the step's way to let the daemon
 *  answer it. */
const heldCreations = new WeakMap<BrowserWorld, { request: Promise<Request>; answer: () => void }>();

// The daemon holds the page's next creation of a token until a step lets it
// answer, so the reader leaves its tab while it waits, however long the walk
// away takes. A fixed wait raced the walk, which a busy runner lost (#1811).
Given("the daemon holds its answer to the page's next creation of an API token", function (this: BrowserWorld) {
  const request = Promise.withResolvers<Request>();
  const answered = Promise.withResolvers<void>();
  heldCreations.set(this, { request: request.promise, answer: answered.resolve });
  let holding = false;
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/tokens",
      async (route) => {
        if (route.request().method() === "POST" && !holding) {
          holding = true;
          request.resolve(route.request());
          await answered.promise;
        }
        await route.continue();
      },
    );
  });
});

When("the daemon answers the creation it held", async function (this: BrowserWorld) {
  const held = heldCreations.get(this);
  assert.ok(held, "no Given held the page's next creation of an API token");
  await untilSettled(held.request, "the page sent no creation of an API token for the daemon to hold");
  held.answer();
});

// A program presents the token as a program does, with no cookie, so the
// daemon records its use.
Given("a program has used the API token {string}", function (this: BrowserWorld, label: string) {
  const base = ownBase(this);
  this.contextRoutes.push(async () => {
    const secret = secrets.get(this)?.get(label);
    assert.ok(secret, `no Given created the API token ${label}`);
    const answer = await fetch(`${base}/api/v1/operations`, { headers: { Authorization: `Bearer ${secret}` } });
    assert.equal(answer.status, 200, `the API token ${label} was refused: ${await answer.text()}`);
  });
});

// The daemon answers the list of tokens as it does when it can't read them
// (503 api-tokens-unavailable), whichever daemon serves the page.
Given("the daemon can't read its API tokens", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route("**/api/v1/tokens", (route) =>
      route.fulfill({
        status: 503,
        contentType: "application/json",
        body: JSON.stringify({ code: "api-tokens-unavailable" }),
      }),
    );
  });
});

// Each engine names what the page needs differently, and refuses a name it
// doesn't know: Chromium both permissions; WebKit only reading, since it lets
// a click write; Firefox neither, since Playwright's Firefox lets a page use
// the clipboard without asking.
export const clipboardPermissions: Record<Engine, string[]> = {
  chromium: ["clipboard-read", "clipboard-write"],
  webkit: ["clipboard-read"],
  firefox: [],
};

Given("the page may use the clipboard", function (this: BrowserWorld) {
  this.contextOptions = { ...this.contextOptions, permissions: clipboardPermissions[engine] };
});

// A browser that won't let the page write to the clipboard, as one does whose
// reader said no: each write is refused. Firefox and WebKit let a pressed
// button write without asking, so the refusal is the page's clipboard's own.
Given("the browser refuses the page the clipboard", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.addInitScript(() => {
      Clipboard.prototype.writeText = () => Promise.reject(new DOMException("Write permission denied.", "NotAllowedError"));
    });
  });
});

Then("the dialog {string} shows a token that starts with {string}", async function (this: BrowserWorld, name: string, prefix: string) {
  const field = this.page.getByRole("dialog", { name: namePattern(name) }).getByRole("textbox");
  await expect(field).toHaveValue(new RegExp(`^${prefix}`));
  shown.set(this, await field.inputValue());
});

Then("the clipboard holds the token the dialog showed", async function (this: BrowserWorld) {
  const token = shown.get(this);
  assert.ok(token, "no step read the token the dialog showed");
  await expect.poll(() => this.page.evaluate(() => navigator.clipboard.readText())).toBe(token);
});

// I4, and the secret is shown once: once the dialog is left, no text, no
// attribute and no field of the page holds it.
Then("nothing on the page holds the token the dialog showed", async function (this: BrowserWorld) {
  const token = shown.get(this);
  assert.ok(token, "no step read the token the dialog showed");
  await expect
    .poll(
      () =>
        this.page.evaluate(
          (secret) =>
            [
              document.documentElement.outerHTML,
              ...Array.from(document.querySelectorAll("input, textarea"), (field) =>
                field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement ? field.value : "",
              ),
            ].some((text) => text.includes(secret)),
          token,
        ),
      { timeout: TOKEN_GONE_MS, message: "the page still holds the token the dialog showed" },
    )
    .toBe(false);
});

// The daemon answers the page's read of what AI agents may do without a
// token as it does when it can't read the configuration file (503
// config-unavailable).
Given("the daemon can't read what AI agents may do without a token", function (this: BrowserWorld) {
  this.contextRoutes.push(async (context) => {
    await context.route(
      (url) => url.pathname === "/api/v1/settings/without-token",
      async (route) => {
        if (route.request().method() !== "GET") return route.continue();
        await route.fulfill({
          status: 503,
          contentType: "application/json",
          body: JSON.stringify({
            code: "config-unavailable",
            args: { file: { type: "text", value: "/home/demo/.config/ladderback/config.toml" } },
          }),
        });
      },
    );
  });
});

// The daemon passes the page's first save of what AI agents may do on, and
// answers each one after it as it does a try during a sign-in wait (429
// sign-in-wait), whatever the password: a refusal that says nothing about
// what was typed, made certain rather than raced against the real wait.
Given(
  "the daemon refuses each save of what AI agents may do after the first with a sign-in wait of {int} seconds",
  function (this: BrowserWorld, seconds: number) {
    let saves = 0;
    this.contextRoutes.push(async (context) => {
      await context.route(
        (url) => url.pathname === "/api/v1/settings/without-token",
        async (route) => {
          if (route.request().method() !== "PUT") return route.continue();
          saves += 1;
          if (saves === 1) return route.continue();
          await route.fulfill({
            status: 429,
            contentType: "application/json",
            body: JSON.stringify({ code: "sign-in-wait", args: { seconds: { type: "count", value: seconds } } }),
          });
        },
      );
    });
  },
);

// A permission's group of choices (decision 127), in the open dialog when
// there is one: the token form behind a token's dialog has groups of the
// same names.
async function permissionGroup(page: Page, name: string): Promise<Locator> {
  const dialog = page.getByRole("dialog");
  const scope = (await dialog.count()) === 1 ? dialog : page.locator("main");
  return scope.getByRole("radiogroup", { name, exact: true });
}

When("I press Tab until focus is in the group {string}", async function (this: BrowserWorld, name: string) {
  const group = await permissionGroup(this.page, name);
  await pressUntilFocused(this.page, "Tab", group.getByRole("radio"), `a radio of the group "${name}"`, {
    reached: () => group.evaluate((el) => el.contains(document.activeElement)),
  });
});

// Every permission's group has a "No access" choice, and several a "Read":
// the group names the one meant. WebKit's arrow keys stop at a group's first
// and last radio rather than wrapping, so a walk to a choice before the focused
// one presses the up arrow.
async function pressToChoice(page: Page, key: "ArrowDown" | "ArrowUp", choice: string, name: string): Promise<void> {
  const group = await permissionGroup(page, name);
  const radio = group.getByRole("radio", { name: namePattern(choice) });
  await pressUntilFocused(page, key, radio, `the choice "${choice}" of the group "${name}"`);
}

When(
  "I press the down arrow until focus is on the choice {string} of the group {string}",
  async function (this: BrowserWorld, choice: string, name: string) {
    await pressToChoice(this.page, "ArrowDown", choice, name);
  },
);

When(
  "I press the up arrow until focus is on the choice {string} of the group {string}",
  async function (this: BrowserWorld, choice: string, name: string) {
    await pressToChoice(this.page, "ArrowUp", choice, name);
  },
);

Then("the group {string} has {string} chosen", async function (this: BrowserWorld, name: string, choice: string) {
  const group = await permissionGroup(this.page, name);
  await expect(group.getByRole("radio", { name: namePattern(choice) })).toBeChecked();
});

Then("the group {string} is described as saying {string}", async function (this: BrowserWorld, name: string, text: string) {
  const group = await permissionGroup(this.page, name);
  await expect(group).toHaveAccessibleDescription(new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
});

Then("focus is on the choice {string} of the group {string}", async function (this: BrowserWorld, choice: string, name: string) {
  const group = await permissionGroup(this.page, name);
  await expect(group.getByRole("radio", { name: namePattern(choice) })).toBeFocused();
});

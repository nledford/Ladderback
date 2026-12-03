// Steps of an operation's page (features/ui/operation_page.feature, decision
// 204): a finished backup whose run wrote the lines a Given lists, the lines
// its run let go of, and how many lines a page of its log holds. Elements are
// found by role and accessible name, as in every journey.

import { Given, Then, When } from "@cucumber/cucumber";
import type { DataTable } from "@cucumber/cucumber";

import { expect } from "../support/expect.ts";
import { namePattern } from "../support/keyboard.ts";
import { ScriptedDaemon } from "../support/scripted-daemon.ts";
import type { RunLogLine } from "../support/scripted-daemon.ts";
import type { BrowserWorld } from "../support/world.ts";

/** The scripted daemon a Given before this one set, or a new one. */
function daemonOf(world: BrowserWorld): ScriptedDaemon {
  world.scriptedDaemon ??= new ScriptedDaemon();
  return world.scriptedDaemon;
}

// A finished backup of `plan` whose run wrote these lines, which the Given
// lists oldest first, as a log file reads.
Given(
  "the daemon reports a finished backup of {string} whose run wrote:",
  function (this: BrowserWorld, plan: string, lines: DataTable) {
    const daemon = daemonOf(this);
    daemon.addBackup(plan, "succeeded", {
      queuedAt: "2026-11-09T10:00:00Z",
      startedAt: "2026-11-09T10:00:01Z",
      finishedAt: "2026-11-09T10:05:00Z",
    });
    daemon.logRun(plan, lines.hashes() as unknown as RunLogLine[]);
  },
);

// The run of `plan` let go of its oldest lines, past the 5,000 a run keeps.
Given("the run of {string} let go of its {int} oldest lines", function (this: BrowserWorld, plan: string, count: number) {
  daemonOf(this).letGoOfRunLines(plan, count);
});

// Every line of the run of `plan` is gone: 30 days after it ended, or past
// the 50 MB of all runs' logs.
Given("every line of the run of {string} is gone", function (this: BrowserWorld, plan: string) {
  const daemon = daemonOf(this);
  daemon.logRun(plan, []);
  daemon.letGoOfRunLines(plan, 4200);
});

Given("the daemon answers a run's log {int} lines a page", function (this: BrowserWorld, lines: number) {
  daemonOf(this).pageRunLogs(lines);
});

// The run of `plan` lost lines while the log was too busy to keep them:
// counted, never numbered, and not its oldest.
Given("the run of {string} lost {int} more lines while the log was busy", function (this: BrowserWorld, plan: string, count: number) {
  daemonOf(this).loseRunLines(plan, count);
});

Given("the daemon can't read the runs' logs", function (this: BrowserWorld) {
  daemonOf(this).refuseRunLogs();
});

When("the daemon can't read the run's log for its next read of it", function (this: BrowserWorld) {
  daemonOf(this).refuseTheNextRunLogRead();
});

// The page's first read of the operation, or of its run's log, reaches no
// daemon; the reads after it are answered.
Given("the daemon gives no answer to the page's first read of the operation", function (this: BrowserWorld) {
  daemonOf(this).leaveUnansweredOnce("operation");
});

Given("the daemon gives no answer to the page's first read of the run's log", function (this: BrowserWorld) {
  daemonOf(this).leaveUnansweredOnce("log");
});

// The page's next read of the operation, or of its run's log, is held back
// until a step answers it, or leaves it with no answer; the reads after it
// are answered.
Given("the daemon holds back its answer to the page's next read of the operation", function (this: BrowserWorld) {
  daemonOf(this).holdTheNextReadOf("operation");
});

Given("the daemon holds back its answer to the page's next read of the run's log", function (this: BrowserWorld) {
  daemonOf(this).holdTheNextReadOf("log");
});

When("the page waits for its read of the operation the daemon holds back", async function (this: BrowserWorld) {
  await daemonOf(this).untilTheReadOfIsHeld("operation");
});

When("the page waits for its read of the run's log the daemon holds back", async function (this: BrowserWorld) {
  await daemonOf(this).untilTheReadOfIsHeld("log");
});

When("the daemon gives no answer to the read of the operation it held back", async function (this: BrowserWorld) {
  await daemonOf(this).leaveTheHeldReadOfUnanswered("operation");
});

When("the daemon gives no answer to the read of the run's log it held back", async function (this: BrowserWorld) {
  await daemonOf(this).leaveTheHeldReadOfUnanswered("log");
});

When("the daemon answers the read of the run's log it held back", async function (this: BrowserWorld) {
  await daemonOf(this).answerTheHeldReadOf("log");
});

// The page has acted on its events stream's opening, so a read that fails
// after this step failed after the opening.
When("the page has seen its events stream open", async function (this: BrowserWorld) {
  await daemonOf(this).untilTheOpeningIsSeen();
});

// The title names the operation as data, isolated from the words around it,
// so the marks that isolate it are read past.
Then("the page is titled after the operation: {string}", async function (this: BrowserWorld, title: string) {
  await expect(this.page).toHaveTitle(namePattern(title));
});

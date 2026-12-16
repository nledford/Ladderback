// A daemon the journey plays itself (#124): what the operations page reads of
// it, which is its history, its plans and its events stream, said as the steps
// say, and, when a step asks, its answers to a start and to a cancel and the
// warnings it adds to a row of the repositories list.
//
// A real backup reports progress when it happens to. A journey that must hold
// the reader's focus on a control while the row beside it updates cannot wait
// on one: the update would arrive at a moment nobody chose, and whether it fell
// inside what the journey watches would be luck. Here an update reaches the
// page when a step sends it, and only then.
//
// Only the daemon's answers are played. The page is the real one, served by the
// real daemon, and a request this does not answer, such as a start or a
// cancel unless a step asked, goes on to that daemon.

import type { BrowserContext, Route, WebSocketRoute } from "playwright";

import { Signal } from "./patience.ts";

/** An operation as the daemon's wire has it, in the history the page reads. */
interface Operation {
  id: string;
  plan: string;
  kind: "backup" | "check" | "restore";
  status: string;
  "queued-at": string;
  "started-at": string | null;
  "finished-at": string | null;
  "warning-codes": string[];
  "failure-code": string | null;
  failure?: { code: string; args?: Record<string, unknown>; detail?: string };
  result: Record<string, unknown> | null;
  repository?: string;
  entry?: string;
  "restored-to"?: { type: "in-place" } | { type: "folder"; path: string };
}

/** What a progress bar counts, as the wire names it (decision 83). */
export type ProgressUnit = "count" | "bytes";

/** A warning as the daemon's wire has it: a code and its arguments. */
export interface Warning {
  code: string;
  args?: Record<string, { type: string; value: unknown }>;
}

/** A line of a run's log as the daemon's wire has it (decision 204). */
export interface RunLogLine {
  at: string;
  level: string;
  source: string;
  message: string;
}

/** What a run's log holds: its lines kept, oldest first, numbered from
 *  `letGo + 1`; how many older lines it let go; and how many more it lost
 *  while the log was busy, which were never numbered. */
interface RunLog {
  lines: RunLogLine[];
  letGo: number;
  lost: number;
}

/** A read of an operation's page: of the operation, or of its run's log. */
export type OperationRead = "operation" | "log";

/** A code of the API's error set that refuses a reading of the history:
 *  a store the daemon can't read, or a history it can't (#117). */
export type HistoryRefusal = "store-unavailable" | "operation-log-unavailable";

/** A read of an operation's page held back: what answers it, as the daemon
 *  is then, and what leaves it with no answer. */
interface HeldRead {
  answer: () => Promise<void>;
  leave: () => Promise<void>;
}

export class ScriptedDaemon {
  /** Each run's log, by its operation's ID (`logRun`), and how many lines a
   *  page of it holds. */
  #runLogs = new Map<string, RunLog>();
  #runLogPage = 100;
  /** Whether each read of a run's log is refused (503), and whether the
   *  next one is, once. */
  #runLogsRefused = false;
  #runLogRefusedOnce = false;
  /** The reads of an operation's page whose next request gets no answer,
   *  once. */
  #unansweredOnce = new Set<OperationRead>();
  /** The reads of an operation's page whose next request is held back,
   *  once, and those held. */
  #heldOnce = new Set<OperationRead>();
  #heldReads = new Map<OperationRead, HeldRead>();
  /** The history the page reads: the operations as the daemon's wire has
   *  them, newest first. */
  #operations: Operation[] = [];
  #operationNumber = 0;
  /** The events stream the page last opened, once it has one open; none
   *  between a drop, or the page's own close, and the page's next one. */
  #stream: WebSocketRoute | null = null;
  /** Whether the next reading of the history is held back. */
  #holdNext = false;
  /** The answer to the reading held back, as the history was when the page
   *  asked: what the daemon had then. */
  #held: (() => Promise<void>) | null = null;
  /** The readings of the history the page asked for, with its events stream
   *  open, while one was held back. */
  #readsBesideTheHeld = 0;
  /** Whether the next events stream the page asks for is held back. */
  #holdTheOpening = false;
  /** Ends the hold on the events stream held back, once the page has asked
   *  for one: opens it, or, given `false`, closes it unopened. */
  #settleTheHeld: ((opens: boolean) => void) | null = null;
  /** The readings of the history the page asked for, and was answered,
   *  since its events stream last opened. */
  #readsSinceTheOpening = 0;
  /** The page's readings of its session since its events stream last
   *  opened: it reads it after each opening (`ws::refresh_told`), once it
   *  has acted on the opening. */
  #sessionReadsSinceTheOpening = 0;
  /** The events streams the page has open, as this daemon sees them. */
  #open = new Set<WebSocketRoute>();
  /** How many events streams the page has opened, and how many times it has
   *  read the history: what a page that is gone must stop adding to. */
  #streamsOpened = 0;
  #historyReads = 0;
  /** Whether this daemon answers the page's starts itself (`answerStarts`). */
  #answersStarts = false;
  /** The starts of each plan the page asked this daemon for, and those it
   *  queued, by the plan. */
  #startsAsked = new Map<string, number>();
  #startsQueued = new Map<string, number>();
  /** Whether this daemon refuses every start as if a run of its plan waited,
   *  as the daemon does while the runs it held from before take their places
   *  (`refuseStartsAsWaiting`; decision 75, point 4). */
  #resuming = false;
  /** Whether this daemon accepts the page's cancels itself
   *  (`acceptCancels`), and the operations whose cancel it has accepted. */
  #acceptsCancels = false;
  #cancelsAccepted = new Set<string>();
  /** For each reading of the history the page asked for, in order, whether
   *  it marked the request as sent on its own. */
  #backgroundMarks: boolean[] = [];
  /** The warnings this daemon adds to rows of the repositories list, by the
   *  repository's alias (`warnOfRepository`). */
  #repositoryWarnings = new Map<string, Warning[]>();
  /** Whether the real daemon has ended every session (`endSessions`):
   *  the history is then that daemon's to answer, which refuses it, until
   *  the page signs in again; and how many readings it refused so. */
  #sessionsEnded = false;
  #readsRefused = 0;
  /** What this daemon does with each reading of the history from now on:
   *  answers it; refuses it with `#refusal`, as a daemon that can't read its
   *  store or its history does (`refuseReads`); gives it no answer, as one
   *  that has gone (`goAway`); or takes it and never answers, as one that
   *  hangs (`fallSilent`). */
  #reads: "answered" | "refused" | "unanswered" | "silent" = "answered";
  #refusal: HistoryRefusal = "store-unavailable";
  /** Whether the daemon serves a different UI artifact on the next check. */
  #updatedUi = false;
  /** Tells the steps waiting on what the page did of each thing it does. */
  #changed = new Signal();
  /** The daemon start this daemon numbers its events in, and the number of
   *  the last one it told: what a page that resumes its stream gives back. */
  #epoch = "scripted1";
  #starts = 1;
  #seq = 0;
  /** Every event told since the daemon last started, numbered, oldest
   *  first: what it replays to a stream that resumes after one of them. */
  #told: Array<Record<string, unknown>> = [];

  #nextOperationId(): string {
    this.#operationNumber += 1;
    return `018f0000-0000-7000-8000-${String(this.#operationNumber).padStart(12, "0")}`;
  }

  /** Adds a backup of `plan` to the history, newer than every one before it.
   *  Its instants are RFC 3339, UTC; the one that has not happened yet is
   *  left out. A failed one carries its failure as the daemon's wire has it:
   *  a code and its arguments; a succeeded one may carry its result, and one
   *  that succeeded with warnings the code of each kind it kept. */
  addBackup(
    plan: string,
    status: string,
    {
      queuedAt,
      startedAt = null,
      finishedAt = null,
      failure,
      result = null,
      warningCodes = [],
    }: {
      queuedAt: string;
      startedAt?: string | null;
      finishedAt?: string | null;
      failure?: { code: string; args?: Record<string, { type: string; value: unknown }> };
      result?: Record<string, unknown> | null;
      warningCodes?: string[];
    },
  ): void {
    this.#operations.unshift({
      id: this.#nextOperationId(),
      plan,
      kind: "backup",
      status,
      "queued-at": queuedAt,
      "started-at": startedAt,
      "finished-at": finishedAt,
      "warning-codes": warningCodes,
      "failure-code": failure?.code ?? null,
      ...(failure === undefined ? {} : { failure }),
      result,
    });
  }

  /** Adds a check of `repository` to the history, queued or already running. */
  addCheck(repository: string, queuedAt: string, startedAt: string | null = null): void {
    this.#operations.unshift({
      id: this.#nextOperationId(),
      plan: "",
      kind: "check",
      status: startedAt === null ? "queued" : "running",
      "queued-at": queuedAt,
      "started-at": startedAt,
      "finished-at": null,
      "warning-codes": [],
      "failure-code": null,
      result: null,
      repository,
    });
  }

  /** The newest backup of `plan` in the history. */
  #backupOf(plan: string): Operation {
    const found = this.#operations.find((operation) => operation.kind === "backup" && operation.plan === plan);
    if (found === undefined) throw new Error(`the scripted daemon has no backup of ${plan}`);
    return found;
  }

  /** The newest check of `repository` in the history. */
  #checkOf(repository: string): Operation {
    const found = this.#operations.find((operation) => operation.kind === "check" && operation.repository === repository);
    if (found === undefined) throw new Error(`the scripted daemon has no check of ${repository}`);
    return found;
  }

  /** Adds a restore of `entry` from the repository `repository` (its alias
   *  on this agent) to the history, running since `startedAt`, writing into
   *  the new folder `folder`, or in place when `folder` is null (#813). */
  addRunningRestore(entry: string, repository: string, folder: string | null, startedAt: string): void {
    this.#operations.unshift({
      id: this.#nextOperationId(),
      plan: "",
      kind: "restore",
      status: "running",
      "queued-at": startedAt,
      "started-at": startedAt,
      "finished-at": null,
      "warning-codes": [],
      "failure-code": null,
      result: null,
      repository,
      entry,
      "restored-to": folder === null ? { type: "in-place" } : { type: "folder", path: folder },
    });
  }

  /** The newest restore of `entry` in the history. */
  #restoreOf(entry: string): Operation {
    const found = this.#operations.find((operation) => operation.kind === "restore" && operation.entry === entry);
    if (found === undefined) throw new Error(`the scripted daemon has no restore of ${entry}`);
    return found;
  }

  /** The restore of `entry` reports `current` of `total` files restored. */
  async restoreProgresses(entry: string, current: number, total: number): Promise<void> {
    await this.#tell({ type: "operation-progress", operation: this.#restoreOf(entry).id, unit: "count", current, total });
  }

  /** The restore of `entry` succeeds, its log ending before the page is
   *  told, as with `succeeds`. */
  async restoreSucceeds(entry: string, finishedAt: string): Promise<void> {
    const restore = this.#restoreOf(entry);
    restore.status = "succeeded";
    restore["finished-at"] = finishedAt;
    restore.result = { type: "restore", files: 10, bytes: 4096, "duration-ms": 1000 };
    await this.#tell({ type: "operation-succeeded", operation: restore.id, finished_at: finishedAt });
  }

  /** The restore of `entry` fails, the engine's own failure, its log ending
   *  before the page is told, as with `fails`. */
  async restoreFails(entry: string, finishedAt: string): Promise<void> {
    const restore = this.#restoreOf(entry);
    restore.status = "failed";
    restore["finished-at"] = finishedAt;
    restore["failure-code"] = "operation-failed";
    restore.failure = { code: "operation-failed" };
    await this.#tell({
      type: "operation-failed",
      operation: restore.id,
      code: "operation-failed",
      args: [],
      finished_at: finishedAt,
    });
  }

  /** Adds `warning` to the row of `alias` in the repositories list, as the
   *  daemon gives one when it notes something of that repository; the rest
   *  of the list is the real daemon's answer, and a warning it already
   *  gives is not given twice. */
  warnOfRepository(alias: string, warning: Warning): void {
    this.#repositoryWarnings.set(alias, [...(this.#repositoryWarnings.get(alias) ?? []), warning]);
  }

  /** The ID of the newest operation of `plan` in the history. */
  operationOf(plan: string): string {
    return this.#backupOf(plan).id;
  }

  /** Keeps `lines`, oldest first, as the log of the newest run of `plan`,
   *  `letGo` older lines let go before them. */
  logRun(plan: string, lines: RunLogLine[], letGo = 0): void {
    this.#runLogs.set(this.#backupOf(plan).id, { lines, letGo, lost: 0 });
  }

  /** The run log of the newest run of `plan`, empty until `logRun`. */
  #runLogOf(plan: string): RunLog {
    return this.#runLogs.get(this.#backupOf(plan).id) ?? { lines: [], letGo: 0, lost: 0 };
  }

  /** Says the newest run of `plan` let go of its `count` oldest lines,
   *  before the lines its log keeps. */
  letGoOfRunLines(plan: string, count: number): void {
    this.#runLogs.set(this.#backupOf(plan).id, { ...this.#runLogOf(plan), letGo: count });
  }

  /** Says the newest run of `plan` lost `count` more lines while the log was
   *  busy: they are counted, never numbered. */
  loseRunLines(plan: string, count: number): void {
    this.#runLogs.set(this.#backupOf(plan).id, { ...this.#runLogOf(plan), lost: count });
  }

  /** Answers a run's log `lines` lines a page. */
  pageRunLogs(lines: number): void {
    this.#runLogPage = lines;
  }

  /** The daemon can't read its runs' logs: it refuses each read of one from
   *  now on, as the route does (503 `unknown`). */
  refuseRunLogs(): void {
    this.#runLogsRefused = true;
  }

  /** The daemon can't read its runs' logs for the next read of one: it
   *  refuses it, as `refuseRunLogs` does, and answers the ones after it. */
  refuseTheNextRunLogRead(): void {
    this.#runLogRefusedOnce = true;
  }

  /** The next request of `read` gets no answer, as if the daemon were gone;
   *  the ones after it are answered. */
  leaveUnansweredOnce(read: OperationRead): void {
    this.#unansweredOnce.add(read);
  }

  /** Holds back the next request of `read`, until `answerTheHeldReadOf` or
   *  `leaveTheHeldReadOfUnanswered`; the ones after it are answered. */
  holdTheNextReadOf(read: OperationRead): void {
    this.#heldOnce.add(read);
  }

  /** Holds `route`, a request of `read`, with what answers it. */
  #hold(read: OperationRead, route: Route, answer: () => Promise<void>): void {
    this.#heldReads.set(read, { answer, leave: () => route.abort("connectionrefused") });
    this.#changed.notify();
  }

  /** Waits until the page has sent the request of `read` held back. */
  async untilTheReadOfIsHeld(read: OperationRead): Promise<void> {
    await this.#changed.until(
      () => this.#heldReads.has(read),
      () => `the page never sent the read of its ${read} held back`,
    );
  }

  /** The request of `read` held back, once the page has sent it. */
  async #heldReadOf(read: OperationRead): Promise<HeldRead> {
    await this.untilTheReadOfIsHeld(read);
    const held = this.#heldReads.get(read);
    if (held === undefined) throw new Error(`no read of the ${read} is held back`);
    this.#heldReads.delete(read);
    return held;
  }

  /** Answers the request of `read` held back, as the daemon is now. */
  async answerTheHeldReadOf(read: OperationRead): Promise<void> {
    await (await this.#heldReadOf(read)).answer();
  }

  /** Gives the request of `read` held back no answer, as if the daemon had
   *  gone while it was out. */
  async leaveTheHeldReadOfUnanswered(read: OperationRead): Promise<void> {
    await (await this.#heldReadOf(read)).leave();
  }

  /** The page of `id`'s log below the line numbered `before`, newest first,
   *  as the daemon answers it. */
  #runLogPageOf(id: string, before: number | null): Record<string, unknown> {
    const log = this.#runLogs.get(id) ?? { lines: [], letGo: 0, lost: 0 };
    const numbered = log.lines.map((line, kept) => ({ ...line, number: log.letGo + kept + 1 }));
    const below = numbered.filter((line) => before === null || line.number < before).reverse();
    const page = below.slice(0, this.#runLogPage);
    const oldest = page.at(-1);
    const next = below.length > page.length && oldest !== undefined ? oldest.number : null;
    return {
      lines: page,
      ...(next === null ? {} : { next }),
      "let-go": log.letGo,
      lost: log.lost,
      written: log.letGo + log.lines.length,
    };
  }

  /** Answers `route`, a read of a run's log, as the daemon is now. */
  async #answerRunLog(route: Route): Promise<void> {
    const refusedOnce = this.#runLogRefusedOnce;
    this.#runLogRefusedOnce = false;
    if (this.#runLogsRefused || refusedOnce) {
      return route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ code: "unknown" }) });
    }
    const url = new URL(route.request().url());
    const id = decodeURIComponent(url.pathname.split("/").at(-2) ?? "");
    if (!this.#operations.some((operation) => operation.id === id)) return this.#unknown(route, id);
    const before = url.searchParams.get("before");
    await route.fulfill({ json: this.#runLogPageOf(id, before === null ? null : Number(before)) });
  }

  /** Answers `route`, a read of an operation, as the daemon is now. */
  async #answerOperation(route: Route): Promise<void> {
    const id = decodeURIComponent(new URL(route.request().url()).pathname.split("/").at(-1) ?? "");
    const operation = this.#operations.find((operation) => operation.id === id);
    if (operation === undefined) return this.#unknown(route, id);
    await route.fulfill({ json: { operation: structuredClone(operation), warnings: [] } });
  }

  /** Answers a context's reads of the daemon with this script. */
  async install(context: BrowserContext): Promise<void> {
    await context.route(/\/api\/v1\/operations\/[^/?]+\/log(\?.*)?$/, async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      if (this.#unansweredOnce.delete("log")) return route.abort("connectionrefused");
      if (this.#heldOnce.delete("log")) return this.#hold("log", route, () => this.#answerRunLog(route));
      return this.#answerRunLog(route);
    });
    await context.route(/\/api\/v1\/operations\/[^/?]+$/, async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      if (this.#unansweredOnce.delete("operation")) return route.abort("connectionrefused");
      if (this.#heldOnce.delete("operation")) return this.#hold("operation", route, () => this.#answerOperation(route));
      return this.#answerOperation(route);
    });
    await context.route("**/api/v1/operations/*/cancel", async (route) => {
      if (route.request().method() !== "POST" || !this.#acceptsCancels) return route.fallback();
      const operation = new URL(route.request().url()).pathname.split("/").at(-2) ?? "";
      this.#cancelsAccepted.add(operation);
      this.#changed.notify();
      await route.fulfill({ json: {} });
    });
    await context.route("**/api/v1/operations", async (route) => {
      if (route.request().method() === "POST" && this.#answersStarts) return this.#start(route);
      if (route.request().method() !== "GET") return route.fallback();
      this.#historyReads += 1;
      this.#changed.notify();
      this.#backgroundMarks.push(route.request().headers()["x-ladderback-background"] !== undefined);
      if (this.#sessionsEnded) {
        this.#readsRefused += 1;
        this.#changed.notify();
        return route.fallback();
      }
      if (this.#reads === "refused") {
        return route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ code: this.#refusal }) });
      }
      if (this.#reads === "unanswered") return route.abort("connectionrefused");
      // Neither answered nor refused: the request stays open until the page
      // gives up on it.
      if (this.#reads === "silent") return;
      const json = { operations: structuredClone(this.#operations), next: null };
      if (this.#holdNext) {
        this.#holdNext = false;
        this.#held = () => route.fulfill({ json });
        this.#changed.notify();
        return;
      }
      const open = this.#stream;
      if (this.#held !== null && open !== null) this.#readsBesideTheHeld += 1;
      await route.fulfill({ json });
      if (open !== null && open === this.#stream) this.#readsSinceTheOpening += 1;
      this.#changed.notify();
    });
    await context.route("**/index.html", async (route) => {
      if (!this.#updatedUi) return route.fallback();
      const response = await route.fetch();
      const html = await response.text();
      const updated = html.replace(/(<meta name="ladderback-ui-artifact" content=")[0-9a-f]{64}(")/, `$1${"f".repeat(64)}$2`);
      if (updated === html) throw new Error("the UI artifact identity was not found in the page");
      await route.fulfill({ response, body: updated });
    });
    // A sign-in that the real daemon accepts gives the history back to
    // this script.
    await context.route("**/api/v1/session", async (route) => {
      if (route.request().method() === "GET") {
        this.#sessionReadsSinceTheOpening += 1;
        this.#changed.notify();
      }
      if (route.request().method() !== "POST" || !this.#sessionsEnded) return route.fallback();
      const response = await route.fetch();
      if (response.ok()) this.#sessionsEnded = false;
      await route.fulfill({ response });
    });
    await context.route("**/api/v1/plans", (route) =>
      route.fulfill({
        json: {
          plans: [
            ...new Set(this.#operations.filter((operation) => operation.kind === "backup").map((operation) => operation.plan)),
          ].map((id) => ({
            id,
            repository: "demo",
            scheduled: false,
            "next-run": null,
          })),
        },
      }),
    );
    await context.route("**/api/v1/repositories", async (route) => {
      if (route.request().method() !== "GET" || this.#repositoryWarnings.size === 0) return route.fallback();
      const response = await route.fetch();
      const json = (await response.json()) as { repositories: Array<{ alias: string; warnings?: Warning[] }> };
      const same = (one: Warning, other: Warning) =>
        one.code === other.code && JSON.stringify(one.args ?? {}) === JSON.stringify(other.args ?? {});
      for (const row of json.repositories) {
        const warnings = row.warnings ?? [];
        for (const added of this.#repositoryWarnings.get(row.alias) ?? []) {
          if (!warnings.some((given) => same(given, added))) warnings.push(added);
        }
        if (warnings.length > 0) row.warnings = warnings;
      }
      await route.fulfill({ response, json });
    });
    // By its path: a stream that resumes asks for it with `?after=`.
    await context.routeWebSocket(
      (url) => url.pathname === "/api/v1/events",
      async (stream) => {
        // The page sees its stream open once this handler returns.
        if (this.#holdTheOpening) {
          this.#holdTheOpening = false;
          const { promise, resolve } = Promise.withResolvers<boolean>();
          this.#settleTheHeld = resolve;
          // The page gives up on a stream that doesn't open in ten seconds
          // of its time and closes it (#2411): nothing is left to settle,
          // and a later `openTheHeldStream` adopts nothing dead.
          let closed = false;
          stream.onClose(() => {
            closed = true;
            if (this.#settleTheHeld === resolve) this.#settleTheHeld = null;
            resolve(false);
            this.#changed.notify();
          });
          this.#changed.notify();
          // Closed unopened, the page hears only the close, with no error:
          // Playwright's stand-in socket tells nothing more, as Firefox tells
          // nothing more of a stream whose daemon stopped mid-handshake
          // (#2411). 1006 is the close of a connection that was lost.
          if (!(await promise)) {
            if (!closed) await stream.close({ code: 1006 });
            return;
          }
          if (closed) return;
        }
        this.#stream = stream;
        this.#readsSinceTheOpening = 0;
        this.#sessionReadsSinceTheOpening = 0;
        this.#open.add(stream);
        this.#streamsOpened += 1;
        this.#resume(stream);
        this.#changed.notify();
        // The page closing its stream; the daemon's own drop is `dropTheStream`.
        // A step after it waits for the page's next stream, never this one.
        stream.onClose(() => {
          this.#open.delete(stream);
          if (this.#stream === stream) this.#stream = null;
          this.#changed.notify();
        });
      },
    );
  }

  /** Sends a stream that resumes after a position what the page missed: the
   *  events told after it, as the daemon replays them, or, after a position
   *  of another start or one this start never gave, a resync, which has the
   *  page read the history again (decision 179). */
  #resume(stream: WebSocketRoute): void {
    const after = new URL(stream.url()).searchParams.get("after");
    if (after === null) return;
    const dot = after.lastIndexOf(".");
    const epoch = after.slice(0, dot);
    const seq = Number(after.slice(dot + 1));
    if (epoch !== this.#epoch || !(seq <= this.#seq)) {
      const reason = epoch === this.#epoch ? "too-old" : "other-epoch";
      stream.send(JSON.stringify({ type: "events-resync", reason, epoch: this.#epoch, seq: this.#seq }));
      return;
    }
    for (const told of this.#told) {
      if (Number(told.seq) > seq) stream.send(JSON.stringify(told));
    }
  }

  /** The daemon starts again: it numbers its events anew, in a start of
   *  their own, and has none from before to replay. */
  restarts(): void {
    this.#starts += 1;
    this.#epoch = `scripted${this.#starts}`;
    this.#seq = 0;
    this.#told = [];
  }

  /** Has this daemon answer each start the page asks for, as the daemon
   *  does (decision 75, point 4): the backup starts at once when its plan
   *  has none running, and is queued behind the running one otherwise; it
   *  ends only when a step says so. */
  answerStarts(): void {
    this.#answersStarts = true;
  }

  /** Has this daemon refuse every start as if a run of its plan waited, as
   *  the daemon does just after it starts again. */
  refuseStartsAsWaiting(): void {
    this.#resuming = true;
  }

  /** How many starts of `plan` the page has asked for, and how many of them
   *  this daemon queued. */
  startsOf(plan: string): { asked: number; queued: number } {
    return { asked: this.#startsAsked.get(plan) ?? 0, queued: this.#startsQueued.get(plan) ?? 0 };
  }

  /** Refuses a read of the operation `id`, which the history doesn't know,
   *  as the daemon does. */
  async #unknown(route: Route, id: string): Promise<void> {
    await route.fulfill({
      status: 404,
      contentType: "application/json",
      body: JSON.stringify({ code: "operation-unknown", args: { operation: { type: "text", value: id } } }),
    });
  }

  /** Starts a backup of the plan the start names, or queues it behind a
   *  running backup of the plan, and answers with it, as the daemon answers
   *  a start; refuses it while a backup of the plan waits (decision 75,
   *  point 4), queuing nothing. */
  async #start(route: Route): Promise<void> {
    const { plan } = route.request().postDataJSON() as { plan: string };
    this.#startsAsked.set(plan, (this.#startsAsked.get(plan) ?? 0) + 1);
    this.#changed.notify();
    const waiting = this.#operations.some(
      (operation) => operation.kind === "backup" && operation.plan === plan && operation.status === "queued",
    );
    if (waiting || this.#resuming) {
      await route.fulfill({
        status: 409,
        contentType: "application/json",
        body: JSON.stringify({ code: "plan-run-waiting", args: { plan: { type: "text", value: plan } } }),
      });
      return;
    }
    const running = this.#operations.some(
      (operation) => operation.kind === "backup" && operation.plan === plan && operation.status === "running",
    );
    if (running) {
      this.addBackup(plan, "queued", { queuedAt: "2026-11-09T10:00:10Z" });
      this.#startsQueued.set(plan, (this.#startsQueued.get(plan) ?? 0) + 1);
    } else {
      this.addBackup(plan, "running", { queuedAt: "2026-11-09T10:00:10Z", startedAt: "2026-11-09T10:00:10Z" });
    }
    await route.fulfill({ status: 202, json: { operation: this.#backupOf(plan).id } });
  }

  /** Has this daemon accept each cancel the page asks for, as the daemon
   *  does, while the run goes on: it ends only when a step says so. */
  acceptCancels(): void {
    this.#acceptsCancels = true;
  }

  /** Waits until this daemon has accepted the cancel of the backup of
   *  `plan`. */
  async untilCancelAccepted(plan: string): Promise<void> {
    const operation = this.#backupOf(plan).id;
    await this.#changed.until(
      () => this.#cancelsAccepted.has(operation),
      () => `the page never asked to cancel the backup of ${plan}`,
    );
  }

  /** How many events streams the page has open. */
  get openStreams(): number {
    return this.#open.size;
  }

  /** How many events streams the page has opened so far. */
  get streamsOpened(): number {
    return this.#streamsOpened;
  }

  /** The real daemon has ended every session, as an admin password set
   *  anew does: the page's readings of the history go on to it, which refuses
   *  them, until the page signs in again. */
  endSessions(): void {
    this.#sessionsEnded = true;
  }

  /** The daemon now serves another UI artifact. */
  updateBuild(): void {
    this.#updatedUi = true;
  }
  /** The daemon serves the original UI artifact again. */
  restoreBuild(): void {
    this.#updatedUi = false;
  }

  /** The daemon can't read its store, or its operation history: it refuses
   *  each reading of the history from now on with `code` (503). */
  refuseReads(code: HistoryRefusal = "store-unavailable"): void {
    this.#reads = "refused";
    this.#refusal = code;
  }

  /** The daemon answers each reading of the history from now on, as it
   *  did before `refuseReads`. */
  answerReads(): void {
    this.#reads = "answered";
  }

  /** The daemon has gone: each reading of the history from now on gets no
   *  answer. */
  goAway(): void {
    this.#reads = "unanswered";
  }

  /** The daemon hangs: it takes each reading of the history from now on and
   *  never answers it, while it still answers the page's starts. */
  fallSilent(): void {
    this.#reads = "silent";
  }

  /** Waits until the real daemon has refused a reading of the history
   *  since the sessions ended, or says it never was asked. */
  async untilAReadIsRefused(): Promise<void> {
    await this.#changed.until(
      () => this.#readsRefused > 0,
      () => "the page never read the history after its session ended",
    );
  }

  /** How many times the page has read the history so far. */
  get historyReads(): number {
    return this.#historyReads;
  }

  /** Waits until the page has read the history more than `reads` times, or
   *  `ms` has gone by: whichever comes first, and neither a failure. */
  async untilReadPast(reads: number, ms: number): Promise<void> {
    const ends = Date.now() + ms;
    while (this.#historyReads <= reads && Date.now() < ends) await this.#changed.next(ends - Date.now());
  }

  /** Waits until the page has `count` events streams open, or says how many
   *  it kept instead. */
  async untilStreamsOpen(count: number): Promise<void> {
    await this.#changed.until(
      () => this.#open.size === count,
      () => `the page has ${this.#open.size} events streams open, not ${count}`,
    );
  }

  /** Waits until the page has acted on its events stream's opening: it reads
   *  its session after each one (`ws::refresh_told`), once it has told its
   *  parts that the stream opened. */
  async untilTheOpeningIsSeen(): Promise<void> {
    await this.#changed.until(
      () => this.#stream !== null && this.#sessionReadsSinceTheOpening > 0,
      () => "the page never acted on its events stream's opening",
    );
  }

  /** Holds back the opening of the next events stream the page asks for,
   *  until `openTheHeldStream`. */
  holdTheNextStream(): void {
    this.#holdTheOpening = true;
  }

  /** Waits until the page has asked for the stream held back. */
  async #untilAStreamIsHeld(): Promise<void> {
    await this.#changed.until(
      () => this.#settleTheHeld !== null,
      () => "the page never asked for an events stream",
    );
  }

  /** Opens the events stream held back, or, given `false`, closes it
   *  unopened, once the page has asked for it. */
  async #settleTheHeldStream(opens: boolean): Promise<void> {
    await this.#untilAStreamIsHeld();
    const settle = this.#settleTheHeld;
    this.#settleTheHeld = null;
    settle?.(opens);
  }

  /** Opens the events stream held back. */
  async openTheHeldStream(): Promise<void> {
    await this.#settleTheHeldStream(true);
  }

  /** The daemon goes away while the events stream it held back is still
   *  opening, once the page has asked for it, and so has read the history:
   *  each reading of the history from then on gets no answer, and the stream
   *  closes unopened. */
  async goAwayBeforeTheHeldStreamOpens(): Promise<void> {
    await this.#untilAStreamIsHeld();
    this.goAway();
    await this.#settleTheHeldStream(false);
  }

  /** The daemon goes away once the page has asked for the events stream it
   *  held back, and so has read the history, and never opens it, as a daemon
   *  that took the connection and stopped answering: each reading of the
   *  history from then on gets no answer. */
  async goAwayAndNeverOpenTheHeldStream(): Promise<void> {
    await this.#untilAStreamIsHeld();
    this.goAway();
  }

  /** Waits until the page has asked for the history, and been answered, since
   *  its events stream last opened: the history it read is the one it had
   *  then, whatever the steps after this change. */
  async untilReadSinceTheOpening(): Promise<void> {
    await this.#changed.until(
      () => this.#readsSinceTheOpening > 0,
      () => "the page never read the history after its events stream opened",
    );
  }

  /** The backup of `plan` starts while the page has asked for its events
   *  stream and it is not open yet: the history says so, and the news goes
   *  to no page. */
  async startsUnheard(plan: string, startedAt: string): Promise<void> {
    await this.#untilAStreamIsHeld();
    this.#begin(plan, startedAt);
  }

  /** A before-hook of the backup of `plan` warns while the page has asked for
   *  its events stream and it is not open yet: the run's start write puts the
   *  warning in the history, and no event tells of it, then or later. */
  async warnsUnheard(plan: string): Promise<void> {
    await this.#untilAStreamIsHeld();
    this.#backupOf(plan)["warning-codes"].push("hook-warning");
  }

  /** The backup of `plan` reports `steps` steps of progress, as `progresses`
   *  does, while the page has asked for its events stream and it is not open
   *  yet: the daemon numbers the news and keeps it to replay. */
  async progressesUnheard(plan: string, steps: number): Promise<void> {
    await this.#untilAStreamIsHeld();
    const operation = this.#backupOf(plan).id;
    for (let current = 1; current <= steps; current += 1) {
      this.#number({ type: "operation-progress", operation, current, total: steps });
    }
  }

  /** The backup of `plan` succeeds, as `succeeds` has it, while the page has
   *  asked for its events stream and it is not open yet: the daemon numbers
   *  the news and keeps it to replay. */
  async succeedsUnheard(plan: string, files: number, finishedAt: string): Promise<void> {
    await this.#untilAStreamIsHeld();
    this.#number(this.#succeed(plan, files, finishedAt));
  }

  /** The history has the backup of `plan` running since `startedAt`. */
  #begin(plan: string, startedAt: string): void {
    const backup = this.#backupOf(plan);
    backup.status = "running";
    backup["started-at"] = startedAt;
  }

  /** Holds back the answer to the page's next reading of the history, until
   *  `answerTheHeld`. */
  holdTheNextRead(): void {
    this.#holdNext = true;
  }

  /** Waits until the page has asked for the reading held back. */
  async untilAReadIsHeld(): Promise<void> {
    await this.#changed.until(
      () => this.#held !== null,
      () => "the page never read the history again",
    );
  }

  /** How many readings of the history the page asked for, its events stream
   *  open, while one was held back. */
  get readsBesideTheHeld(): number {
    return this.#readsBesideTheHeld;
  }

  /** For each reading of the history the page asked for, in order, whether
   *  it marked the request as sent on its own. */
  get backgroundMarks(): readonly boolean[] {
    return this.#backgroundMarks;
  }

  /** Answers the reading held back, with the history as it was when the page
   *  asked for it. */
  async answerTheHeld(): Promise<void> {
    const held = this.#held;
    if (held === null) throw new Error("no reading of the history is held back");
    this.#held = null;
    await held();
  }

  /** Closes the events stream the page has open, once it has one; the page
   *  opens its next one after it has read the history again. */
  async dropTheStream(): Promise<void> {
    const stream = await this.#openStream();
    this.#stream = null;
    this.#open.delete(stream);
    await stream.close();
  }

  /** The events stream the page has open, once it has one. */
  async #openStream(): Promise<WebSocketRoute> {
    await this.#changed.until(
      () => this.#stream !== null,
      () => "the page never opened its events stream",
    );
    if (this.#stream === null) throw new Error("the page's events stream closed as it opened");
    return this.#stream;
  }

  /** Tells the page `event` over its events stream, once it has one open,
   *  numbered as the daemon numbers each event it tells. */
  async #tell(event: Record<string, unknown>): Promise<void> {
    const stream = await this.#openStream();
    stream.send(JSON.stringify(this.#number(event)));
  }

  /** `event`, numbered next in this daemon's start and kept to replay. */
  #number(event: Record<string, unknown>): Record<string, unknown> {
    this.#seq += 1;
    const told = { ...event, epoch: this.#epoch, seq: this.#seq };
    this.#told.push(told);
    return told;
  }

  /** The backup of `plan` begins: its log says it is running before the page
   *  is told, as the daemon's own run tells of a start only after the write
   *  that says so (#305). */
  async starts(plan: string, startedAt: string): Promise<void> {
    this.#begin(plan, startedAt);
    await this.#tell({
      type: "operation-started",
      operation: this.#backupOf(plan).id,
      repository: "demo",
      started_at: startedAt,
    });
  }

  /** The backup of `plan` reports `steps` steps of progress, the last one its
   *  whole total, one event each. */
  async progresses(plan: string, steps: number): Promise<void> {
    const operation = this.#backupOf(plan).id;
    for (let current = 1; current <= steps; current += 1) {
      await this.#tell({ type: "operation-progress", operation, current, total: steps });
    }
  }

  /** The backup of `plan` reports `bytes` processed and no total, as the
   *  daemon does while rustic is still walking the source for its size;
   *  `at` is when the daemon heard it, left out as a daemon older than the
   *  field leaves it out. */
  async progressesWithoutTotal(plan: string, bytes: number, at?: string): Promise<void> {
    await this.#tell({ type: "operation-progress", operation: this.#backupOf(plan).id, current: bytes, total: null, at });
  }

  /** The backup of `plan` reports `current` of `total` (`null`: not known
   *  yet) in the step whose code is `step`, as the daemon does for the bar
   *  the engine began last, stamped `at` by the daemon's clock (an RFC 3339
   *  instant), which a report of no total leaves out so its bar says no
   *  last report; `unit` is what the bar counts, left out as a daemon older
   *  than it leaves it out. */
  async progressesInStep(
    plan: string,
    step: string,
    current: number,
    total: number | null,
    at?: string,
    unit?: ProgressUnit,
  ): Promise<void> {
    await this.#tell({ type: "operation-progress", operation: this.#backupOf(plan).id, step, unit, current, total, at });
  }

  /** The check of `repository` reports `current` of `total` things counted
   *  in the step whose code is `step`, stamped `at` by the daemon's clock. */
  async checkProgressesInStep(repository: string, step: string, current: number, total: number, at: string): Promise<void> {
    await this.#tell({
      type: "operation-progress",
      operation: this.#checkOf(repository).id,
      step,
      unit: "count",
      current,
      total,
      at,
    });
  }

  /** The daemon drops a check from its history and tells the page it left. */
  async removeCheck(repository: string): Promise<void> {
    const check = this.#checkOf(repository);
    this.#operations = this.#operations.filter((operation) => operation !== check);
    await this.#tell({ type: "operation-removed", operation: check.id });
  }

  /** The backup of `plan` succeeds: its log has the end and what the backup
   *  went through, `files` files, before the page is told, as the daemon's
   *  own run tells of an end only after its last write to the log. A backup
   *  that recorded a warning ends with warnings, in the log as in the daemon.
   *  The event carries no result: the page has to read the history again to
   *  show it. */
  async succeeds(plan: string, files: number, finishedAt: string): Promise<void> {
    await this.#tell(this.#succeed(plan, files, finishedAt));
  }

  /** The history has the backup of `plan` succeeded with `files` files, as
   *  `succeeds` has it, and the news of it that the daemon tells. */
  #succeed(plan: string, files: number, finishedAt: string): Record<string, unknown> {
    const backup = this.#backupOf(plan);
    backup.status = backup["warning-codes"].length === 0 ? "succeeded" : "succeeded-with-warnings";
    backup["finished-at"] = finishedAt;
    backup.result = { type: "backup", files, bytes: 4096, "duration-ms": 1000 };
    return { type: "operation-succeeded", operation: backup.id, finished_at: finishedAt };
  }

  /** The backup of `plan` fails, the engine's own failure: its log has the
   *  end before the page is told, as with `succeeds`. */
  async fails(plan: string, finishedAt: string): Promise<void> {
    const backup = this.#backupOf(plan);
    backup.status = "failed";
    backup["finished-at"] = finishedAt;
    backup["failure-code"] = "operation-failed";
    backup.failure = { code: "operation-failed" };
    await this.#tell({
      type: "operation-failed",
      operation: backup.id,
      code: "operation-failed",
      args: [],
      finished_at: finishedAt,
    });
  }

  /** A scheduled backup of `plan` starts, as one started elsewhere does: its
   *  log has it running before the page is told, and the page, which never
   *  held it, is told only that it started. */
  async startsScheduled(plan: string, startedAt: string): Promise<void> {
    this.addBackup(plan, "running", { queuedAt: startedAt, startedAt });
    await this.#tell({
      type: "operation-started",
      operation: this.#backupOf(plan).id,
      repository: "demo",
      started_at: startedAt,
    });
  }

  /** A backup of `plan` is queued elsewhere, as another tab or a client
   *  queues one: its log has it waiting, and the page is told nothing, as
   *  the daemon tells of a run only once it starts. */
  queuesUnheard(plan: string): void {
    this.addBackup(plan, "queued", { queuedAt: "2026-11-09T10:00:20Z" });
  }

  /** The newest backup of `plan`, a waiting one, is canceled elsewhere: its
   *  log has the end, and the page is told of it, as the daemon tells of
   *  each cancel (decision 75, point 7). */
  async cancelsElsewhere(plan: string, finishedAt: string): Promise<void> {
    const backup = this.#backupOf(plan);
    backup.status = "cancelled";
    backup["finished-at"] = finishedAt;
    await this.#tell({ type: "operation-cancelled", operation: backup.id, finished_at: finishedAt });
  }

  /** The backup of `plan` ends canceled: its log has the end, and the page
   *  is told nothing, as a page takes no news from a canceled run's event.
   *  A page that asked for the cancel finds the end by reading the
   *  history. */
  isCanceled(plan: string, finishedAt: string): void {
    const backup = this.#backupOf(plan);
    backup.status = "cancelled";
    backup["finished-at"] = finishedAt;
  }
}

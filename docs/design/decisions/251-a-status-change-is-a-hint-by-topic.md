# Decision 251: How does the daemon say that its status changed?

**The status and the history are the truth, and an event says what to read again. A change to what `GET /api/v1/status` shows is told by an operation event, which carries data, or by one `changed { topics }` hint, which carries none. Topics are glossary nouns only ever added, and a topic a client doesn't know means read everything again. `operation-queued` joins the operation events. The tray keeps its 5-minute read as a safety net** (recorded 2026-12-19, §3.1, §4; #2516). It closes the gap [decision 244](244-the-trays-state-model.md) names in item 12 and filed as #2516, and adds one rule to it.

## Why

Several facts the status shows change with no event on the stream (`api::UiEvent`): an operation queued, a plan added, removed or edited (in the web UI, through a proposal or by a `config.toml` reload), Full Disk Access checked again, and a repository's scheduled maintenance skipped. The tray then shows a state that is no longer true until its 5-minute read (decision 244, item 12): a person adds their first plan and it still says **Nothing set up yet**. The web pages that refresh on events have the same gap.

`UiEvent` is a closed enum: an event of a type a client doesn't know doesn't parse, and the web drops it. A tray and a daemon on different clean releases read each other (decision 242), so every event a later minor adds is lost on an older tray.

## The decision

1. **The truth is read, not sent.** A change to what the status shows is told by an operation's lifecycle or progress event, which carries data as before (decisions 68, 179), or by `changed { topics }`, which carries no state. The events that already carry data stay as they are: `backup-retrying`, `backup-missed`, the hub's `machine-*` hints and `proposal-changed`.
2. **The topics**, one for each group of the status's fields, named from the glossary (§3.1):

   |Topic|What it covers in the status|
   |---|---|
   |`plans`|`plans`: a plan added, removed or edited, each plan's next run and when it was first scheduled, and each plan's last operation|
   |`operations`|`running`: the operations queued or running|
   |`unreadable-repositories`|`unreadable_repositories`|
   |`full-disk-access`|`full_disk_access`|
   |`maintained-repositories`|`maintained`: each maintained repository's scheduled maintenance, its next runs, a pause and skips included|
   |`repository-attention`|`repository_attention`|
   |`untold-failures`|`untold_failures`|

   A topic is only ever added, in a minor, never renamed or removed. The wire's topic enum carries `Unknown` from 1.0, as the plan state does (decision 242), and a client reads an unknown topic as every topic, so an older tray or page reads more rather than stays stale.
3. **From 1.0, status news is only ever a new topic**, never a new event type, which an older client would drop.
4. **When it's sent.** A hint goes out once the change is where the status reads it, committed to the store or applied in memory (a `config.toml` reload, the Full Disk Access probe), and only when the value changed. One coalescer at the event bus merges hints by topic: the first hint of a topic leaves at most 100 ms after it, and later ones don't put it back, so two plans saved within 100 ms are one event.
   - **The writers.** The configuration store's wrapper, for a save, a proposal's apply, a hand edit read back and a recorded repository ID; the scheduler, once the store took a planned run that moved (`plans`, `maintained-repositories`); the maintenance leases, when a repository's pause turns (`maintained-repositories`); the Full Disk Access probe; and each skipped scheduled maintenance run. A plan change names `untold-failures` too, since which plans are scheduled decides which failures no rule tells.
   - **No writer.** The system keyring's reach, which `untold_failures` also reads, is a constant of the operating system the daemon runs on, not a fact that changes, so it needs no hint.
5. **Every fact mapped.** One `match` that destructures the status's DTO without `..` maps each field to an operation event, a topic, or a third, named arm for the facts that change with time alone: `read_at`, `coverage` with its `review-at`, and a plan turning Overdue. Those need no hint; a client reads them again at the time the status says. A new field in none of the three doesn't compile.
6. **Tested by writer.** The `DaemonFeed` contract has one test for each path that writes a fact, not for each fact: changing it is followed by `DaemonEvent::Changed`. Every scheduled maintenance skip publishes `maintained-repositories`, whether or not it also takes a queued run from the history. Until #2459 gives `DaemonFeed` a real adapter, the daemon's side is proved by a composition or `@e2e` test.
7. **`operation-queued`** joins the operation events, published once the history has the queued row, by decision 68's rule for a start. It carries the operation, its kind, its plan or repository and when it was queued, so a page merges it as it does the others. It isn't forwarded to the hub, which hears of an operation as it does today.
8. **The safety net stays.** The tray still reads the status at least every 5 minutes (decision 244, item 12). When that timed read follows a stream that held since the last read, and a fact outside rule 5's time-driven arm differs with no event announcing it, the tray logs a warning naming the fact, so a hint that was never published shows in the field, not as a stale tray.
   - **The hint's wait.** A timed read can land between a change and its hint, which the daemon holds up to 100 ms, and a status read can itself find a hand edit and announce it. So the tray warns only once `HINT_GRACE` (1 s) has passed since that read with no `changed` hint; one that comes first cancels the warning.
   - **What it compares.** Only the facts the tray reads: its comparison destructures them without `..` and names each by its rule 5 arm, so a fact the tray starts to read doesn't compile until it is mapped.

## Rejected

- **One typed event per fact** (`plans-changed`, `full-disk-access-checked`, `maintenance-skipped`): an older tray or page can't parse a variant a newer daemon adds and drops it, so version skew brings the stale state back, the bug this fixes. Its payloads would also be a second copy of the status.
- **One `status-changed` with no topics:** it costs the same as topics and makes every page read everything on every change; it is the case of one topic.
- **The daemon comparing its status on a timer** and announcing a difference: still seconds late, a read every few seconds on a laptop, and it hides a missing publish where rule 5 makes it a failing test.

## Cost and known limits

- A page re-reads all of a topic, not the one plan that changed: a cost of a few requests at Ladderback's scale.
- A writer can still forget to publish; rule 6's tests cover the writers that exist, and rule 8's warning catches what the tray reads in the field.
- Folding the hub's own hints into topics is left to later work.

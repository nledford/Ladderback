# Decision 204: A run's log is kept on its machine and read from the hub a page at a time

**A machine keeps each operation's own log lines in its store, masked as they are written, and its Operations page reads them a page at a time. The hub reads the same pages while the machine is online, with a signed `Read` that changes nothing and a `ReadResult` that fits one frame. Each kind of read has its own name in `accepts`, so a machine that doesn't know one is never asked. `allow-hub-commands = false` still keeps the hub from reading. This replaces decision 187's `FetchLog`, which sent the last 256 KiB in chunks** (recorded 2026-12-03, #1725).

**Amended by [decision 259](259-consent-to-hub-commands-is-given-to-one-hub.md)** (2026-12-22, #2220): what keeps the hub from reading is the machine's pin holding no `consent` to that hub, not `allow-hub-commands = false`.

**Amended 2026-12-04 (#1725, slice 2; chosen while building it, the maintainer may change any of it):** what the read on the link settled beyond points 4 to 8.

- **The refusal codes.** A machine refuses a read with `run-log-not-sent` (its hub's commands are off, point 6), `read-kind-not-accepted` (a kind it didn't name, point 5), `operation-unknown` (an operation it never ran), or `read-busy` (below). A refusal code the hub doesn't know reads as `read-kind-not-accepted`. A machine that can't read its store answers nothing. The hub answers its page with `run-log-on-machine` while the machine is offline, `run-log-unsupported` when the machine's `accepts` names commands but not the kind, and `run-log-not-sent` when it names nothing, each without sending the read; and with `run-log-no-answer` when no answer came within 15 seconds or the connection ended first.
- **A closed line.** A connection whose outgoing line has closed takes no read: the hub answers `run-log-on-machine`, as for a machine offline, and sends nothing.
- **A machine removed, a hub that can't read.** A machine removed while a read of it waited is `machine-unknown`, not `run-log-on-machine`: whether the hub may read it is asked again when the read's turn comes. A hub that can't read its machines, or can't make a read's ID, answers `hub-unavailable`.
- **A busy machine.** A machine holds at most 8 of the hub's reads unanswered at a time, as for commands. A read that arrives past them is refused at once with `read-busy` rather than dropped unanswered. It holds at most 8 such refusals, forgetting the oldest. The hub's one read in flight per machine means this happens only to a hub that doesn't keep that bound.
- **The wait on a busy hub.** The "Bounds on a read" below: its 15 seconds are measured from the ask, the hub's look at the machine in its registry and the wait for the read in flight to end included: an ask whose turn hasn't come by then hears `run-log-no-answer`, and one whose registry look hasn't ended hears `hub-unavailable`. One read is in flight per machine and one more waits; a third ask is refused with `read-busy` (HTTP 429) as soon as the registry look ends, which comes before the busy check, so asks can't pile up behind a machine that is slow to answer.
- **A machine whose store stalls.** A machine answers a read while it holds its connection, between its heartbeats, so it reads its stores for one for at most 5 seconds, then gives the read up and answers nothing: the hub says it had no answer. A store that stalls then holds a heartbeat back by at most 40 seconds, even with 8 reads held, inside the 90 seconds the hub keeps a silent connection, so the machine stays online and its leases are renewed.
- **The run's counts.** A `ReadResult` that carries lines also carries the run's `let_go`, `lost` and `written`, in place (the link stays version 1, decision 203), and the hub's page says of them what the machine's own Operations page says: that every line is gone, how many were let go or lost, or that the run wrote none.
- **An answer the hub can't make out.** A `ReadResult` with an unknown level, with both lines and a code, or with neither, is heard as `run-log-no-answer` by the person who asked; the hub logs that it came, without its lines, and keeps the connection. Only a `ReadResult` with no readable `read_id`, or one that isn't JSON, ends the connection, as any unreadable message does.
- **A machine without a run log.** A machine whose daemon keeps no run's log (a build or test without the store's run log) names its commands in `accepts` and no read, so the hub's page says its release can't send its log.

## Why

- **The machine kept no run's log.** Decision 187 point 5 says the machine answers "as its own store holds it". The store held no such thing: `op_logs` was in §9's schema but never built. The daemon's recent log (`GET /api/v1/log`) numbers its lines since the daemon started and doesn't say which run wrote them. So the machine's own Operations page couldn't show a run's log either, and that gap comes first.
- **Paging fits the link.** Decision 187 had the hub wait up to 20 seconds for about 90 signed frames of 4 KiB each, and hold all 256 KiB, for every view. A person who finds the error in the last lines needs one frame. Pages a person asks for one at a time keep each answer within one frame, and the hub holds no more than one.
- **One read, two pages.** The machine's page and the hub ask the same use case for the same page of lines, so the hub can't drift from what the machine shows.
- **A channel that extends.** The hub shows a run's warnings only as codes and counts. Reading them with their items later is a new kind on the same messages, not a new message.

## Decided

1. **A run's log.** The lines a running operation writes to the daemon log are also kept for that operation in `op_logs`, masked as the daemon log masks them (I4). They are numbered within the run, from 1, with their time and level.
2. **How long it is kept.** At most 5,000 lines a run: past them, the newest replace the oldest, and the run counts the lines it let go. The machine keeps a run's lines for 30 days after it ends, and at most 50 MB of lines in all, dropping the oldest runs' lines first. Each kept line counts for its source's and message's bytes and a fixed 128 bytes for its row, so empty or short lines can't grow the store past 50 MB. A run a crash left unfinished ends, for this count, at its newest line, or at its start when it kept none. Lines lost while the daemon's queue of lines was full are counted apart and never numbered.
3. **The machine's page.** An operation's page has a Log section that reads the newest page and then older ones by line number (`before`), as `GET /api/v1/log` pages the daemon log. It says when older lines were let go, and when the run's lines are gone.
4. **The read on the link.** The hub sends `Read { read_id, kind, op_id, before? }`, signed. The machine answers `ReadResult { read_id, lines, next? }`, or `ReadResult { read_id, code }` when it refuses, signed. One answer fits the 4 KiB frame: the machine puts in as many lines as fit, cuts a line too long for a frame at a character boundary, and says so on that line. The first kind is `op-log`.
5. **Who is asked.** A machine names each kind it answers in `accepts`, as `read-op-log`. The hub never sends a kind a machine didn't name. A machine that receives one it didn't name refuses it.
6. **The off switch.** `allow-hub-commands = false` leaves every read out of `accepts`, and the machine refuses a read that still arrives, as decision 187 had it for `FetchLog`.
7. **On the hub.** A failed or warned run on the machine's page has a Log button in its Details cell. It opens one section below the operations' table, so a log never widens the table: a heading naming the run, which takes focus, and the operation page's lines table. Another run's Log replaces it; it stays as the table is read again or the run leaves it. "Back to the run" closes it and returns focus to the run's Log button, or to the operations' heading when the run is gone. It reads the newest page when opened, and older pages when asked. While the machine is offline, it says the log is on the machine. The hub passes each page on to the page that asked and never stores, logs or announces it. Its answer carries `Cache-Control: no-store`.
8. **I9.** A read changes nothing on the machine. I9's row says so and names the test that proves it.

## Chosen here, not by the maintainer

The maintainer chose paging, one off switch, and the order of the slices. These details are the safest found; the maintainer may change any of them.

- **Bounds on a read.** The hub has one read in flight per machine; a second page asking meanwhile waits for the first answer. It waits 15 seconds for an answer, as long as for any answer on the link. A `read_id` is a UUID, used once.
- **The numbers.** 5,000 lines a run, 30 days and 50 MB fit about two months of hourly backups of a few lines each, and a few runs that log a great deal.
- **Who may read it.** The hub's route takes a signed-in session, as its other machine routes do.

## Consequences

- **The machine's own Operations page shows a run's log,** which it couldn't before.
- **The store grows by at most 50 MB** of lines, each counted with its row, which a person can't change yet.
- **The machine's route for a run's log takes the Daemon log permission,** as `GET /api/v1/log` does, so a token with only that permission can tell whether an operation ID exists.
- **A hub reads a run's log one frame at a time,** a page of about 15 to 25 lines, more when lines are short.
- **An offline machine's log can't be read on the hub.** Its own page has it.
- **A machine from before this decision names no read in `accepts`,** so the hub's page says that machine's release can't send its log.

## Scenarios

```gherkin
  Scenario: A machine's failed backup shows its own log on the machine
    Given a backup that failed because its repository couldn't be reached
    When the person opens that backup on the Operations page
    Then the backup's last log lines show, newest first
    And the person can read older lines

  Scenario: The hub reads a paired machine's run log a page at a time
    Given a paired laptop whose backup failed
    When the person opens the backup's log on the laptop's page on the hub while the laptop is online
    Then the last lines of the laptop's log for that backup show
    And the hub kept none of them

  Scenario: A machine that turned the hub's commands off sends no log
    Given a paired laptop with the hub's commands turned off
    When the person opens a backup's log on the laptop's page on the hub
    Then the page says the laptop doesn't send its logs to the hub
```

## Slices

1. The run's log on the machine and its page (points 1 to 3), with the store migration.
2. The read on the link and the hub's page (points 4 to 8), after decision 203's changes to the link have merged.

## Amends

- **Decision 187,** points 5 and 6 and "Bounds on a fetch": `FetchLog` and `LogChunk` are replaced by `Read` and `ReadResult` with the kind `op-log`, read a page at a time; `fetch-log` in `accepts` becomes `read-op-log`.
- **Decision 176:** `allow-hub-commands = false` leaves every read out of `accepts`.
- **§7.2** (`multi-machine.md`), **§9** (`data-model.md`, `op_logs`) and **I9** in §0.

## Rejected

- **The last 256 KiB in chunks** (decision 187 as written): about 90 frames and a 20-second wait for every view, held whole on the hub.
- **The hub forwarding requests to the machine's own HTTP API:** it would reach far more than I9 bounds, past the machine's own sign-in.
- **Machines sending every run's log to the hub:** a second copy to bound and protect, which decision 187 already rejected.
- **A link to the machine's own web UI:** a machine's UI listens on loopback by default.
- **A separate `allow-hub-reads` setting:** a read changes nothing, but a second switch is a setting no one has asked for. One can be added if someone does.

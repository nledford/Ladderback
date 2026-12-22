# Decision 187: The hub shows a machine's failure and warnings in the machine's own words, and reads a run's log from the machine

**A machine's report of a failed operation carries the failure as the machine's own `ErrorDto`: its code, its typed arguments and the engine's detail, masked as the machine's Operations page has it and cut to at most 1 KiB at a character boundary. Its warnings travel as codes with counts: at most 16 codes, and how many more. The hub renders the failure in the machine's own `l10n` sentence, and each warning code in the catalog's words; a code it doesn't know shows as the code, with a note that the machine runs a newer release. A run's log stays on the machine: while it is online, the hub asks for the last 256 KiB with `FetchLog` and holds the answer only for the page that asked; offline, the page says the log is on the machine** (recorded 2026-11-29, decided by the maintainer's delegation of 2026-11-29; #1725; §7.2, I4).

**Amended by [decision 259](259-consent-to-hub-commands-is-given-to-one-hub.md)** (2026-12-22, #2220): what keeps the hub from reading a run's log is the machine's pin holding no `consent` to that hub, not `allow-hub-commands = false`.

**Amended by [decision 204](204-a-runs-log-is-kept-on-its-machine-and-read-from-the-hub-a-page-at-a-time.md)** (2026-12-03, #1725): the machine keeps each run's log, and the hub reads it a page at a time with `Read` and `ReadResult` (kind `op-log`, `read-op-log` in `accepts`) in place of `FetchLog` and `LogChunk`.

## Why

- **The gap.** A failed operation from a paired machine read on the hub as its bare code (`repository-unreachable`), since the report carried nothing more; warnings never reached the hub, which showed only `succeeded-with-warnings`; and `FetchLog` wasn't built. PRODUCT.md promises warnings and errors for every connected computer, and why a backup failed without the terminal.
- **The machine's own error, not new text.** `ErrorDto` is already a typed error's wire form (§8.4), and the machine's page renders it. Sent as it is, it lets the hub say the same sentence in its person's language. Its detail, the engine's own words, is masked on the machine before its page or its log sees it (I4), so the hub shows nothing the machine's page doesn't. A detail of 1 KiB leaves room in the 4 KiB frame ([decision 145](145-the-agents-outbox-and-the-hubs-reports.md)), and the rule under "Chosen here" makes every report fit.
- **Warnings by code and count.** A warning's own text names paths, and a run can have thousands. A code with its count says what kind of trouble and how much, in a bounded report.
- **A code the hub doesn't know.** A newer machine can send one, and refusing its report would lose the outcome. The code, and the reason the hub can't say more, is the honest answer.
- **The log stays on the machine.** It is large and holds more than a report: keeping it there keeps the hub's store within decision 145's bounds, and leaves no second copy to protect.

## Decided

1. **The failure.** The report of an operation's end carries its failure as the `ErrorDto` the machine's operation log holds: the code, the arguments as typed, and the detail as masked there, cut to at most 1 KiB at a character boundary.
2. **The warnings.** The same report carries the operation's warnings as codes, each with its count, at most 16 codes, and the number of the rest ("N more"). The counts are the operation's own, as it kept its warnings (a secret file named once however many reads met it), every warning past the 10,000 the log keeps included; the end's news carries them to the recorder, so a warning no page was told of still counts.
3. **On the hub.** The hub keeps both with the report, within decision 145's bounds. It renders the failure with the catalog's sentence for its code, as the machine's Operations page does, and each warning code in the catalog's words with its count. It reads a code as text, so a code it doesn't know refuses nothing: it shows the code, and says the machine runs a newer release than the hub.
4. **Older peers.** A report from a release before the one that builds this decision carries the code alone, which the hub shows as today, and a hub of such a release ignores the new fields ([decision 88](88-hub-and-agent-version-compatibility.md)).
5. **The log.** While the machine is online, the hub's page asks for a run's log with `FetchLog { op_id }`, and the machine answers with `LogChunk`s holding the last 256 KiB of that run's log, as its own store holds it, masked. The hub holds the answer only to send it to the page that asked: it never stores, logs or announces it. With the machine offline, the page says the log is on the machine.
6. **Two slices.** The failure and the warnings are built first, `FetchLog` second.

## Chosen here, not by the maintainer

The maintainer's decision is silent on these. Each is the safest option found; the maintainer may change any of them.

- **A report always fits its frame.** A report that would pass 4 KiB cuts its detail shorter, at a character boundary, then leaves it out, then leaves out warnings past what fits, counted in the rest, and at last its arguments, keeping the code, which the hub then shows as the code. A frame the hub refuses would hold the outbox at that report.
- **A warning code's words take only its count.** A warning's sentence on the machine takes arguments of that warning (a hook's phase, a location's position), which a count can't carry. So each warning code gets a message of its own in the catalog that takes only its count ("3 hook warnings"), which the hub renders.
- **Which 16 codes.** The most frequent, ties by code; "N more" counts the warnings of the other codes.
- **`fetch-log` is named in `accepts`, and `allow-hub-commands` covers it.** A machine names it in `Hello` beside the commands it takes ([decision 176](176-the-hub-runs-and-cancels-a-machines-backups.md)), so an older machine is never asked. `allow-hub-commands = false` leaves it out, and the machine reads the setting for every `FetchLog` and refuses one that still arrives, as for a command: a person who turned the hub's commands off is taken to want nothing read on demand either.
- **Bounds on a fetch.** Each `LogChunk` fits the 4 KiB frame. The hub waits at most 20 seconds for the whole log, as it does for a command, and asks one machine for one log at a time; a second page asking meanwhile waits for the first answer. The cut falls between lines, and the page says when older lines were left out.
- **Who may read it.** The route takes a signed-in session, as the hub's other machine routes do.

## Consequences

- **A failed backup reads on the hub as it does on the machine,** in the hub person's language, with the engine's words marked as English, as the machine's page marks them.
- **The hub's store grows by at most 1 KiB of detail per failed report,** within decision 145's 10,000 reports a machine.
- **No new path for a secret.** The detail is masked by the machine, the arguments are its own typed values, and the warnings are codes and counts; the log is the machine's, masked as written.
- **An offline machine's log can't be read on the hub;** its own page has it.
- **A newer machine's unknown code** reads as the code until the hub is updated.
- **`allow-hub-commands` means more.** It also keeps the hub from reading a run's log, and §6.1 says so.

## Scenario

```gherkin
  Scenario: A paired machine's failed backup reads on the hub in the same sentence as on the machine
    Given a paired laptop whose backup failed because its repository couldn't be reached
    When the person opens the laptop's page on the hub
    Then the backup's failure reads in the sentence the laptop's Operations page shows
    And the engine's own words show beside it
    When the person opens the backup's log while the laptop is online
    Then the last lines of the laptop's log for that backup show
```

## Amends

- **§7.2,** "Reports": warnings travel on an end report as codes with counts, and a failure as the machine's `ErrorDto`; `FetchLog` reads a run's log on demand.
- **Decision 176** and **§6.1:** `allow-hub-commands = false` also keeps the hub from reading a run's log.

## Rejected

- **Sending the rendered sentence:** it would be in the machine's language, not the hub person's, and the hub couldn't render it again.
- **Each warning's text:** it names paths, and a run's warnings are unbounded.
- **Keeping the log on the hub:** a second copy to bound and protect, for a page that reads it rarely.

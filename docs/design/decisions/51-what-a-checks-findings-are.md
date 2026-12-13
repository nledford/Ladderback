# Decision 51: What a check's findings are

**A check that ran to its end succeeds, whatever it found, and each finding is one of the operation's warnings** (recorded 2026-11-11, #187). The worker sends each of rustic's findings as a warning with the code of its level, `check-warning` (rustic's `Warn`: something to tidy, such as a pack no index lists) or `check-error` (rustic's `Error`), and rustic's own words as its detail; the result counts them by level. So a check that found anything ends as succeeded-with-warnings, and its findings are kept, masked (I4) and capped (§4.1), wherever an operation's warnings are: the operation log, `GET /operations/{id}` and the page.

A check that found errors is not `Failed`. The design keeps the two apart: [architecture.md §3.1](../architecture.md) has `check.failed` for a check that couldn't run and the `CheckFoundErrors` event, notified as `check.errors`, for one that ran and found errors, and [operations.md](../operations.md) lists both as notification events. Ending a check that found errors as `Failed` would make the two one. The page tells the difference instead: it announces a check that found errors assertively, from the result's error count, and lists what was found, the errors first.

The page and the messages call rustic's `Error` findings errors, not damage, and send the user to the disk or the service the repository is on and to a second check, not to a repair. rustic reports more than damage at that level: a file of the daemon's cache of the repository that it couldn't read or that differs from the repository's, a file the backend failed to read, a pack with no time set, which its prune corrects. Each is a reason to look again, and rustic's own words, at the end of each message, say which it is.

Nor do they send the user to `rustic repair`, which rewrites the index or snapshots of a repository this agent maintains (I1, I6). A `check-warning` says that no snapshot's data depends on what it names only when the check found no error: a repository that lost an index file reports its packs as unnamed and its blobs as missing.

The domain has no `CheckFoundErrors` event yet, and the notifications are M2's. The result's `errors` count is kept so that M2 can raise the event from it, without a second reading of the findings.

Findings travel as warnings rather than as a list in the result, so no one message grows with the repository: the Operation already counts every warning and keeps the first 10,000, each cut to 4 KiB. rustic finds the packs to tidy before the damage in the trees, so the worker sends every error first: those an operation keeps hold every error up to the cap, and the page never announces errors over a list with none in it. An older reader reads the two codes as `unknown`, so nothing a 0.1 record or response meant changes.

## Amended: no finding advises a command (2026-12-12, #2180)

Seven of rustic 0.14's `CheckError` findings tell the person to run a command that I5 forbids on a repository Ladderback maintains. Six end "To repair: 'rustic repair index'", and `PackTimeNotSet` ends "Run prune to correct this!". An error of rustic_core's written out whole inside a finding can say "try to run `rustic check`" too, and links to rustic's documentation. The worker sends every finding in rustic's words without that advice (`api::without_advice`): it cuts what follows "To repair:", keeps only the message of an error of rustic_core's, and drops any sentence that names rustic or restic or says to run something.

Levels and counts are unchanged, one warning per finding. An operation's detail applies the same cut when it is read, because checks recorded before this change still hold the advice; no migration rewrites them. Tests pin the six templates against rustic_core in a real repository.

## Amended: findings that advise a command, in Ladderback's words (2026-12-12, #2180)

Once the advice is cut, rustic's words for those seven findings no longer say what to do, so the worker words them itself. It tells each one by its `Debug` form, because rustic_core keeps `CheckError` in a private module. rustic's encryption is private too, so a test can't make `PackTimeNotSet` in a real repository: a stand-in pins its `Debug` form instead.

Each worded finding is folded or worded only at the level rustic 0.14 reports it at. At another level it is sent in rustic's words, without the advice, at that level, so Ladderback never lowers a level rustic raises.

Packs no index lists (`PackNotReferenced`, `HotPackNotReferenced`) become one warning per check, `check-packs-unindexed`, with their count. A backup that is still running adds them to the index when it ends. A prune tidies away the ones a stopped backup left, and it waits before deleting them. The result counts the note as one warning. Nothing ranks below a warning, and any warning still makes the run succeeded-with-warnings. So the note is a warning, not information.

A pack the index and the storage disagree about (`PackSizeMismatchIndex`, `HotPackSizeMismatchIndex`, `NoPack`, `NoHotPack`) becomes `check-index-mismatch`, an error. Its detail holds the facts: the kind, the pack's mark, its short ID and the exact bytes. The sizes are exact so that two sizes that differ never read as the same. The message sends the person to the disk or the service and to a second check, and says not to repair the index with another program. A pack marked for deletion is the exception. A prune has already decided no snapshot needs it, and rustic's prune doesn't check a marked pack's size or presence. So that message says no snapshot needs the pack unless the check found data missing too.

`PackTimeNotSet` becomes `check-pack-time-unset`, still an error: the next prune sets the missing time.

When a secret's mask changes a worded finding's facts so they no longer parse, the daemon keeps that finding at its level, in the masked words. An event or a record then never lacks the arguments its code's message needs. The facts name no file, so a program without Snapshot contents sees them.

## Amended: data the index doesn't list, by kind (2026-12-12, #2165)

Data snapshots use that the index doesn't list is folded into one warning per kind, sent before every other finding: an incomplete index, or data awaiting recovery that a later prune brings back. [Decision 220](220-a-check-tells-an-incomplete-index-from-data-awaiting-recovery.md) says how a check tells the two apart.

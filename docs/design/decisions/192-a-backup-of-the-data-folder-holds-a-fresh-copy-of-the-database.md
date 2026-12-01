# Decision 192: A backup of the data folder holds a fresh copy of the database

**A backup whose sources, as it walks them, hold the data folder takes a fresh copy of the database at its start, by the routine of [decision 174](174-the-daily-copy-of-the-database.md), over `ladderback.db.daily`, just before its engine is asked. Every backup and every plan dry run leaves out the live database, `ladderback.db`, its `-wal`, `-shm` and `-journal`, and the copy's work file, `ladderback.db.daily-new*`. A copy that can't be taken leaves the last daily copy in place, and the backup warns, `database-copy-not-taken`. A backup of other folders takes no copy. Every daemon does this, hub or not** (recorded 2026-11-30; #1770, slice 1; the maintainer's decision). It amends decision 174.

## Why

- **A snapshot that opens.** A backup that walks the data folder read `ladderback.db` while the daemon wrote it, with its write-ahead log beside it: what it held might not open once restored, and held the history of a moment no one chose.
- **The routine exists.** Decision 174's copy is a whole, consistent database or nothing, written beside the daily copy and renamed into its place. Taken over the daily copy, a failed copy keeps the one before, which is the fallback the warning names, and a restore finds the copy where the daily copy's steps already look.

## Decided

1. **Who.** The app's `CopyBeforeBackup` judges each source as the backup walks it (`NormalizeSources::walked`), and the domain's `DataFolder` says whether the folder, as given or as it resolves, is that source or below it.
2. **When.** In `RunOperation`, after the before-hooks and the Full Disk Access probe, just before the engine is asked. A run a hook stopped, or one canceled while it waited or while a before-hook ran, takes no copy. The copy, and the resolution of the sources before it, race the run's cancel, which is polled first: a cancel ends the run at once, canceled, and the run stops waiting for the copy.
3. **One at a time.** The store takes one copy at a time, so a backup's copy and the daily loop's never share the work file at once. Once its turn has come, a copy runs on a task of its own that holds the turn to the copy's end, even after its caller stops waiting, since SQLite finishes `VACUUM INTO` all the same.
4. **The warning.** A copy that failed, or a database that couldn't be reached, is a `database-copy-not-taken` warning on the backup, which ends succeeded with warnings. A copy in place whose folder couldn't be synced counts as taken, and the daemon's log says so in words of its own, naming the backup's copy and what replaces it, as decision 174, point 6, does for the daily copy.
5. **Two checks of one folder.** `DataFolder::is_walked_from` decides the copy, and the key files' own check decides decision 120's refusal. They exist side by side until #1389 joins them.

## Known limits

- A snapshot taken since this decision holds `ladderback.db.daily` and no `ladderback.db`, so a data folder restored from it starts with an empty history until the copy is put in the database's place. The guide says to do that by hand before the first start; slice 4 of #1770 makes the restore steps whole.
- A data folder whose path isn't UTF-8 gets no globs, so its backup holds the live database beside the copy.
- The copy delays the backup by its own time.
- A copy whose backup was canceled runs to its end in the background once its turn has come, and a shutdown of the daemon waits for it.
- A source on a disk that stopped answering can leave a blocking thread of the sources' resolution behind after a cancel or the resolution's time limit.
- With no daily copy yet and a copy that fails, the snapshot holds no database; the warning says so.
- The fresh copy renews the daily copy's date, so the daily loop's next copy comes a day after it.
- A source the resolution can't reach in time is judged as written.
- The rule reads a plan's sources only, never its filters. A plan whose own globs, iglobs, `exclude-if-present` or git-ignore leave the data folder out still takes the copy, and its snapshot holds no copy at all; the plan's form says the backup holds the copy unless the plan's own settings leave that file out (#1770).
- A copy that fails leaves the last daily copy in the snapshot, as old as that copy, and the plan's form says so in advance; the backup's warning names the run it happened to.
- Reading a plan for its form walks its sources to judge it, under one time limit for the whole walk, after which its sources are judged as written. So a disk that stopped answering delays the form by that limit once, however many sources the plan has, and can leave a blocking thread behind, as a backup's copy does.

## Rejected

- **SQLite's backup API or a `run-before` hook.** Either needs a second routine beside decision 174's, or the user's own setup.
- **A separate file for the copy.** It costs a database's room again in the data folder, and the restore steps would need to name it.

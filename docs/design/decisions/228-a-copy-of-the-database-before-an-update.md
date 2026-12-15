# Decision 228: How a person goes back to the release before an update that migrated the database

**Before `SqliteStore::open` applies a migration to a database that holds one, it copies the database with `VACUUM INTO` to `ladderback.db.pre-update-<N>` beside it, `<N>` the last migration the database holds, and keeps the copy it took and the newest one from before the update's first migration. A copy that can't be written refuses the open, and no migration runs. A build that refuses a database a newer one migrated (`NewerSchema`) names the newest such copy it can open, and the steps that put it back by hand** (recorded 2026-12-15; #1474).

## Why

An update that adds a migration is a one-way door: the release before it refuses the migrated database, the daemon doesn't start, and every scheduled backup stops. The daily copy ([decision 174](174-the-daily-copy-of-the-database.md)) is taken after the migration, and `db rebuild` (#580) isn't built, so until now going back needed a copy the person made before upgrading ([decision 177](177-a-restored-outbox-starts-a-new-epoch.md)). The copy into the baseline schema (`ladderback.db.before-baseline`, [decision 170](170-a-machine-upgrades-from-0-5-0-by-starting-0-6-0.md)) covers only the one-off upgrade from the migrations before the baseline, not any migration after it.

## Decided

1. **Before every migration, in the store.** The open checks whether the database records a migration, records none this build doesn't ship, and lacks one it ships. Only then does it copy, before `MIGRATOR.run`. A new database, one with nothing to apply, and one a newer build migrated take none. Every process that opens the database migrates it, so every one takes the copy, not `serve` alone.
2. **Named for the migration it holds.** `ladderback.db.pre-update-<N>`, the number as the catalog's messages give a migration. The name is fixed, so the release that refuses the database finds the copy by its own logic: the newest copy whose `<N>` is no greater than its own last migration, the one it can open. A copy of the same `<N>` is replaced, through the daily copy's work file and rename, so it is whole or the one before it stays.
3. **The last two.** Each copy holds the whole history, about the size of the database. The open keeps the copy it took and one other, and removes the rest, so it never removes the only copy, nor the one just taken. A copy it can't remove is left, and the next update tries again: it costs only disk.
   - **The other** is the newest copy whose `<N>` is no greater than the migration the database held before the update's first migration. `ladderback.db.pre-update-run` records that `<N>`, written and synced before the first copy, until the migrations are through, so an update cut off part way, which takes a copy at each start after the cut, still keeps the copy the release before it can open. A record that can't be written refuses the open as a copy that can't be written does, and no migration runs, so no later start can take a copy from within the update for the first.
   - **A copy past the migration the database holds** is from before the database was put back from an earlier copy, and lacks the history since, so it goes too.
   - **Only a name in the form the open writes is a copy:** `<N>` a whole number with no sign and no leading zero. Anything else beside it is left alone.
4. **No migration without the copy.** A copy that can't be written is `OpenError::PreUpdateCopy`, said by `cli-store-pre-update-copy-failed`, and the database is left as it was. A start refused over a full disk is loud, where a migration without the copy would close the door silently. A copy whose folder couldn't be synced after its rename counts as taken, as the daily copy's does: a file system that can't sync a folder would otherwise never start on the update.
5. **Consistent at that point in the start.** The copy runs through one of the pool's connections before the store is handed to anyone, before startup recovery, and before the open's first write. `VACUUM INTO` reads one snapshot, the write-ahead log's committed frames included, so another process's transaction is in the copy whole or not at all.
   - **Opens beside each other.** Not every Ladderback that opens the database holds the data folder's lock: `pair` runs beside a daemon. So each copy is written to a work file of its own, `ladderback.db.pre-update-<N>-new-<pid>-<count>`, and a later copy removes one only once it is an hour old, so two opens at once never write into one file.
   - **Named for what it holds.** Another open may migrate the database between this open's reading of its migration and its copy, so the copy is named for the migration it holds itself, read from the copy, never for the one the open read: a copy of a migrated database never takes the place of the copy from before the migration. One that holds every migration the build ships isn't kept, since it is no way back.
6. **As private as the database, no secret.** The copy is written by the daily copy's routine (`copy::copy_to`), into a file made empty with the database's permissions before any row reaches it. It holds what the database holds: the API tokens' and sessions' digests and no resolved secret (I4). It adds nothing the daily copy doesn't hold.
7. **Put back by hand.** `cli-store-newer-schema` names the copy and the steps: stop Ladderback and its service, move the database and its `-wal` and `-shm` out of the folder, since SQLite would apply a newer write-ahead log to the copy, rename the copy to the database's name, and start. The history since the update is lost; the backups aren't. `cli-store-newer-schema-no-copy` stands in when there is no copy the build can open. The guide says the same under "Going back to an earlier release".

## Considered and rejected

- **The refusing build names a path pattern.** A pattern leaves the person to choose among copies, some of which the build can't open; the build knows its own last migration, so it can choose.
- **A command that puts the copy back.** Only a build that carries this change would have it, and that build already names the steps; `db rebuild` (#580) is the command for a damaged database.
- **Migrating anyway when the copy fails.** It would make a full disk close the way back with nothing said.
- **One copy only.** Two updates in a row would leave no way back past the first; more than two is disk for a rare path.

## Known limits

- A release from before this change doesn't name the copy: the person follows the guide's steps. The message names it from the release after this one on, going back to this one or later.
- An update to a release from before this change takes no copy.
- The copy puts back the database alone: an update that also migrated `config.toml` leaves the earlier release refusing that, as §6.1 says.
- A pre-update copy whose rename may not have reached the disk, because its folder couldn't be synced, can be lost to a power cut after the migration.

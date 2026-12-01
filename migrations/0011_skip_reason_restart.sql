-- no-transaction
-- A scheduled run a stop or a restart of the daemon cut off while it waited
-- is skipped with the reason `restart` (decision 184, point 6; #1810). SQLite
-- can't widen a CHECK in place, so `skipped_runs` and the hub's
-- `sync_skipped_maintenance` are rebuilt with `restart` among their reasons,
-- every row kept as it was.
PRAGMA foreign_keys = OFF;

BEGIN;

CREATE TABLE skipped_runs_new (
  id         INTEGER PRIMARY KEY,
  plan_id    TEXT,
  alias      TEXT,
  kind       TEXT CHECK (kind IN ('check', 'prune')),
  due        INTEGER NOT NULL CHECK (due >= 0),
  skipped_at INTEGER NOT NULL CHECK (skipped_at >= 0),
  reason     TEXT NOT NULL CHECK (reason IN ('held-by-backups', 'run-going', 'on-battery', 'restart')),
  CHECK ((plan_id IS NULL) <> (alias IS NULL)),
  CHECK ((alias IS NULL) = (kind IS NULL))
) STRICT;

INSERT INTO skipped_runs_new SELECT * FROM skipped_runs;

DROP TABLE skipped_runs;

ALTER TABLE skipped_runs_new RENAME TO skipped_runs;

CREATE INDEX skipped_runs_by_plan ON skipped_runs (plan_id, skipped_at) WHERE plan_id IS NOT NULL;
CREATE INDEX skipped_runs_by_repository ON skipped_runs (alias, kind, skipped_at)
  WHERE alias IS NOT NULL;

CREATE TABLE sync_skipped_maintenance_new (
  machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
  place      INTEGER NOT NULL CHECK (place >= 0),
  alias      TEXT NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('check', 'prune')),
  reason     TEXT NOT NULL CHECK (reason IN ('held-by-backups', 'run-going', 'on-battery', 'restart')),
  skipped_at INTEGER NOT NULL CHECK (skipped_at >= 0),
  PRIMARY KEY (machine_id, place)
) STRICT;

INSERT INTO sync_skipped_maintenance_new SELECT * FROM sync_skipped_maintenance;

DROP TABLE sync_skipped_maintenance;

ALTER TABLE sync_skipped_maintenance_new RENAME TO sync_skipped_maintenance;

COMMIT;

PRAGMA foreign_keys = ON;

-- no-transaction
-- The owed run (decision 183): a backup the schedule started that an
-- orderly stop or a crash cut off is queued once more with the trigger
-- 'owed'. SQLite can't widen a CHECK in place, so the operations table is
-- rebuilt as SQLite's twelve steps say, foreign keys off so op_warnings
-- keeps its rows; the columns, their order and the indexes are unchanged.
PRAGMA foreign_keys = OFF;

BEGIN;

CREATE TABLE operations_new (
  id             TEXT PRIMARY KEY NOT NULL,
  kind           TEXT NOT NULL CHECK (kind IN (
    'fake', 'identify', 'init', 'backup', 'forget', 'adopt', 'prune', 'check', 'ls', 'restore',
    'download'
  )),
  plan_id        TEXT,
  repo_uuid      TEXT,
  "trigger"      TEXT NOT NULL CHECK ("trigger" IN (
    'schedule', 'manual', 'catch-up', 'retry', 'owed', 'hub', 'mcp', 'api-token'
  )),
  status         TEXT NOT NULL CHECK (status IN (
    'queued', 'running', 'succeeded', 'succeeded_with_warnings', 'failed', 'cancelled'
  )),
  queued_at      INTEGER NOT NULL CHECK (queued_at >= 0),
  started_at     INTEGER CHECK (started_at >= 0),
  finished_at    INTEGER CHECK (finished_at >= 0),
  snapshot_id    TEXT,
  summary_json   TEXT CHECK (json_valid(summary_json)),
  error_code     TEXT,
  error_args     TEXT CHECK (json_valid(error_args)),
  error_detail   TEXT,
  warning_count  INTEGER NOT NULL DEFAULT 0 CHECK (warning_count >= 0),
  repo_alias     TEXT,
  location_no    INTEGER,
  locations_json TEXT CHECK (json_valid(locations_json)),
  token_id       TEXT,
  token_label    TEXT,
  entry          TEXT,
  restored_to    TEXT,
  hub_session    TEXT
    CHECK (hub_session IS NULL OR ("trigger" = 'hub' AND length(hub_session) = 16
      AND hub_session NOT GLOB '*[^0-9a-f]*')),
  CHECK ((status = 'failed') = (error_code IS NOT NULL)),
  CHECK ((status = 'failed') = (error_args IS NOT NULL)),
  CHECK ((token_id IS NULL) = (token_label IS NULL))
) STRICT;

INSERT INTO operations_new SELECT * FROM operations;

DROP TABLE operations;

ALTER TABLE operations_new RENAME TO operations;

CREATE INDEX ops_by_plan ON operations (plan_id, id DESC);

CREATE UNIQUE INDEX one_maintenance_per_repo ON operations (repo_uuid)
  WHERE status = 'running' AND kind IN ('forget', 'prune', 'check', 'adopt');

CREATE INDEX ops_succeeded_by_plan ON operations (plan_id)
  WHERE status IN ('succeeded', 'succeeded_with_warnings');

CREATE INDEX ops_queue ON operations (id) WHERE status = 'queued';

COMMIT;

PRAGMA foreign_keys = ON;

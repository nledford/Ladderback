-- The scheduled runs that didn't run (decision 184, point 6): a scheduled
-- prune or check that backups held, or another run of its repository kept
-- waiting, until its next occurrence came, or one its schedule's power
-- condition kept from starting. Each row is a plan's skipped backup or a
-- repository's skipped maintenance run of one kind, never both; its times
-- are Unix milliseconds, and reason is a stable code. The agent keeps the
-- newest few of each scheduled thing and deletes the rest as it adds one.
-- Operations stay what ran: a skipped run is never an operation.
CREATE TABLE skipped_runs (
  id         INTEGER PRIMARY KEY,
  plan_id    TEXT,
  alias      TEXT,
  kind       TEXT CHECK (kind IN ('check', 'prune')),
  due        INTEGER NOT NULL CHECK (due >= 0),
  skipped_at INTEGER NOT NULL CHECK (skipped_at >= 0),
  reason     TEXT NOT NULL CHECK (reason IN ('held-by-backups', 'run-going', 'on-battery')),
  CHECK ((plan_id IS NULL) <> (alias IS NULL)),
  CHECK ((alias IS NULL) = (kind IS NULL))
) STRICT;

CREATE INDEX skipped_runs_by_plan ON skipped_runs (plan_id, skipped_at) WHERE plan_id IS NOT NULL;
CREATE INDEX skipped_runs_by_repository ON skipped_runs (alias, kind, skipped_at)
  WHERE alias IS NOT NULL;

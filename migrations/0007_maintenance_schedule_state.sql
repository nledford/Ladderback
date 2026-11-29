-- Each repository's planned maintenance (decision 184): when its check,
-- and from the build that schedules prunes its prune, runs next, by the
-- repository's alias, in Unix milliseconds as schedule_state keeps a
-- plan's.
CREATE TABLE maintenance_schedule_state (
  alias    TEXT NOT NULL,
  kind     TEXT NOT NULL CHECK (kind IN ('check', 'prune')),
  next_run INTEGER NOT NULL CHECK (next_run >= 0),
  PRIMARY KEY (alias, kind)
) STRICT;

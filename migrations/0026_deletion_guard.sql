-- The deletion guard (I1, §7.3, #2214): one row for each prune on this
-- machine that is deleting, from its first delete to its run's end, so a
-- pairing that starts meanwhile is refused. The daemon's start drops what
-- a run that never ended left. A new table, no data changes.
CREATE TABLE maintenance_deleting (
  op_id      TEXT PRIMARY KEY NOT NULL,
  repo_alias TEXT NOT NULL,
  since      INTEGER NOT NULL CHECK (since >= 0)
) STRICT;

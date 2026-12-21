-- Each machine's repositories' conditions (decision 231), as its latest
-- snapshot of plans relayed them to the hub (#2235): its first, in the
-- machine's order (place), each by its alias on that machine, the ID its
-- entry records (NULL before it records one), the condition by its wire
-- name and whether a check on the machine ends it. Rewritten with the
-- machine's plans in one transaction, and gone with the machine when the
-- hub removes it (decision 165). `condition` has no CHECK, so a later
-- condition needs no rebuild of the table, and the store refuses to read
-- one it doesn't know.
CREATE TABLE sync_repository_conditions (
  machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
  place       INTEGER NOT NULL CHECK (place >= 0),
  alias       TEXT NOT NULL,
  repo_uuid   TEXT,
  condition   TEXT NOT NULL,
  clears_here INTEGER NOT NULL CHECK (clears_here IN (0, 1)),
  PRIMARY KEY (machine_id, place)
) STRICT;

-- How many conditions the snapshot counted in all, named or not: the hub
-- counts the machine as needing attention while it is above 0 (I11). 0 for
-- a snapshot kept before this migration, and from a machine that relays
-- none.
ALTER TABLE sync_plan_snapshots
  ADD COLUMN conditions_total INTEGER NOT NULL DEFAULT 0 CHECK (conditions_total >= 0);

-- Each machine's repositories whose scheduled runs of one kind were skipped
-- three times in a row, as its latest snapshot of plans told the hub
-- (decision 184, point 6): in the machine's order (place), each by its
-- alias on that machine, the kind of run, why the newest of them was
-- skipped, a stable code, and when, in SECONDS since the Unix epoch as the
-- machine's clock read it. Rewritten with the machine's plans in one
-- transaction, and gone with the machine when the hub removes it
-- (decision 165).
CREATE TABLE sync_skipped_maintenance (
  machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
  place      INTEGER NOT NULL CHECK (place >= 0),
  alias      TEXT NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('check', 'prune')),
  reason     TEXT NOT NULL CHECK (reason IN ('held-by-backups', 'run-going', 'on-battery')),
  skipped_at INTEGER NOT NULL CHECK (skipped_at >= 0),
  PRIMARY KEY (machine_id, place)
) STRICT;

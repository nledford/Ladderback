-- The pairing attempt (I1, §7.3, #2215): the one pairing of this machine
-- under way, kept from before it connects to its end and renewed before
-- each of its waits, so a prune that would start deleting meanwhile deletes
-- nothing. One slot: a second pairing is refused while the first is live,
-- within ten minutes of its last renewal. A new table, no data changes.
CREATE TABLE pairing_attempt (
  slot       INTEGER PRIMARY KEY NOT NULL CHECK (slot = 1),
  holder     TEXT NOT NULL,
  renewed_at INTEGER NOT NULL CHECK (renewed_at >= 0)
) STRICT;

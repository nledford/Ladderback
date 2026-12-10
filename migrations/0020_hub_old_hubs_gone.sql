-- What the hub heard a paired machine say in its `Hello`: that its person
-- said, at its terminal, the hub it left before is gone (§7.3; decision
-- 213; #2078). One row per machine, dropped with it. `hub_key` names that
-- hub, its 32-byte public key, or none; `stated_at` and `hold_until`, none
-- for a hold that couldn't be read, are in milliseconds on the machine's
-- clock; `shown_until` is when this hub stops showing it, in milliseconds
-- on the hub's own clock. A new table, no data changes.
CREATE TABLE hub_old_hubs_gone (
  machine_id  TEXT PRIMARY KEY NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
  hub_key     BLOB CHECK (hub_key IS NULL OR length(hub_key) = 32),
  stated_at   INTEGER NOT NULL,
  hold_until  INTEGER CHECK (hold_until IS NULL OR hold_until >= stated_at),
  shown_until INTEGER NOT NULL
) STRICT;

-- What the hub heard a machine say in its `Hello`: that it left its
-- previous hub and is held after leaving (§7.3; decision 213; #2078). One
-- row per machine, kept when the machine is removed, so it still holds what
-- it reported until its end. `until` is when the hold ends, in milliseconds
-- on the hub's own clock; `reported` is whether the machine reported since
-- the hold began. A new table, no data changes.
CREATE TABLE hub_holds_after_leaving (
  machine_id TEXT PRIMARY KEY NOT NULL,
  until      INTEGER NOT NULL,
  reported   INTEGER NOT NULL CHECK (reported IN (0, 1))
) STRICT;

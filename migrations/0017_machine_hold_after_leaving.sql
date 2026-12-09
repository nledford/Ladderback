-- The hold a machine keeps once it left its hub with `ladderback unpair`
-- (§7.3; decision 213): it maintains nothing until `until`, when every
-- lease that hub could have granted has run out. One row for the whole
-- machine: `hub_key` names the hub left, its 32-byte public key, or none
-- when its pin couldn't be read; `left_at` and `until` are milliseconds on
-- the machine's clock. Leaving again replaces the row only with a hold that
-- ends later, in the step that drops the hub's leases.
CREATE TABLE machine_hold_after_leaving (
  id      INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
  hub_key BLOB CHECK (hub_key IS NULL OR length(hub_key) = 32),
  left_at INTEGER NOT NULL,
  until   INTEGER NOT NULL CHECK (until >= left_at)
) STRICT;

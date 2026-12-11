-- The binding kind of a machine a person approved from the intake after a
-- recovery from the Recovery Kit (§7.1; decision 185), which spent no
-- pairing token to name one: a proof under its ID holds under this kind, as
-- under the kind of a token it spent. Dropped with the machine. A new
-- table, no data changes.
CREATE TABLE machine_bindings (
  machine_id TEXT PRIMARY KEY NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
  kind       INTEGER NOT NULL CHECK (kind IN (0, 1))
) STRICT;

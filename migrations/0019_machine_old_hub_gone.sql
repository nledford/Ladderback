-- The person's statement, at a machine's terminal with `ladderback
-- old-hub-gone`, that the hub it left is gone, which ended its hold after
-- leaving (§7.3; decision 213; #2078). One row for the whole machine:
-- `hub_key` names the hub the hold named, its 32-byte public key, or none
-- when the hold named none or couldn't be read; `stated_at` is when the
-- person said so and `hold_until` when the hold would have run out, none
-- for a hold that couldn't be read, both in milliseconds on the machine's
-- clock. Written in the step that deletes the hold; deleted by the next
-- leaving, and by pairing again with the hub it names.
CREATE TABLE machine_old_hub_gone (
  id         INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
  hub_key    BLOB CHECK (hub_key IS NULL OR length(hub_key) = 32),
  stated_at  INTEGER NOT NULL,
  hold_until INTEGER CHECK (hold_until IS NULL OR hold_until >= stated_at)
) STRICT;

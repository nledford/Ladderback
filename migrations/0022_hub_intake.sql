-- Machines waiting after a recovery from the Recovery Kit (§7.1; decision
-- 185): unknown to the registry, each under its own machine ID and key. Two
-- may share an ID or a name. `address` is where it connected from, as the
-- intake counts it (`v4:<n>`, `v6:<n>` or `proxied`); `counter` is 20
-- zero-padded digits, as in `machines`; times are in milliseconds. A row
-- that can't be read still holds its place and lapses by `entered_at`. A
-- new table, no data changes.
CREATE TABLE hub_intake (
  machine_id   TEXT NOT NULL,
  pubkey       BLOB NOT NULL CHECK (length(pubkey) = 32),
  hostname     TEXT NOT NULL,
  hostname_key TEXT NOT NULL,
  kind         INTEGER NOT NULL CHECK (kind IN (0, 1)),
  address      TEXT NOT NULL,
  counter      TEXT NOT NULL CHECK (length(counter) = 20 AND counter NOT GLOB '*[^0-9]*'),
  entered_at   INTEGER NOT NULL CHECK (entered_at >= 0),
  last_seen    INTEGER NOT NULL CHECK (last_seen >= 0),
  machine      TEXT CHECK (machine IS NULL OR (length(machine) = 64 AND machine NOT GLOB '*[^0-9a-f]*')),
  PRIMARY KEY (machine_id, pubkey)
) STRICT;

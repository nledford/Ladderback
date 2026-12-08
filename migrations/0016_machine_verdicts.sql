-- A paired machine's hub's last verdict on each claim it didn't grant
-- (§7.3; decision 210): refused, naming the holder's hostname or none when
-- another machine uses the repository, or deferred; and whether the
-- machine's notification rules took a refusal (told). Each set of grants
-- replaces every row, with the leases.
CREATE TABLE machine_verdicts (
  repo_id TEXT PRIMARY KEY NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('refused', 'deferred')),
  held_by TEXT CHECK (held_by IS NULL OR verdict = 'refused'),
  told    INTEGER NOT NULL CHECK (told IN (0, 1) AND (told = 0 OR verdict = 'refused'))
) STRICT;

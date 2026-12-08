-- The hub's refusal of each claim of a machine's last report (§7.3;
-- decision 210, as amended): held, naming the holder's machine ID, or
-- shared, when another machine uses the repository; none for a claim
-- granted or not made, and the one before for a claim the hub put off.
-- held_by is set for held alone, and is no foreign key, as for
-- repository_owners.holder. told is whether the hub's notification rules
-- took the refusal. refusal is the refusal's number, given when the claim
-- entered it and never given again, so the hub marks told only the
-- refusal it told.
ALTER TABLE ownership_reports
  ADD COLUMN refused TEXT CHECK (refused IS NULL OR refused IN ('held', 'shared'));

ALTER TABLE ownership_reports
  ADD COLUMN held_by TEXT CHECK ((refused IS 'held') = (held_by IS NOT NULL));

ALTER TABLE ownership_reports
  ADD COLUMN told INTEGER NOT NULL DEFAULT 0
    CHECK (told IN (0, 1) AND (told = 0 OR refused IS NOT NULL));

ALTER TABLE ownership_reports
  ADD COLUMN refusal INTEGER
    CHECK ((refused IS NULL) = (refusal IS NULL) AND (refusal IS NULL OR refusal > 0));

-- Marking a batch of refusals told finds each by its number.
CREATE INDEX ownership_reports_refusal ON ownership_reports (refusal)
  WHERE refusal IS NOT NULL;

-- The number the last refusal entered was given, one row.
CREATE TABLE ownership_refusal_numbers (
  id   INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
  last INTEGER NOT NULL CHECK (last >= 0)
) STRICT;

INSERT INTO ownership_refusal_numbers (id, last) VALUES (1, 0);

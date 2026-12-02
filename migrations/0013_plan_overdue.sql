-- When each scheduled plan was first scheduled, in Unix milliseconds as
-- next_run is: a plan never backed up becomes overdue a whole run of its
-- schedule after it (decision 198, point 3). The scheduler writes it with
-- a plan's first planned run and keeps it until the plan is unplanned. A
-- plan scheduled before this migration counts from the migration, as no
-- earlier time is known.
ALTER TABLE schedule_state
  ADD COLUMN since INTEGER NOT NULL DEFAULT 0 CHECK (since >= 0);

UPDATE schedule_state SET since = unixepoch() * 1000;

-- When each plan a machine reported becomes overdue (decision 198, §7.2),
-- in SECONDS since the Unix epoch as the machine's clock reads it: NULL
-- when the machine told none. never_overdue is 1 for a plan whose schedule
-- has no moment left, which the machine tells as an overdue instant of
-- null, and 0 otherwise: a plan without a schedule, or a machine that
-- predates the field.
ALTER TABLE sync_plans
  ADD COLUMN overdue_at INTEGER CHECK (overdue_at >= 0);

ALTER TABLE sync_plans
  ADD COLUMN never_overdue INTEGER NOT NULL DEFAULT 0
    CHECK (never_overdue IN (0, 1) AND (never_overdue = 0 OR overdue_at IS NULL));
